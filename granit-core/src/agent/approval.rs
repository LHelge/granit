//! The user's approval of the agent's deletes.
//!
//! The agent's edits are staged for review, but `delete_note` and
//! `delete_folder` cannot be undone, so they wait for the user. Every run
//! carries a [`DeleteApproval`] hook (rig's `AgentHook::on_dispatch`): before
//! either tool runs, it reads from the cave what the call would remove (a
//! [`DeleteSubject`]), hands an [`ApprovalRequest`] to the run's stream
//! ([`super::AgentStreamItem::ApprovalRequested`]) and waits for the host's
//! answer through the stream's [`Approver`]. An allowed call runs as
//! usual; a denied one never reaches the tool and the model gets a refused
//! tool result saying the user declined, so it can carry on.
//!
//! The core stays UI-free: a host that wants to be asked takes the
//! stream's [`Approver`] ([`super::AgentStream::approver`]) before it polls
//! the stream. Without one (tests, hosts that never ask) every delete is
//! denied at once, and so is every request still open once the last clone
//! of the approver is dropped or [`Approver::deny_all`] is called (the reply
//! was stopped, the window closed).
//!
//! What is asked is decided by `DeleteApproval::check`: a call whose target does
//! not exist (or whose arguments the tool rejects) is not asked about, the
//! tool runs and its own error ("Note not found: …") goes back to the model;
//! a target that cannot be read is refused without asking, since what it
//! holds is unknown. Tool calls of one reply run one at a time, so several
//! deletes are asked about one after another, in order.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use rig_agent::agent::{AgentHook, DispatchAction, DispatchEvent, HookContext, StepEventKind};
use rig_core::error::{ErrorKind, ErrorReport};
use tokio::sync::{mpsc, oneshot, Notify};

use super::tools::on_cave;
use crate::cave::{Cave, CaveError};
use crate::state::SharedCave;

/// What the model is told when the user declines a delete.
const DENIED_MESSAGE: &str = "The user declined this deletion, so nothing was deleted. Do \
     not try to delete it again unless the user asks you to.";

/// What a delete would remove, read from the cave when the call is about
/// to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeleteSubject {
    /// `delete_note` of the note `slug` (as the cave spells it).
    Note { slug: String },
    /// `delete_folder` of `path` (relative to the cave root), with what is
    /// below it at any depth: its notes, its other files and its subfolders,
    /// hidden ones included (`Cave::folder_contents`), since the delete
    /// removes them all.
    Folder {
        path: String,
        notes: usize,
        files: usize,
        folders: usize,
    },
}

impl DeleteSubject {
    /// The tool that asks.
    pub fn tool(&self) -> &'static str {
        match self {
            Self::Note { .. } => "delete_note",
            Self::Folder { .. } => "delete_folder",
        }
    }

    /// The question put to the user: "Delete the note Volvo?", "Delete the
    /// folder Projects/Old with 3 notes, 40 other files and 2 folders?"
    /// ("files" when there are no notes), "Delete the empty folder Old?"
    /// (only when it has no entries at all).
    pub fn question(&self) -> String {
        match self {
            Self::Note { .. } => {
                let (before, slug, after) = self.note_question().unwrap_or_default();
                format!("{before}{slug}{after}")
            }
            Self::Folder {
                path,
                notes: 0,
                files: 0,
                folders: 0,
            } => format!("Delete the empty folder {path}?"),
            Self::Folder {
                path,
                notes,
                files,
                folders,
            } => {
                let file = if *notes > 0 { "other file" } else { "file" };
                let parts: Vec<String> = [(*notes, "note"), (*files, file), (*folders, "folder")]
                    .into_iter()
                    .filter(|(count, _)| *count > 0)
                    .map(|(count, what)| counted(count, what))
                    .collect();
                format!("Delete the folder {path} with {}?", listed(&parts))
            }
        }
    }

    /// A note's [`question`](Self::question) split around the note's slug,
    /// for a host that draws the name as a link: `("Delete the note ",
    /// "Volvo", "?")`, which joined are the question. `None` for a folder,
    /// whose question names no note.
    pub fn note_question(&self) -> Option<(&'static str, &str, &'static str)> {
        match self {
            Self::Note { slug } => Some(("Delete the note ", slug, "?")),
            Self::Folder { .. } => None,
        }
    }
}

