//! What a running reply is doing, for a host's status line: the main
//! argument of each tool call ([`tool_call_info`]), the phrase that says
//! what a call does ([`tool_phrase`]), and the state of a reply between its
//! stream items ([`ReplyActivity`]).
//!
//! Every tool of the catalogue (`tools::tool_info_list`) has its main
//! argument and its phrase here, so the two stay in one place.

use std::time::Instant;

use granit_types::ToolCallInfo;
use rig_core::message::ToolCall;

use super::AgentStreamItem;

/// What the status line says while the model works and no tool runs.
pub const THINKING: &str = "Thinking…";

/// What the status line says while a delete waits for the user.
pub const WAITING: &str = "Waiting for you…";

/// The tool name of `call` and its main argument, as the chat shows it.
///
/// Most tools show one argument as it was given. Three kinds of tool show
/// what the call asks for, which [`tool_phrase`] reads back:
///
/// - `list_notes`: its `query`, else `#tag`, else `folder/`, then
///   ` · since <modified_since>` and ` · not <exclude_folder>/` when given
///   (`#work · since 2026-11-20 · not brain/`, or `· since 2026-11-20`
///   without a main filter); nothing without a filter.
/// - `update_note`: the slug; without `content`, then ` · ` and the
///   fields it sets (`Volvo · tags, favorite`).
/// - `move_note` / `move_folder`: the note or folder, then ` → ` and the
///   target: the new name alone for a rename (`Volvo → Saab`), the folder
///   with a trailing `/` for a move (`Volvo → projects/`, `/` for the cave
///   root), the folder and the name for both (`Volvo → projects/Saab`).
pub(crate) fn tool_call_info(call: &ToolCall) -> ToolCallInfo {
    let name = call.function.name.as_str().to_string();
    let args = &call.function.arguments;

    let key = match name.as_str() {
        "read_note" | "delete_note" | "edit_note" | "append_note" | "list_todos"
        | "toggle_todo" => Some("slug"),
        "search_content" | "semantic_search" | "web_search" => Some("query"),
        "web_fetch" => Some("url"),
        "open_daily_note" => Some("date"),
        "create_note" | "use_skill" | "read_agent_doc" | "write_agent_doc" => Some("name"),
        "create_folder" | "delete_folder" => Some("path"),
        _ => None,
    };

    let param = match name.as_str() {
        "list_notes" => list_notes_param(args),
        "update_note" => update_param(args),
        "move_note" => move_param(args, "slug", "folder"),
        "move_folder" => move_param(args, "path", "parent"),
        _ => key.and_then(|k| args.get(k)?.as_str().map(String::from)),
    };

    ToolCallInfo { name, param }
}

/// The arguments of a tool call.
type Args = serde_json::Map<String, serde_json::Value>;

/// The string argument `key` of `args`, trimmed, `None` when blank.
fn arg<'a>(args: &'a Args, key: &str) -> Option<&'a str> {
    args.get(key)?
        .as_str()
        .map(str::trim)
        .filter(|a| !a.is_empty())
}

/// What a `list_notes` call filters by (see [`tool_call_info`]).
fn list_notes_param(args: &Args) -> Option<String> {
    let folder = |key| {
        arg(args, key)
            .map(|folder| folder.trim_matches('/'))
            .filter(|folder| !folder.is_empty())
    };
    let main = arg(args, "query")
        .map(String::from)
        .or_else(|| arg(args, "tag").map(|tag| format!("#{}", tag.trim_start_matches('#'))))
        .or_else(|| folder("folder").map(|folder| format!("{folder}/")));
    let qualifiers: Vec<String> = arg(args, "modified_since")
        .map(|since| format!("{LIST_NOTES_SINCE}{since}"))
        .into_iter()
        .chain(folder("exclude_folder").map(|folder| format!("{LIST_NOTES_NOT}{folder}/")))
        .collect();
    match main {
        Some(main) => Some(
            std::iter::once(main)
                .chain(qualifiers)
                .collect::<Vec<_>>()
                .join(LIST_NOTES_SEPARATOR),
        ),
        None if qualifiers.is_empty() => None,
        None => Some(format!(
            "{LIST_NOTES_NO_MAIN}{}",
            qualifiers.join(LIST_NOTES_SEPARATOR)
        )),
    }
}

/// Between the parts of a `list_notes` call's main argument. A qualifier
/// (`since …`, `not …`) is only ever read after it, so a query such as
/// `not done` stays a query.
const LIST_NOTES_SEPARATOR: &str = " · ";
/// Where a `list_notes` call without a main filter starts its qualifiers:
/// the separator after an empty main filter, as the argument is trimmed.
const LIST_NOTES_NO_MAIN: &str = "· ";
/// Before a `list_notes` call's `modified_since`.
const LIST_NOTES_SINCE: &str = "since ";
/// Before a `list_notes` call's `exclude_folder`.
const LIST_NOTES_NOT: &str = "not ";

/// The fields an `update_note` call without `content` sets, in the order
/// [`update_param`] lists them.
const UPDATE_FIELDS: [&str; 4] = ["tags", "favorite", "icon", "presentation"];

/// What an `update_note` call changes (see [`tool_call_info`]): its slug,
/// and when it leaves the body alone, ` · ` and the fields it sets.
fn update_param(args: &Args) -> Option<String> {
    let slug = arg(args, "slug")?;
    if args.get("content").is_some_and(|c| !c.is_null()) {
        return Some(slug.to_string());
    }
    let fields: Vec<&str> = UPDATE_FIELDS
        .into_iter()
        .filter(|field| args.get(*field).is_some_and(|v| !v.is_null()))
        .collect();
    if fields.is_empty() {
        return Some(slug.to_string());
    }
    Some(format!("{slug} · {}", fields.join(", ")))
}