/// "1 note", "12 notes".
fn counted(count: usize, what: &str) -> String {
    match count {
        1 => format!("1 {what}"),
        count => format!("{count} {what}s"),
    }
}

/// "a", "a and b", "a, b and c".
fn listed(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// What to do about the call `tool(args)` before it runs
/// ([`DeleteApproval::check`]).
#[derive(Clone, Debug, PartialEq, Eq)]
enum DeleteCheck {
    /// Not a delete, or one the tool rejects on its own (its target does
    /// not exist, its arguments are wrong): run it without asking.
    Proceed,
    /// A delete of something that exists: ask the user.
    Ask(DeleteSubject),
    /// A delete whose target could not be read, so what it would remove is
    /// unknown: refused without asking, the model told why.
    Refuse(String),
}

/// A delete waiting for the user, as the stream hands it to the host
/// ([`super::AgentStreamItem::ApprovalRequested`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalRequest {
    /// What [`Approver::answer`] answers; unique within one stream.
    pub id: u64,
    pub subject: DeleteSubject,
}

/// The approvals of one run, shared by its stream, its hook and the host's
/// [`Approver`].
pub(crate) struct Approvals {
    state: Mutex<State>,
    /// Woken when a request is answered, so the stream bounds its waits
    /// again ([`super::AgentStream::next_item`]).
    pub(crate) answered: Notify,
    requests: mpsc::UnboundedSender<ApprovalRequest>,
}

#[derive(Default)]
struct State {
    /// A host took the approver: requests go to it.
    host: bool,
    /// The approver is gone or denied everything: every request is denied.
    closed: bool,
    next_id: u64,
    /// The requests waiting for an answer, by id.
    pending: HashMap<u64, oneshot::Sender<bool>>,
    /// Per tool-call id, the calls denied whose end the stream has not
    /// reported yet (ids need not be unique, so they are counted).
    denied: HashMap<String, usize>,
}

impl Approvals {
    /// New approvals and the receiver of their requests, for the stream.
    pub(crate) fn new() -> (Arc<Self>, mpsc::UnboundedReceiver<ApprovalRequest>) {
        let (requests, receiver) = mpsc::unbounded_channel();
        let approvals = Self {
            state: Mutex::new(State::default()),
            answered: Notify::new(),
            requests,
        };
        (Arc::new(approvals), receiver)
    }

    /// Whether a request waits for its answer.
    pub(crate) fn waiting(&self) -> bool {
        !self.state.lock().pending.is_empty()
    }

    /// Whether the call `call_id` that just ended was one the user denied
    /// (each denial is reported once).
    pub(crate) fn take_denied(&self, call_id: &str) -> bool {
        let mut state = self.state.lock();
        match state.denied.get_mut(call_id) {
            Some(count) if *count > 0 => {
                *count -= 1;
                true
            }
            _ => false,
        }
    }

    /// Ask the host about `subject` and wait for the answer: `false` at
    /// once without a host or after it went.
    async fn ask(&self, subject: DeleteSubject) -> bool {
        let answer = {
            let mut state = self.state.lock();
            if !state.host || state.closed {
                return false;
            }
            let id = state.next_id;
            state.next_id += 1;
            let (sender, answer) = oneshot::channel();
            if self.requests.send(ApprovalRequest { id, subject }).is_err() {
                return false;
            }
            state.pending.insert(id, sender);
            answer
        };
        // A request dropped unanswered (the approver went) is a denial.
        answer.await.unwrap_or(false)
    }

    fn deny(&self, call_id: String) {
        *self.state.lock().denied.entry(call_id).or_default() += 1;
    }

    fn answer(&self, id: u64, allow: bool) {
        let sender = self.state.lock().pending.remove(&id);
        if let Some(sender) = sender {
            let _ = sender.send(allow);
            self.answered.notify_one();
        }
    }

    /// Deny what waits and everything asked from now on.
    fn close(&self) {
        let pending: Vec<_> = {
            let mut state = self.state.lock();
            state.closed = true;
            state.pending.drain().map(|(_, sender)| sender).collect()
        };
        for sender in pending {
            let _ = sender.send(false);
        }
        self.answered.notify_one();
    }