/// The phrase of an `update_note` call whose argument [`update_param`]
/// made: a call that sets only fields updates the note, one with a body
/// rewrites it.
fn update_phrase(param: Option<&str>) -> String {
    match param {
        None => "Updating a note".to_string(),
        Some(param) => match param.rsplit_once(" · ") {
            Some((slug, _)) => format!("Updating {slug}"),
            None => format!("Rewriting {param}"),
        },
    }
}

/// What a `move_note` / `move_folder` call does (see [`tool_call_info`]):
/// `source` names the note or folder, `target` the folder it goes to.
fn move_param(args: &Args, source: &str, target: &str) -> Option<String> {
    let source = arg(args, source)?;
    let new_name = arg(args, "new_name");
    // An empty folder is the cave root, so it counts as given.
    let folder = args
        .get(target)
        .and_then(|f| f.as_str())
        .map(|f| f.trim().trim_matches('/'));
    let to = match (folder, new_name) {
        (None, None) => return Some(source.to_string()),
        (None, Some(name)) => name.to_string(),
        (Some(""), name) => format!("/{}", name.unwrap_or_default()),
        (Some(folder), name) => format!("{folder}/{}", name.unwrap_or_default()),
    };
    Some(format!("{source} → {to}"))
}

/// The phrase of a `move_note` / `move_folder` call whose argument
/// [`move_param`] made, `what` naming the moved thing ("" or "the folder ").
fn move_phrase(param: Option<&str>, what: &str, without: &str) -> String {
    let Some(param) = param else {
        return without.to_string();
    };
    let Some((source, to)) = param.split_once(" → ") else {
        return format!("Moving {what}{param}");
    };
    let Some((folder, name)) = to.rsplit_once('/') else {
        return format!("Renaming {what}{source} to {to}");
    };
    let folder = if folder.is_empty() {
        "the cave root"
    } else {
        folder
    };
    match name {
        "" => format!("Moving {what}{source} to {folder}"),
        name => format!("Moving {what}{source} to {folder} as {name}"),
    }
}

/// The phrase of a `list_notes` call whose argument [`list_notes_param`]
/// made.
fn list_notes_phrase(param: Option<&str>) -> String {
    /// The part of `param` after its last separator when it starts with
    /// `prefix`, without it; `param` is then what comes before.
    fn take_last<'a>(param: &mut &'a str, prefix: &str) -> Option<&'a str> {
        let (rest, last) = param.rsplit_once(LIST_NOTES_SEPARATOR)?;
        let value = last.strip_prefix(prefix)?;
        *param = rest;
        Some(value)
    }
    let param = param.unwrap_or_default();
    // Without a main filter the qualifiers follow an empty one.
    let padded = match param.strip_prefix(LIST_NOTES_NO_MAIN) {
        Some(_) => format!(" {param}"),
        None => param.to_string(),
    };
    // The qualifiers trail the main filter, `since` before `not`.
    let mut main = padded.as_str();
    let not = take_last(&mut main, LIST_NOTES_NOT).map(|f| f.trim_end_matches('/'));
    let since = take_last(&mut main, LIST_NOTES_SINCE);
    let mut phrase = list_notes_main_phrase(Some(main).filter(|m| !m.is_empty()));
    if let Some(folder) = not {
        phrase.push_str(&format!(" outside {folder}"));
    }
    if let Some(date) = since {
        phrase.push_str(&format!(" changed since {date}"));
    }
    phrase
}

/// The phrase of a `list_notes` call's main filter: its query, `#tag` or
/// `folder/`.
fn list_notes_main_phrase(param: Option<&str>) -> String {
    match param {
        None => "Listing notes".to_string(),
        Some(p) if p.starts_with('#') && p.len() > 1 => format!("Listing notes tagged {}", &p[1..]),
        Some(p) if p.ends_with('/') && p.len() > 1 => {
            format!("Listing the notes in {}", p.trim_end_matches('/'))
        }
        Some(p) => format!("Searching note names for “{p}”"),
    }
}

/// What the tool call `call` is doing, as a verb phrase with its main
/// argument and a trailing ellipsis: "Reading Volvo…", "Searching notes for
/// “brakes”…", "Fetching example.com…" (only the host of a URL). A tool
/// this does not know shows its name.
pub fn tool_phrase(call: &ToolCallInfo) -> String {
    let param = call
        .param
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty());
    let quoted = || param.map(|p| format!("“{p}”"));
    let phrase = match call.name.as_str() {
        "read_note" => with(param, "Reading", "Reading the open note"),
        "list_notes" => list_notes_phrase(param),
        "create_note" => with(param, "Creating", "Creating a note"),
        "update_note" => update_phrase(param),
        "edit_note" => with(param, "Editing", "Editing the open note"),
        "append_note" => with(param, "Adding to", "Adding to the open note"),
        "delete_note" => with(param, "Deleting", "Deleting a note"),
        "move_note" => move_phrase(param, "", "Moving a note"),
        "create_folder" => with(param, "Creating the folder", "Creating a folder"),
        "move_folder" => move_phrase(param, "the folder ", "Moving a folder"),
        "delete_folder" => with(param, "Deleting the folder", "Deleting a folder"),
        "open_daily_note" => with(
            param,
            "Opening the daily note of",
            "Opening today's daily note",
        ),
        "list_folders" => "Listing folders".to_string(),
        "search_content" => with(
            quoted().as_deref(),
            "Searching notes for",
            "Searching notes",
        ),
        "semantic_search" => with(
            quoted().as_deref(),
            "Looking for notes about",
            "Looking for related notes",
        ),
        "list_templates" => "Listing templates".to_string(),
        "list_tags" => "Listing tags".to_string(),
        "list_broken_links" => "Looking for broken links".to_string(),
        "list_todos" => with(param, "Listing the todos of", "Listing todos"),
        "toggle_todo" => with(param, "Checking a todo in", "Checking a todo"),
        "use_skill" => with(param, "Using the skill", "Using a skill"),
        "read_agent_doc" => with(param, "Reading", "Reading an agent file"),
        "write_agent_doc" => with(param, "Writing", "Writing an agent file"),
        "web_fetch" => with(
            param.map(url_host).as_deref(),
            "Fetching",
            "Fetching a web page",
        ),
        "web_search" => with(
            quoted().as_deref(),
            "Searching the web for",
            "Searching the web",
        ),
        other => format!("Running {other}"),
    };
    format!("{phrase}…")
}

/// `verb param`, or `without` when there is no argument.
fn with(param: Option<&str>, verb: &str, without: &str) -> String {
    match param {
        Some(param) => format!("{verb} {param}"),
        None => without.to_string(),
    }
}

/// The host of `url` without a leading `www.`, or `url` itself when it is
/// not a URL with a host.
fn url_host(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_string))
        .map(|host| {
            host.strip_prefix("www.")
                .map(str::to_string)
                .unwrap_or(host)
        })
        .unwrap_or_else(|| url.to_string())
}

/// How many lines of the current thought the status line shows at most
/// ([`ReplyActivity::thought_tail`]).
pub const THOUGHT_TAIL_LINES: usize = 4;

/// The most characters of the current thought the status line is handed:
/// more than its [`THOUGHT_TAIL_LINES`] can show wrapped in a narrow panel,
/// so a long line costs nothing to lay out.
const THOUGHT_TAIL_CHARS: usize = 600;

/// What a running reply is doing, kept by a host from the stream's items
/// ([`Self::update`]) for its status line ([`Self::label`]).
///
/// A new reply is thinking. Reply text hides the status until the model
/// begins writing a tool call (thinking again) or a call starts; a running
/// call shows its phrase, several at once "Running N tools…"; once the
/// calls end the model is thinking again.
///
/// Reasoning the model streams is a thought: it starts with the first
/// reasoning item and lasts until any other item that reports something
/// follows (text, a tool call, the end of the run), which hands it back
/// from [`Self::update`]. While it lasts the status says "Thinking…" and
/// [`Self::thought_tail`] has its last lines. A model that interleaves
/// reasoning and tool calls has several thoughts in one reply.
///
/// **How long a thought took** ([`Self::follow`], [`Self::end_thought_at`]):
/// from the last instant the model was busy with something else (the reply
/// was sent, [`Self::started_at`]; or the last item that was neither
/// reasoning nor `Other`: text, a tool call, a tool's end, after which the
/// next model call begins) to the item that ends the thought. Not from the
/// thought's first reasoning item: rig opens a reasoning part
/// (`StreamEvent::Start`) only with its first text, and one with no text at
/// all (Anthropic's `redacted_thinking`, or thinking whose display is
/// omitted, which streams only its signature) only when the part closes,
/// right before the text or call that follows it. Its first item then
/// comes when the thought is over, and timing from it read about 0 s. The
/// length includes the wait for the model's first token.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReplyActivity {
    /// The tool calls running now, by id, in start order.
    running: Vec<(String, ToolCallInfo)>,
    /// Reply text has streamed since the model last began a tool call.
    text: bool,
    /// The reasoning of the thought in progress (empty for a redacted one).
    thought: Option<String>,
    /// A delete waits for the user's answer.
    waiting: bool,
    /// Since when the model has been working on what it does now: the
    /// reply's start, else the last item that was neither reasoning nor
    /// `Other` (see [`Self::follow`]). `None` for an untimed activity.
    busy_since: Option<Instant>,
    /// When the thought in progress began, for [`Self::follow`].
    thought_since: Option<Instant>,
}

/// A thought that ended, from [`ReplyActivity::follow`] or
/// [`ReplyActivity::end_thought_at`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndedThought {
    /// The reasoning streamed in it (empty when the provider sent none of
    /// its text).
    pub reasoning: String,
    /// How long the model thought, in whole seconds (rounded).
    pub seconds: u64,
}

impl ReplyActivity {
    /// The activity of a reply sent at `now`: its first thought is timed
    /// from then.
    pub fn started_at(now: Instant) -> Self {
        Self {
            busy_since: Some(now),
            ..Self::default()
        }
    }

    /// Follow one stream item that arrived at `now` ([`Self::update`]),
    /// and hand back the thought it ended with how long it took (see the
    /// type's docs for where a thought's time starts).
    pub fn follow(&mut self, item: &AgentStreamItem, now: Instant) -> Option<EndedThought> {
        if matches!(item, AgentStreamItem::Reasoning(_)) && !self.is_thinking() {
            self.thought_since = Some(self.busy_since.unwrap_or(now));
        }
        let ended = self.update(item);
        if !matches!(item, AgentStreamItem::Reasoning(_) | AgentStreamItem::Other) {
            self.busy_since = Some(now);
        }
        ended.map(|reasoning| self.timed(reasoning, now))
    }

    /// End the thought in progress at `now`, if there is one, and hand it
    /// back with its length: for a reply that is stopped or fails while the
    /// model thinks.
    pub fn end_thought_at(&mut self, now: Instant) -> Option<EndedThought> {
        let reasoning = self.end_thought()?;
        Some(self.timed(reasoning, now))
    }