    /// The host's approver; requests go to it from now on.
    pub(crate) fn approver(self: &Arc<Self>) -> Approver {
        self.state.lock().host = true;
        Approver {
            host: Arc::new(Host {
                approvals: self.clone(),
            }),
        }
    }
}

/// The approver a stream handed out, so asking again hands out a clone of
/// it rather than a second one.
#[derive(Default)]
pub(crate) struct ApproverSlot(std::sync::Weak<Host>);

impl ApproverSlot {
    /// The approver handed out while it lives, else a new one.
    pub(crate) fn get(&mut self, approvals: &Arc<Approvals>) -> Approver {
        if let Some(host) = self.0.upgrade() {
            return Approver { host };
        }
        let approver = approvals.approver();
        self.0 = Arc::downgrade(&approver.host);
        approver
    }
}

/// Closes the approvals when the host's last [`Approver`] goes.
struct Host {
    approvals: Arc<Approvals>,
}

impl Drop for Host {
    fn drop(&mut self) {
        self.approvals.close();
    }
}

/// How a host answers the [`ApprovalRequest`]s of one stream
/// ([`super::AgentStream::approver`]). Cheap to clone; once every clone is
/// dropped, what waits is denied and so is every later request.
#[derive(Clone)]
pub struct Approver {
    host: Arc<Host>,
}

impl std::fmt::Debug for Approver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Approver").finish_non_exhaustive()
    }
}

impl Approver {
    /// Answer the request `id`: `allow` runs the delete, else the model is
    /// told the user declined. An id answered already (or never asked) is
    /// ignored.
    pub fn answer(&self, id: u64, allow: bool) {
        self.host.approvals.answer(id, allow);
    }

    /// Deny the request that waits, if any, and every later one at once:
    /// the reply is being stopped, so nothing it asked for may run.
    pub fn deny_all(&self) {
        self.host.approvals.close();
    }
}

/// The hook every run carries: deletes wait for the user (see the module
/// docs).
pub(crate) struct DeleteApproval {
    pub(crate) cave: SharedCave,
    pub(crate) approvals: Arc<Approvals>,
}

impl DeleteApproval {
    /// Whether calls of `tool` wait for the user: the two deletes.
    fn asks(tool: &str) -> bool {
        tool == "delete_note" || tool == "delete_folder"
    }

    /// What to do about the call `tool(args)` on `cave`: see
    /// [`DeleteCheck`]. A note or folder that is not found, and a path the
    /// cave refuses, proceed (the tool fails the same way); any other error
    /// reading the cave refuses the call.
    ///
    /// An associated function rather than a method on the hook, since it
    /// runs inside `on_cave` with the cave already locked.
    fn check(cave: &Cave, tool: &str, args: &str) -> DeleteCheck {
        if !Self::asks(tool) {
            return DeleteCheck::Proceed;
        }
        // Arguments the tool cannot parse fail it on their own.
        let Ok(args) = serde_json::from_str::<serde_json::Value>(args) else {
            return DeleteCheck::Proceed;
        };
        let key = if tool == "delete_note" {
            "slug"
        } else {
            "path"
        };
        let Some(target) = args.get(key).and_then(|target| target.as_str()) else {
            return DeleteCheck::Proceed;
        };
        let subject = if tool == "delete_note" {
            cave.resolve_slug(target)
                .map(|slug| DeleteSubject::Note { slug })
        } else {
            // The tool deletes the path as given, so it is counted as given.
            cave.folder_contents(Path::new(target))
                .map(|contents| DeleteSubject::Folder {
                    path: target.trim().trim_matches('/').to_string(),
                    notes: contents.notes,
                    files: contents.files,
                    folders: contents.folders,
                })
        };
        match subject {
            Ok(subject) => DeleteCheck::Ask(subject),
            Err(
                CaveError::NotFound(_) | CaveError::FolderNotFound(_) | CaveError::InvalidName(_),
            ) => DeleteCheck::Proceed,
            Err(error) => {
                let what = if tool == "delete_note" {
                    "note"
                } else {
                    "folder"
                };
                DeleteCheck::Refuse(format!(
                    "The {what} {target} could not be read ({error}), so it was not deleted and \
                     the user was not asked. Tell the user."
                ))
            }
        }
    }
}