    /// `reasoning`, the thought that just ended at `now`, with its length.
    fn timed(&mut self, reasoning: String, now: Instant) -> EndedThought {
        let seconds = self.thought_since.take().map_or(0, |since| {
            now.saturating_duration_since(since).as_secs_f64().round() as u64
        });
        EndedThought { reasoning, seconds }
    }

    /// Follow one stream item. Returns the thought it ended, the reasoning
    /// streamed since the thought began (empty when the provider sent none
    /// of its text), when `item` is anything but reasoning or an item that
    /// reports nothing (`Other`).
    pub fn update(&mut self, item: &AgentStreamItem) -> Option<String> {
        match item {
            AgentStreamItem::Reasoning(delta) => {
                self.text = false;
                let thought = self.thought.get_or_insert_default();
                // An empty item opens a reasoning part: a part after one
                // with text starts a paragraph of its own, so several parts
                // of one thought do not run together.
                if delta.is_empty() && !thought.trim().is_empty() && !thought.ends_with("\n\n") {
                    thought.push_str(if thought.ends_with('\n') {
                        "\n"
                    } else {
                        "\n\n"
                    });
                }
                thought.push_str(delta);
                return None;
            }
            AgentStreamItem::Other => return None,
            AgentStreamItem::Text(_) => return self.text_arrived(),
            AgentStreamItem::ToolCallOpened => self.text = false,
            // Ids need not be unique (a provider may reuse one), so a start
            // adds a call and an end removes the oldest call of its id.
            AgentStreamItem::ToolStarted { id, call } => {
                self.text = false;
                self.running.push((id.clone(), call.clone()));
            }
            AgentStreamItem::ToolEnded { id, .. } => {
                if let Some(at) = self.running.iter().position(|(running, _)| running == id) {
                    self.running.remove(at);
                }
            }
            AgentStreamItem::ApprovalRequested(_) => self.waiting = true,
            AgentStreamItem::Done(_) => {}
        }
        self.end_thought()
    }

    /// The user answered the delete that waited ([`Self::is_waiting`]).
    pub fn approval_answered(&mut self) {
        self.waiting = false;
    }

    /// Whether a delete waits for the user's answer: from its
    /// [`AgentStreamItem::ApprovalRequested`] until
    /// [`Self::approval_answered`].
    pub fn is_waiting(&self) -> bool {
        self.waiting
    }

    /// Reply text arrived: the status hides until a tool call starts.
    /// Returns the thought the text ended, as [`Self::update`] does.
    pub fn text_arrived(&mut self) -> Option<String> {
        self.text = true;
        self.end_thought()
    }

    /// End the thought in progress, if there is one, and hand it back: for
    /// a reply that is stopped or fails while the model thinks.
    pub fn end_thought(&mut self) -> Option<String> {
        self.thought.take()
    }

    /// Whether the model is in a thought.
    pub fn is_thinking(&self) -> bool {
        self.thought.is_some()
    }

    /// The last [`THOUGHT_TAIL_LINES`] lines of the thought in progress,
    /// for the status line to show under its label (which clips them to
    /// as many wrapped lines, keeping the newest). `None` while the model
    /// is not thinking, or its thought has no text yet.
    pub fn thought_tail(&self) -> Option<&str> {
        let thought = self.thought.as_deref()?.trim_end();
        let start = thought
            .rmatch_indices('\n')
            .nth(THOUGHT_TAIL_LINES - 1)
            .map_or(0, |(at, _)| at + 1);
        let mut tail = &thought[start..];
        if let Some((cut, _)) = tail.char_indices().rev().nth(THOUGHT_TAIL_CHARS - 1) {
            tail = &tail[cut..];
        }
        let tail = tail.trim_start();
        (!tail.is_empty()).then_some(tail)
    }

    /// The tool calls started and not ended, in start order: what a reply
    /// that is stopped or fails leaves running.
    pub fn running(&self) -> impl Iterator<Item = &ToolCallInfo> {
        self.running.iter().map(|(_, call)| call)
    }

    /// What the status line says, `None` while reply text streams; while a
    /// delete waits for the user, "Waiting for you…" whatever else goes on.
    pub fn label(&self) -> Option<String> {
        if self.waiting {
            return Some(WAITING.to_string());
        }
        match self.running.as_slice() {
            [] if self.text => None,
            [] => Some(THINKING.to_string()),
            [(_, call)] => Some(tool_phrase(call)),
            several => Some(format!("Running {} tools…", several.len())),
        }
    }
}