impl AgentHook for DeleteApproval {
    fn observes(&self, kind: StepEventKind) -> bool {
        kind == StepEventKind::ToolDispatch
    }

    async fn on_dispatch(&self, _ctx: &HookContext, event: DispatchEvent<'_>) -> DispatchAction {
        let (Some(tool), Some(args)) = (event.tool_name(), event.tool_args()) else {
            return DispatchAction::Proceed;
        };
        // Only the deletes are checked: any other call runs without
        // touching the cave here, open or not.
        if !Self::asks(tool) {
            return DispatchAction::Proceed;
        }
        // Counting a folder's contents walks its tree, and the cave lock may
        // be held by other work: off the async runtime, as the tools.
        let (tool, args) = (tool.to_string(), args.to_string());
        let check = on_cave(&self.cave, move |cave| Ok(Self::check(cave, &tool, &args))).await;
        let check = match check {
            Ok(check) => check,
            Err(error) => {
                return DispatchAction::skip(format!(
                    "Checking what this call would delete failed ({error}), so nothing was \
                     deleted and the user was not asked. Tell the user."
                ))
            }
        };
        let subject = match check {
            DeleteCheck::Proceed => return DispatchAction::Proceed,
            DeleteCheck::Ask(subject) => subject,
            // Not the user's denial: the call shows as failed.
            DeleteCheck::Refuse(message) => return DispatchAction::skip(message),
        };
        let call_id = event.call_id.map(ToString::to_string).unwrap_or_default();
        if self.approvals.ask(subject).await {
            DispatchAction::Proceed
        } else {
            self.approvals.deny(call_id);
            DispatchAction::Deny(ErrorReport::new(ErrorKind::Denied, DENIED_MESSAGE))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::with_shared_cave;

    /// [`DeleteApproval::check`] of `tool(args)` on the open `cave`.
    fn checked(cave: &SharedCave, tool: &str, args: &str) -> DeleteCheck {
        with_shared_cave(cave, |cave| Ok(DeleteApproval::check(cave, tool, args))).unwrap()
    }

    #[test]
    fn the_question_says_what_goes() {
        let note = DeleteSubject::Note {
            slug: "Volvo".into(),
        };
        assert_eq!(note.question(), "Delete the note Volvo?");
        assert_eq!(
            note.note_question(),
            Some(("Delete the note ", "Volvo", "?"))
        );
        assert_eq!(note.tool(), "delete_note");
        let folder = |notes, files, folders| DeleteSubject::Folder {
            path: "Projects/Old".into(),
            notes,
            files,
            folders,
        };
        assert_eq!(folder(1, 0, 0).note_question(), None);
        let asked = [
            (
                (3, 40, 2),
                "Delete the folder Projects/Old with 3 notes, 40 other files and 2 folders?",
            ),
            (
                (12, 0, 2),
                "Delete the folder Projects/Old with 12 notes and 2 folders?",
            ),
            (
                (1, 1, 1),
                "Delete the folder Projects/Old with 1 note, 1 other file and 1 folder?",
            ),
            ((3, 0, 0), "Delete the folder Projects/Old with 3 notes?"),
            ((0, 40, 0), "Delete the folder Projects/Old with 40 files?"),
            (
                (0, 1, 2),
                "Delete the folder Projects/Old with 1 file and 2 folders?",
            ),
            ((0, 0, 2), "Delete the folder Projects/Old with 2 folders?"),
            ((0, 0, 0), "Delete the empty folder Projects/Old?"),
        ];
        for ((notes, files, folders), question) in asked {
            assert_eq!(folder(notes, files, folders).question(), question);
        }
        assert_eq!(folder(0, 0, 0).tool(), "delete_folder");
    }

    #[test]
    fn the_subject_is_read_from_the_cave() {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in [
            ("Volvo.md", "x"),
            ("old/a.md", "a"),
            ("old/deep/b.md", "b"),
            ("old/.hidden/c.md", "c"),
            ("old/photo.png", "p"),
            ("old/deep/.DS_Store", "d"),
            ("assets/one.png", "1"),
            ("assets/two.pdf", "2"),
            ("blank/.keep", ""),
        ] {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        std::fs::create_dir_all(dir.path().join("old/empty")).unwrap();
        std::fs::create_dir_all(dir.path().join("void")).unwrap();
        let cave: SharedCave = Arc::new(Mutex::new(Some(
            crate::cave::Cave::open(dir.path().to_path_buf()).unwrap(),
        )));
        let check = |tool, args| checked(&cave, tool, args);

        assert_eq!(
            check("delete_note", r#"{"slug":"volvo"}"#),
            DeleteCheck::Ask(DeleteSubject::Note {
                slug: "Volvo".into()
            })
        );
        // Everything the delete removes counts: the hidden folder and its
        // `.md` (no note), the image and the hidden file.
        assert_eq!(
            check("delete_folder", r#"{"path":"old"}"#),
            DeleteCheck::Ask(DeleteSubject::Folder {
                path: "old".into(),
                notes: 2,
                files: 3,
                folders: 3,
            })
        );
        let question = |args| match check("delete_folder", args) {
            DeleteCheck::Ask(subject) => subject.question(),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            question(r#"{"path":"assets"}"#),
            "Delete the folder assets with 2 files?"
        );
        assert_eq!(
            question(r#"{"path":"blank"}"#),
            "Delete the folder blank with 1 file?"
        );
        assert_eq!(
            question(r#"{"path":"void"}"#),
            "Delete the empty folder void?"
        );
        // Nothing to ask about: the tool's own error goes to the model.
        assert_eq!(
            check("delete_note", r#"{"slug":"ghost"}"#),
            DeleteCheck::Proceed
        );
        assert_eq!(
            check("delete_folder", r#"{"path":"ghost"}"#),
            DeleteCheck::Proceed
        );
        assert_eq!(
            check("delete_folder", r#"{"path":"Volvo.md"}"#),
            DeleteCheck::Proceed,
            "a note is not a folder"
        );
        assert_eq!(
            check("delete_folder", r#"{"path":"../x"}"#),
            DeleteCheck::Proceed,
            "the tool refuses the path itself"
        );
        assert_eq!(check("delete_note", "not json"), DeleteCheck::Proceed);
        assert_eq!(
            check("delete_note", r#"{"name":"x"}"#),
            DeleteCheck::Proceed
        );
        assert_eq!(
            check("read_note", r#"{"slug":"Volvo"}"#),
            DeleteCheck::Proceed
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_read_is_refused_without_asking() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("old/locked")).unwrap();
        std::fs::write(dir.path().join("old/locked/secret.png"), "s").unwrap();
        let cave: SharedCave = Arc::new(Mutex::new(Some(
            crate::cave::Cave::open(dir.path().to_path_buf()).unwrap(),
        )));
        let locked = dir.path().join("old/locked");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let readable = std::fs::read_dir(&locked).is_ok();
        let checked = checked(&cave, "delete_folder", r#"{"path":"old"}"#);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        if readable {
            // Running as root: permissions do not stop the read.
            return;
        }
        match checked {
            DeleteCheck::Refuse(message) => {
                assert!(
                    message.contains("folder old could not be read"),
                    "{message}"
                )
            }
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn without_a_host_or_after_it_went_every_request_is_denied() {
        let subject = DeleteSubject::Note { slug: "a".into() };
        let (approvals, _requests) = Approvals::new();
        assert!(!approvals.ask(subject.clone()).await, "no host");

        let (approvals, mut requests) = Approvals::new();
        let approver = approvals.approver();
        let asking = tokio::spawn({
            let approvals = approvals.clone();
            let subject = subject.clone();
            async move { approvals.ask(subject).await }
        });
        let request = requests.recv().await.unwrap();
        assert_eq!(request.subject, subject);
        assert!(approvals.waiting());
        drop(approver);
        assert!(!asking.await.unwrap(), "the host went");
        assert!(!approvals.waiting());
        assert!(!approvals.ask(subject).await, "and stays gone");
    }

    use crate::agent::{Agent, AgentStream, AgentStreamItem};
    use granit_types::AgentConfig;
    use rig_agent::test_utils::{MockCompletionModel, MockStreamEvent};

    /// A cave of `files` (relative paths and their text).
    fn cave_of(files: &[&str]) -> (tempfile::TempDir, SharedCave) {
        let dir = tempfile::tempdir().unwrap();
        for name in files {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        }
        let cave = crate::cave::Cave::open(dir.path().to_path_buf()).unwrap();
        (dir, Arc::new(Mutex::new(Some(cave))))
    }

    /// A model whose first turn makes `calls` (tool and arguments) and
    /// whose second answers.
    fn model_calling(calls: &[(&str, serde_json::Value)]) -> MockCompletionModel {
        let mut first: Vec<_> = calls
            .iter()
            .enumerate()
            .map(|(ix, (tool, args))| {
                MockStreamEvent::tool_call(format!("t{ix}"), *tool, args.clone())
            })
            .collect();
        first.push(MockStreamEvent::final_response_with_default_usage());
        MockCompletionModel::from_stream_turns([
            first,
            vec![
                MockStreamEvent::text("Done."),
                MockStreamEvent::final_response_with_default_usage(),
            ],
        ])
    }

    async fn stream_of(model: &MockCompletionModel, cave: &SharedCave) -> AgentStream {
        Agent::with_model(
            model.clone(),
            cave.clone(),
            &AgentConfig::default(),
            "Test.",
        )
        .stream_with_history("Delete it", Vec::new())
        .await
        .unwrap()
    }

    /// What `stream` brings: each request (answered by `answer`, which
    /// also sees the cave's directory then) and each tool end as
    /// `(failed, denied)`, until the end; panics on an error.
    async fn drain(
        stream: &mut AgentStream,
        mut answer: impl FnMut(&ApprovalRequest) -> bool,
    ) -> (Vec<ApprovalRequest>, Vec<(bool, bool)>) {
        let approver = stream.approver();
        let (mut asked, mut ended) = (Vec::new(), Vec::new());
        while let Some(item) = stream.next_item().await {
            match item.unwrap() {
                AgentStreamItem::ApprovalRequested(request) => {
                    approver.answer(request.id, answer(&request));
                    asked.push(request);
                }
                AgentStreamItem::ToolEnded { failed, denied, .. } => ended.push((failed, denied)),
                _ => {}
            }
        }
        (asked, ended)
    }

    /// Whether the model's last request carries `text` (a tool result).
    fn model_was_told(model: &MockCompletionModel, text: &str) -> bool {
        let requests = model.requests();
        serde_json::to_string(&requests.last().unwrap().chat_history)
            .unwrap()
            .contains(text)
    }

    #[tokio::test]
    async fn an_allowed_delete_runs() {
        let (dir, cave) = cave_of(&["Volvo.md"]);
        let model = model_calling(&[("delete_note", serde_json::json!({ "slug": "volvo" }))]);
        let mut stream = stream_of(&model, &cave).await;
        let (asked, ended) = drain(&mut stream, |_| true).await;
        assert_eq!(
            asked
                .iter()
                .map(|r| r.subject.question())
                .collect::<Vec<_>>(),
            ["Delete the note Volvo?"]
        );
        assert_eq!(ended, [(false, false)]);
        assert!(!dir.path().join("Volvo.md").exists());
        assert!(!model_was_told(&model, DENIED_MESSAGE));
    }

    #[tokio::test]
    async fn a_denied_delete_leaves_the_cave_and_tells_the_model() {
        let (dir, cave) = cave_of(&["old/a.md", "old/deep/b.md"]);
        let model = model_calling(&[("delete_folder", serde_json::json!({ "path": "old" }))]);
        let mut stream = stream_of(&model, &cave).await;
        let (asked, ended) = drain(&mut stream, |_| false).await;
        assert_eq!(
            asked[0].subject.question(),
            "Delete the folder old with 2 notes and 1 folder?"
        );
        assert_eq!(ended, [(true, true)], "refused, not failed");
        assert!(dir.path().join("old/deep/b.md").exists());
        assert!(model_was_told(&model, DENIED_MESSAGE));
    }

    #[tokio::test]
    async fn without_an_approver_deletes_are_denied() {
        let (dir, cave) = cave_of(&["Volvo.md"]);
        let model = model_calling(&[("delete_note", serde_json::json!({ "slug": "Volvo" }))]);
        let mut stream = stream_of(&model, &cave).await;
        let (mut asked, mut ended) = (0, Vec::new());
        // No approver is taken.
        while let Some(item) = stream.next_item().await {
            match item.unwrap() {
                AgentStreamItem::ApprovalRequested(_) => asked += 1,
                AgentStreamItem::ToolEnded { failed, denied, .. } => ended.push((failed, denied)),
                _ => {}
            }
        }
        assert_eq!(asked, 0);
        assert_eq!(ended, [(true, true)]);
        assert!(dir.path().join("Volvo.md").exists());
        assert!(model_was_told(&model, DENIED_MESSAGE));
    }

    #[tokio::test]
    async fn a_call_that_deletes_nothing_runs_without_a_cave_open() {
        let cave: SharedCave = Arc::new(Mutex::new(None));
        let model = model_calling(&[("read_note", serde_json::json!({ "slug": "Volvo" }))]);
        let mut stream = stream_of(&model, &cave).await;
        let (asked, ended) = drain(&mut stream, |_| true).await;
        assert!(asked.is_empty());
        assert_eq!(ended, [(true, false)], "the tool's own failure");
        // The hook let it through: the tool ran and found no cave.
        assert!(!model_was_told(
            &model,
            "Checking what this call would delete"
        ));
        assert!(model_was_told(&model, "No cave is currently open"));
    }

    #[tokio::test]
    async fn a_missing_target_is_not_asked_about() {
        let (_dir, cave) = cave_of(&["Volvo.md"]);
        let model = model_calling(&[("delete_note", serde_json::json!({ "slug": "ghost" }))]);
        let mut stream = stream_of(&model, &cave).await;
        let (asked, ended) = drain(&mut stream, |_| true).await;
        assert!(asked.is_empty());
        assert_eq!(ended, [(true, false)], "the tool's own failure");
        assert!(model_was_told(&model, "Note not found: ghost"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_unreadable_folder_is_not_deleted() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, cave) = cave_of(&["old/a.md", "old/locked/b.png"]);
        let locked = dir.path().join("old/locked");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read_dir(&locked).is_ok() {
            // Running as root: permissions do not stop the read.
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }
        let model = model_calling(&[("delete_folder", serde_json::json!({ "path": "old" }))]);
        let mut stream = stream_of(&model, &cave).await;
        let (asked, ended) = drain(&mut stream, |_| true).await;
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(asked.is_empty());
        assert_eq!(ended, [(true, false)], "failed, not denied by the user");
        assert!(dir.path().join("old/a.md").exists());
        assert!(dir.path().join("old/locked/b.png").exists());
        assert!(model_was_told(&model, "could not be read"));
    }

    #[tokio::test]
    async fn several_deletes_are_asked_about_one_at_a_time_in_order() {
        let (dir, cave) = cave_of(&["a.md", "b.md", "c.md"]);
        let model = model_calling(&[
            ("delete_note", serde_json::json!({ "slug": "a" })),
            ("delete_note", serde_json::json!({ "slug": "b" })),
            ("delete_note", serde_json::json!({ "slug": "c" })),
        ]);
        let mut stream = stream_of(&model, &cave).await;
        let path = dir.path().to_path_buf();
        // When each is asked, the ones before it have been done.
        let mut seen = Vec::new();
        let (asked, ended) = drain(&mut stream, |request| {
            seen.push((
                path.join("a.md").exists(),
                path.join("b.md").exists(),
                path.join("c.md").exists(),
            ));
            // Allow all but b.
            request.subject != DeleteSubject::Note { slug: "b".into() }
        })
        .await;
        let slugs: Vec<_> = asked.iter().map(|r| r.subject.question()).collect();
        assert_eq!(
            slugs,
            [
                "Delete the note a?",
                "Delete the note b?",
                "Delete the note c?"
            ]
        );
        assert_eq!(
            seen,
            [(true, true, true), (false, true, true), (false, true, true)]
        );
        assert_eq!(ended, [(false, false), (true, true), (false, false)]);
        assert!(path.join("b.md").exists());
        assert!(!path.join("c.md").exists());
    }

    #[tokio::test]
    async fn a_reply_dropped_while_asking_deletes_nothing() {
        let (dir, cave) = cave_of(&["Volvo.md"]);
        let model = model_calling(&[("delete_note", serde_json::json!({ "slug": "Volvo" }))]);
        let mut stream = stream_of(&model, &cave).await;
        let approver = stream.approver();
        let request = loop {
            if let AgentStreamItem::ApprovalRequested(request) =
                stream.next_item().await.unwrap().unwrap()
            {
                break request;
            }
        };
        drop(stream);
        approver.answer(request.id, true);
        tokio::task::yield_now().await;
        assert!(dir.path().join("Volvo.md").exists());
    }

    #[tokio::test(start_paused = true)]
    async fn waiting_for_the_answer_never_times_out() {
        let (dir, cave) = cave_of(&["Volvo.md"]);
        let model = model_calling(&[("delete_note", serde_json::json!({ "slug": "Volvo" }))]);
        let mut stream = stream_of(&model, &cave).await;
        let approver = stream.approver();
        let mut items = Vec::new();
        while let Some(item) = stream.next_item().await {
            // A timeout would be an error item here.
            let item = item.unwrap();
            if let AgentStreamItem::ApprovalRequested(request) = &item {
                // The user answers after far longer than the item timeout;
                // the paused clock jumps to it once everything waits.
                let approver = approver.clone();
                let id = request.id;
                tokio::spawn(async move {
                    tokio::time::sleep(AgentStream::ITEM_TIMEOUT * 3).await;
                    approver.answer(id, true);
                });
            }
            items.push(item);
        }
        assert!(matches!(items.last(), Some(AgentStreamItem::Done(_))));
        assert!(!dir.path().join("Volvo.md").exists());
    }

    #[tokio::test(start_paused = true)]
    async fn the_bound_holds_again_once_answered() {
        // A stream that never yields after its request was answered still
        // times out: only the wait for the user is unbounded.
        let (approvals, _requests) = Approvals::new();
        let mut stream = AgentStream::from_items(Vec::new());
        stream.inner = Box::pin(futures::stream::pending());
        stream.approvals = approvals.clone();
        let approver = stream.approver();
        let asking = tokio::spawn({
            let approvals = approvals.clone();
            async move {
                approvals
                    .ask(DeleteSubject::Note { slug: "a".into() })
                    .await
            }
        });
        tokio::task::yield_now().await;
        assert!(approvals.waiting());
        let answering = tokio::spawn(async move {
            tokio::time::sleep(AgentStream::ITEM_TIMEOUT * 2).await;
            approver.answer(0, true);
        });
        let started = tokio::time::Instant::now();
        let item = stream.next_item().await;
        assert!(matches!(
            item,
            Some(Err(crate::agent::AgentError::StreamTimeout(_)))
        ));
        assert!(
            started.elapsed() >= AgentStream::ITEM_TIMEOUT * 3,
            "the answer after 240 s, then the 120 s bound: {:?}",
            started.elapsed()
        );
        assert!(asking.await.unwrap());
        answering.await.unwrap();
    }

    #[tokio::test]
    async fn an_answer_reaches_its_request_once() {
        let (approvals, mut requests) = Approvals::new();
        let approver = approvals.approver();
        for allow in [true, false] {
            let asking = tokio::spawn({
                let approvals = approvals.clone();
                async move {
                    approvals
                        .ask(DeleteSubject::Note { slug: "a".into() })
                        .await
                }
            });
            let request = requests.recv().await.unwrap();
            approver.answer(request.id + 100, true);
            assert!(approvals.waiting(), "another id answers nothing");
            approver.answer(request.id, allow);
            approver.answer(request.id, !allow);
            assert_eq!(asking.await.unwrap(), allow);
        }
        approver.deny_all();
        assert!(
            !approvals
                .ask(DeleteSubject::Note { slug: "a".into() })
                .await
        );
    }
}