/// What the chat shows for a thought that took `seconds`: "Thought for
/// 12 s", from a minute on "Thought for 1 min 5 s" (or "Thought for 2 min"
/// on the minute). A thought shorter than a second shows as 1 s.
pub fn thought_label(seconds: u64) -> String {
    let seconds = seconds.max(1);
    match (seconds / 60, seconds % 60) {
        (0, s) => format!("Thought for {s} s"),
        (m, 0) => format!("Thought for {m} min"),
        (m, s) => format!("Thought for {m} min {s} s"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::FinishedTurn;

    fn call(name: &str, param: Option<&str>) -> ToolCallInfo {
        ToolCallInfo {
            name: name.to_string(),
            param: param.map(String::from),
        }
    }

    #[test]
    fn every_catalogued_tool_has_a_phrase_of_its_own() {
        for tool in crate::agent::tools::tool_info_list() {
            let phrase = tool_phrase(&call(&tool.name, None));
            assert_ne!(
                phrase,
                format!("Running {}…", tool.name),
                "{} has no phrase",
                tool.name
            );
            assert!(phrase.ends_with('…'), "{phrase}");
            assert!(!phrase.contains('_'), "{phrase}");
        }
    }

    #[test]
    fn phrases_name_the_main_argument() {
        assert_eq!(
            tool_phrase(&call("read_note", Some("Volvo"))),
            "Reading Volvo…"
        );
        assert_eq!(
            tool_phrase(&call("read_note", None)),
            "Reading the open note…"
        );
        assert_eq!(
            tool_phrase(&call("list_broken_links", None)),
            "Looking for broken links…"
        );
        assert_eq!(
            tool_phrase(&call("search_content", Some("brakes"))),
            "Searching notes for “brakes”…"
        );
        assert_eq!(
            tool_phrase(&call("web_fetch", Some("https://www.example.com/a/b?c=d"))),
            "Fetching example.com…"
        );
        assert_eq!(
            tool_phrase(&call("web_fetch", Some("not a url"))),
            "Fetching not a url…"
        );
        assert_eq!(
            tool_phrase(&call("open_daily_note", Some("2026-11-29"))),
            "Opening the daily note of 2026-11-29…"
        );
        // A blank argument counts as none.
        assert_eq!(
            tool_phrase(&call("web_search", Some("  "))),
            "Searching the web…"
        );
        assert_eq!(
            tool_phrase(&call("mystery_tool", Some("x"))),
            "Running mystery_tool…"
        );
    }

    #[test]
    fn every_catalogued_main_argument_is_one_its_phrase_uses() {
        // A tool whose main argument is picked shows it in its phrase.
        for tool in crate::agent::tools::tool_info_list() {
            let without = tool_phrase(&call(&tool.name, None));
            let shown = tool_phrase(&call(&tool.name, Some("https://zz.example/")));
            let picks = tool_call_info(&rig_core::message::ToolCall::from_wire(
                "c",
                rig_core::message::ToolFunction::new(
                    rig_core::message::ToolName::new(tool.name.as_str()).unwrap(),
                    serde_json::json!({
                        "slug": "s", "query": "q", "url": "u", "date": "d",
                        "name": "n", "path": "p",
                    }),
                ),
            ))
            .param
            .is_some();
            assert_eq!(picks, shown != without, "{}", tool.name);
        }
    }

    /// The status phrase of a call of `name` with `args`.
    fn phrase_of(name: &str, args: serde_json::Value) -> (Option<String>, String) {
        let info = tool_call_info(&rig_core::message::ToolCall::from_wire(
            "c",
            rig_core::message::ToolFunction::new(
                rig_core::message::ToolName::new(name).unwrap(),
                args,
            ),
        ));
        let phrase = tool_phrase(&info);
        (info.param, phrase)
    }

    #[test]
    fn list_notes_says_what_it_filters_by() {
        use serde_json::json;
        assert_eq!(
            phrase_of("list_notes", json!({})),
            (None, "Listing notes…".to_string())
        );
        assert_eq!(
            phrase_of("list_notes", json!({ "query": "volvo", "tag": "car" })),
            (
                Some("volvo".to_string()),
                "Searching note names for “volvo”…".to_string()
            )
        );
        assert_eq!(
            phrase_of("list_notes", json!({ "tag": "#car", "folder": "work" })),
            (
                Some("#car".to_string()),
                "Listing notes tagged car…".to_string()
            )
        );
        assert_eq!(
            phrase_of(
                "list_notes",
                json!({ "folder": "/work/", "sort": "modified" })
            ),
            (
                Some("work/".to_string()),
                "Listing the notes in work…".to_string()
            )
        );
        assert_eq!(phrase_of("list_notes", json!({ "folder": "/" })).0, None);
    }

    #[test]
    fn list_notes_shows_its_date_and_excluded_folder() {
        use serde_json::json;
        assert_eq!(
            phrase_of("list_notes", json!({ "modified_since": "2026-11-20" })),
            (
                Some("· since 2026-11-20".to_string()),
                "Listing notes changed since 2026-11-20…".to_string()
            )
        );
        assert_eq!(
            phrase_of("list_notes", json!({ "exclude_folder": "/brain/" })),
            (
                Some("· not brain/".to_string()),
                "Listing notes outside brain…".to_string()
            )
        );
        assert_eq!(
            phrase_of(
                "list_notes",
                json!({ "modified_since": "2026-11-20", "exclude_folder": "brain" })
            ),
            (
                Some("· since 2026-11-20 · not brain/".to_string()),
                "Listing notes outside brain changed since 2026-11-20…".to_string()
            )
        );
        // A query that reads like a qualifier stays a query.
        assert_eq!(
            phrase_of("list_notes", json!({ "query": "not done" })),
            (
                Some("not done".to_string()),
                "Searching note names for “not done”…".to_string()
            )
        );
        assert_eq!(
            phrase_of("list_notes", json!({ "query": "since 2020" })).1,
            "Searching note names for “since 2020”…"
        );
        assert_eq!(
            phrase_of(
                "list_notes",
                json!({ "query": "not done", "exclude_folder": "brain" })
            )
            .1,
            "Searching note names for “not done” outside brain…"
        );
        assert_eq!(
            phrase_of(
                "list_notes",
                json!({
                    "tag": "work",
                    "modified_since": "2026-11-20 08:00:00",
                    "exclude_folder": "brain",
                })
            ),
            (
                Some("#work · since 2026-11-20 08:00:00 · not brain/".to_string()),
                "Listing notes tagged work outside brain changed since 2026-11-20 08:00:00…"
                    .to_string()
            )
        );
        assert_eq!(
            phrase_of(
                "list_notes",
                json!({ "folder": "work", "modified_since": "2026-11-20" })
            )
            .1,
            "Listing the notes in work changed since 2026-11-20…"
        );
        assert_eq!(
            phrase_of(
                "list_notes",
                json!({ "modified_since": " ", "exclude_folder": "/" })
            )
            .0,
            None
        );
    }

    #[test]
    fn update_note_tells_a_rewrite_from_a_field_change() {
        use serde_json::json;
        assert_eq!(
            phrase_of(
                "update_note",
                json!({ "slug": "Volvo", "content": "x", "tags": [] })
            ),
            (Some("Volvo".to_string()), "Rewriting Volvo…".to_string())
        );
        assert_eq!(
            phrase_of(
                "update_note",
                json!({ "slug": "Volvo", "favorite": true, "tags": ["car"], "content": null })
            ),
            (
                Some("Volvo · tags, favorite".to_string()),
                "Updating Volvo…".to_string()
            )
        );
        assert_eq!(
            phrase_of("update_note", json!({ "slug": "Volvo", "icon": "Star" })).1,
            "Updating Volvo…"
        );
        assert_eq!(phrase_of("update_note", json!({})).1, "Updating a note…");
    }

    #[test]
    fn append_note_names_its_note() {
        use serde_json::json;
        assert_eq!(
            phrase_of("append_note", json!({ "slug": "Volvo", "text": "- x" })),
            (Some("Volvo".to_string()), "Adding to Volvo…".to_string())
        );
        assert_eq!(
            phrase_of("append_note", json!({ "text": "- x" })).1,
            "Adding to the open note…"
        );
    }

    #[test]
    fn move_note_and_move_folder_tell_a_rename_from_a_move() {
        use serde_json::json;
        let rename = phrase_of("move_note", json!({ "slug": "Volvo", "new_name": "Saab" }));
        assert_eq!(rename.0.as_deref(), Some("Volvo → Saab"));
        assert_eq!(rename.1, "Renaming Volvo to Saab…");
        let moved = phrase_of("move_note", json!({ "slug": "Volvo", "folder": "cars/" }));
        assert_eq!(moved.0.as_deref(), Some("Volvo → cars/"));
        assert_eq!(moved.1, "Moving Volvo to cars…");
        let root = phrase_of("move_note", json!({ "slug": "Volvo", "folder": "" }));
        assert_eq!(root.0.as_deref(), Some("Volvo → /"));
        assert_eq!(root.1, "Moving Volvo to the cave root…");
        let both = phrase_of(
            "move_note",
            json!({ "slug": "Volvo", "new_name": "Saab", "folder": "cars" }),
        );
        assert_eq!(both.0.as_deref(), Some("Volvo → cars/Saab"));
        assert_eq!(both.1, "Moving Volvo to cars as Saab…");
        let both_root = phrase_of(
            "move_note",
            json!({ "slug": "Volvo", "new_name": "Saab", "folder": "" }),
        );
        assert_eq!(both_root.1, "Moving Volvo to the cave root as Saab…");
        let neither = phrase_of("move_note", json!({ "slug": "Volvo" }));
        assert_eq!(neither.1, "Moving Volvo…");
        assert_eq!(phrase_of("move_note", json!({})).1, "Moving a note…");

        let rename = phrase_of("move_folder", json!({ "path": "a/b", "new_name": "c" }));
        assert_eq!(rename.1, "Renaming the folder a/b to c…");
        let moved = phrase_of("move_folder", json!({ "path": "a/b", "parent": "x" }));
        assert_eq!(moved.1, "Moving the folder a/b to x…");
        assert_eq!(phrase_of("move_folder", json!({})).1, "Moving a folder…");
    }

    fn started(id: &str, name: &str, param: &str) -> AgentStreamItem {
        AgentStreamItem::ToolStarted {
            id: id.to_string(),
            call: call(name, Some(param)),
        }
    }

    fn ended(id: &str, name: &str) -> AgentStreamItem {
        AgentStreamItem::ToolEnded {
            id: id.to_string(),
            call: call(name, None),
            failed: false,
            denied: false,
        }
    }

    #[test]
    fn a_delete_waiting_for_the_user_says_so_above_everything() {
        use crate::agent::{ApprovalRequest, DeleteSubject};
        let mut activity = ReplyActivity::default();
        activity.update(&reasoning("Delete it."));
        activity.update(&started("1", "delete_note", "Volvo"));
        assert_eq!(activity.label().as_deref(), Some("Deleting Volvo…"));

        let request = AgentStreamItem::ApprovalRequested(ApprovalRequest {
            id: 0,
            subject: DeleteSubject::Note {
                slug: "Volvo".into(),
            },
        });
        activity.update(&request);
        assert!(activity.is_waiting());
        assert_eq!(activity.label().as_deref(), Some(WAITING));
        activity.update(&reasoning("More."));
        activity.update(&AgentStreamItem::Text("x".into()));
        assert_eq!(activity.label().as_deref(), Some(WAITING), "it wins");

        activity.approval_answered();
        assert!(!activity.is_waiting());
        activity.update(&ended("1", "delete_note"));
        assert_eq!(activity.label(), None, "the text streams on");
    }

    #[test]
    fn the_label_follows_the_reply() {
        let mut activity = ReplyActivity::default();
        assert_eq!(activity.label().as_deref(), Some(THINKING));

        activity.update(&AgentStreamItem::Text("Let me look.".into()));
        assert_eq!(activity.label(), None, "text streams");

        activity.update(&started("1", "read_note", "Volvo"));
        assert_eq!(activity.label().as_deref(), Some("Reading Volvo…"));
        activity.update(&AgentStreamItem::Other);
        assert_eq!(activity.label().as_deref(), Some("Reading Volvo…"));

        activity.update(&ended("1", "read_note"));
        assert_eq!(activity.label().as_deref(), Some(THINKING), "between calls");

        activity.update(&started("2", "web_fetch", "https://example.com/x"));
        activity.update(&started("3", "list_tags", "x"));
        assert_eq!(activity.label().as_deref(), Some("Running 2 tools…"));
        activity.update(&ended("2", "web_fetch"));
        assert_eq!(activity.label().as_deref(), Some("Listing tags…"));
        activity.update(&ended("3", "list_tags"));
        // An end of a call that never started changes nothing.
        activity.update(&ended("4", "read_note"));
        assert_eq!(activity.label().as_deref(), Some(THINKING));

        activity.update(&AgentStreamItem::Text("Done.".into()));
        activity.update(&AgentStreamItem::Done(FinishedTurn::default()));
        assert_eq!(activity.label(), None);
    }

    #[test]
    fn a_tool_call_being_written_after_text_is_thinking_again() {
        let mut activity = ReplyActivity::default();
        activity.update(&AgentStreamItem::Text("Let me check.".into()));
        assert_eq!(activity.label(), None);
        activity.update(&AgentStreamItem::ToolCallOpened);
        assert_eq!(activity.label().as_deref(), Some(THINKING));
        activity.update(&started("1", "read_note", "Volvo"));
        assert_eq!(activity.label().as_deref(), Some("Reading Volvo…"));
    }

    #[test]
    fn calls_sharing_an_id_are_counted_apart() {
        let mut activity = ReplyActivity::default();
        activity.update(&started("dup", "read_note", "a"));
        activity.update(&started("dup", "read_note", "b"));
        assert_eq!(activity.label().as_deref(), Some("Running 2 tools…"));
        activity.update(&ended("dup", "read_note"));
        assert_eq!(activity.label().as_deref(), Some("Reading b…"));
        activity.update(&ended("dup", "read_note"));
        assert_eq!(activity.label().as_deref(), Some(THINKING));
        // The id again in a later turn.
        activity.update(&started("dup", "edit_note", "c"));
        assert_eq!(activity.label().as_deref(), Some("Editing c…"));
        activity.update(&ended("dup", "edit_note"));
        assert_eq!(activity.running().count(), 0);
    }

    fn reasoning(text: &str) -> AgentStreamItem {
        AgentStreamItem::Reasoning(text.to_string())
    }

    #[test]
    fn a_thought_lasts_until_something_else_follows() {
        let mut activity = ReplyActivity::default();
        assert!(!activity.is_thinking());
        assert_eq!(activity.update(&reasoning("")), None, "the part opens");
        assert!(activity.is_thinking());
        assert_eq!(activity.thought_tail(), None, "no text yet");
        activity.update(&reasoning("First, "));
        activity.update(&reasoning("look."));
        assert_eq!(activity.update(&AgentStreamItem::Other), None);
        assert_eq!(activity.label().as_deref(), Some(THINKING));
        assert_eq!(activity.thought_tail(), Some("First, look."));

        // A tool call ends the thought and hands it back.
        assert_eq!(
            activity.update(&AgentStreamItem::ToolCallOpened).as_deref(),
            Some("First, look.")
        );
        assert!(!activity.is_thinking());
        activity.update(&started("1", "read_note", "Volvo"));
        activity.update(&ended("1", "read_note"));

        // A second thought after the call, then text: the text ends it.
        activity.update(&reasoning("Now answer."));
        assert_eq!(activity.label().as_deref(), Some(THINKING));
        assert_eq!(
            activity
                .update(&AgentStreamItem::Text("Done.".into()))
                .as_deref(),
            Some("Now answer.")
        );
        assert_eq!(activity.label(), None);
        assert_eq!(activity.update(&AgentStreamItem::Text("More".into())), None);

        // Reasoning after text is thinking again; the run's end ends it.
        activity.update(&reasoning("Hmm."));
        assert_eq!(activity.label().as_deref(), Some(THINKING));
        assert_eq!(
            activity
                .update(&AgentStreamItem::Done(FinishedTurn::default()))
                .as_deref(),
            Some("Hmm.")
        );

        // A redacted thought has no text, and a stopped reply ends it.
        activity.update(&reasoning(""));
        assert_eq!(activity.end_thought().as_deref(), Some(""));
        assert_eq!(activity.end_thought(), None);
    }

    #[test]
    fn reasoning_parts_of_one_thought_are_paragraphs_of_their_own() {
        let mut activity = ReplyActivity::default();
        // The first part's start adds nothing before it.
        activity.update(&reasoning(""));
        activity.update(&reasoning("Step one."));
        activity.update(&AgentStreamItem::Other);
        // The second part starts a paragraph; a start right after a start
        // adds nothing more.
        activity.update(&reasoning(""));
        activity.update(&reasoning(""));
        activity.update(&reasoning("Next I look."));
        // A part whose text ends in a newline gets only one more.
        activity.update(&reasoning("\n"));
        activity.update(&reasoning(""));
        activity.update(&reasoning("Last."));
        assert_eq!(
            activity
                .update(&AgentStreamItem::Text("Answer".into()))
                .as_deref(),
            Some("Step one.\n\nNext I look.\n\nLast.")
        );
    }

    #[test]
    fn the_thought_tail_keeps_the_last_lines() {
        let mut activity = ReplyActivity::default();
        activity.update(&reasoning("one\ntwo\nthree\nfour\nfive\nsix\n\n"));
        assert_eq!(activity.thought_tail(), Some("three\nfour\nfive\nsix"));

        let mut long = ReplyActivity::default();
        long.update(&reasoning(&"é".repeat(2_000)));
        let tail = long.thought_tail().unwrap();
        assert_eq!(tail.chars().count(), THOUGHT_TAIL_CHARS);

        let mut blank = ReplyActivity::default();
        blank.update(&reasoning("  \n "));
        assert_eq!(blank.thought_tail(), None);
    }

    /// `secs` (tenths of seconds allowed) after `t0`.
    fn at(t0: Instant, secs: f64) -> Instant {
        t0 + std::time::Duration::from_secs_f64(secs)
    }

    #[test]
    fn a_streamed_thought_lasts_from_the_reply_start_to_its_end() {
        let t0 = Instant::now();
        let mut activity = ReplyActivity::started_at(t0);
        // Anthropic, OpenAI with a summary, Ollama: the part opens with its
        // first delta, after the model already thought a while.
        assert_eq!(activity.follow(&reasoning(""), at(t0, 2.0)), None);
        assert_eq!(activity.follow(&reasoning("Let me "), at(t0, 2.0)), None);
        assert_eq!(activity.follow(&AgentStreamItem::Other, at(t0, 5.0)), None);
        assert_eq!(activity.follow(&reasoning("think."), at(t0, 9.0)), None);
        assert_eq!(
            activity.follow(&AgentStreamItem::Text("Answer".into()), at(t0, 12.4)),
            Some(EndedThought {
                reasoning: "Let me think.".into(),
                seconds: 12,
            })
        );
        // Text, then a second thought in the same call: from the last text.
        activity.follow(&AgentStreamItem::Text(" more".into()), at(t0, 20.0));
        activity.follow(&reasoning("Hmm."), at(t0, 26.0));
        assert_eq!(
            activity
                .follow(&AgentStreamItem::ToolCallOpened, at(t0, 27.6))
                .map(|t| t.seconds),
            Some(8)
        );
        // After a tool ends the next model call starts: from its end.
        activity.follow(&started("1", "read_note", "Volvo"), at(t0, 28.0));
        activity.follow(&ended("1", "read_note"), at(t0, 40.0));
        activity.follow(&reasoning("Now."), at(t0, 41.0));
        assert_eq!(
            activity.end_thought_at(at(t0, 43.0)).map(|t| t.seconds),
            Some(3),
            "a stopped reply ends it now"
        );
        assert_eq!(activity.end_thought_at(at(t0, 50.0)), None);
    }

    #[test]
    fn a_thought_without_text_is_timed_though_it_opens_at_its_end() {
        // A redacted thought, or one whose display is omitted, opens only
        // when its part closes, right before the text that follows it.
        let t0 = Instant::now();
        let mut activity = ReplyActivity::started_at(t0);
        activity.follow(&AgentStreamItem::Other, at(t0, 3.0));
        assert_eq!(activity.follow(&reasoning(""), at(t0, 15.0)), None);
        assert_eq!(
            activity.follow(&AgentStreamItem::Text("Hi".into()), at(t0, 15.0)),
            Some(EndedThought {
                reasoning: String::new(),
                seconds: 15,
            })
        );
        // The same after a delete the user took a while to answer: the
        // tool's end is when the model went on.
        let mut activity = ReplyActivity::started_at(t0);
        activity.follow(&started("1", "delete_note", "Volvo"), at(t0, 1.0));
        activity.follow(
            &AgentStreamItem::ApprovalRequested(crate::agent::ApprovalRequest {
                id: 0,
                subject: crate::agent::DeleteSubject::Note {
                    slug: "Volvo".into(),
                },
            }),
            at(t0, 1.0),
        );
        activity.approval_answered();
        activity.follow(&ended("1", "delete_note"), at(t0, 60.0));
        activity.follow(&reasoning(""), at(t0, 64.0));
        assert_eq!(
            activity
                .follow(
                    &AgentStreamItem::Done(FinishedTurn::default()),
                    at(t0, 64.0)
                )
                .map(|t| t.seconds),
            Some(4)
        );
        // An untimed activity (no start) times from the first reasoning.
        let mut untimed = ReplyActivity::default();
        untimed.follow(&reasoning("x"), at(t0, 2.0));
        assert_eq!(
            untimed
                .follow(&AgentStreamItem::ToolCallOpened, at(t0, 5.0))
                .map(|t| t.seconds),
            Some(3)
        );
    }

    #[test]
    fn thought_labels_count_seconds_then_minutes() {
        assert_eq!(thought_label(0), "Thought for 1 s");
        assert_eq!(thought_label(12), "Thought for 12 s");
        assert_eq!(thought_label(59), "Thought for 59 s");
        assert_eq!(thought_label(60), "Thought for 1 min");
        assert_eq!(thought_label(65), "Thought for 1 min 5 s");
        assert_eq!(thought_label(600), "Thought for 10 min");
    }

    #[test]
    fn the_running_calls_are_listed_in_start_order() {
        let mut activity = ReplyActivity::default();
        activity.update(&started("1", "edit_note", "a"));
        activity.update(&started("2", "read_note", "b"));
        activity.update(&started("3", "list_tags", "x"));
        activity.update(&ended("2", "read_note"));
        let running: Vec<_> = activity.running().map(|call| call.name.as_str()).collect();
        assert_eq!(running, ["edit_note", "list_tags"]);
    }
}
