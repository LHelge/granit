//! The agent chat panel, beside the main area.
//!
//! The conversation is one Markdown document ([`transcript::Transcript`])
//! rendered by a single GPUI Kit `TextView`: replies stream into it and are
//! formatted while they arrive, the view follows the bottom, and a
//! selection can run across messages. `[[wiki-links]]` are rewritten to
//! `wiki:` links on the stream ([`wiki_links`], deciding links and code with
//! granit-core's parser) and resolved against the cave ([`links`]); clicking
//! one emits [`ChatEvent::OpenNote`], which the workspace handles. Any other
//! link goes through [`crate::external_links`], so only web and mail links
//! the model writes are opened. Broken
//! links are drawn as plain text, task-list checkboxes are not clickable,
//! and raw HTML shows as text.
//!
//! A message goes to the core's agent (`Agent::stream_with_history`) on the
//! tokio runtime; every stream item is brought to the panel with an entity
//! update. A tool call's line is appended when the call ends (" — failed"
//! after a failed one, " — denied" after a delete the user declined; a call
//! still running when the reply is stopped or fails gets " — stopped"); a
//! delete first waits for the user's answer on a card above the composer
//! ([`delete_card`]), and every end announces `CaveEvent::NotesChanged`,
//! so the explorer and the open note follow what agent tools change. While
//! the reply runs and none of its text streams, a status row right below
//! the transcript's last entry ([`after_last`]) says what it is doing (the
//! core's `ReplyActivity`: "Thinking…", or a running tool's phrase); while
//! the model reasons, the last lines of its thought show under it. When
//! anything else follows, the thought goes into the transcript as one
//! "Thought for N s" line (timed by the core's `ReplyActivity` on the
//! executor's clock, from when the model began on it) that a click folds open
//! to the full reasoning ([`thought`]); reasoning is never part of the
//! reply text the agent records for a stopped reply. A cave switch stops the
//! reply before the core swaps caves ([`ChatPanel::stop_reply`]), so no tool
//! call of it reaches the new cave. Changing the provider,
//! model or mode saves the cave's config, resets the agent and cancels a
//! running reply, as the Tauri app does; "New conversation" clears the
//! agent's history. History lives in the agent: a finished reply is
//! recorded as the messages of its run (`FinishedTurn`, tool calls and
//! results included), a stopped one as the prompt and the text that
//! arrived. After every turn the conversation (transcript, history, meter)
//! is saved in the cave ([`crate::chat_ops`]) and restored when the cave
//! opens again.

mod after_last;
mod delete_card;
mod links;
mod model_picker;
mod review_card;
mod tasks;
mod thought;
pub mod transcript;
pub mod wiki_links;

use std::future::Future;

use gpui::{
    div, prelude::FluentBuilder as _, px, AppContext as _, Context, Entity, EventEmitter,
    FollowMode, InteractiveElement as _, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Task, Window,
};
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    h_flex,
    input::{InputEvent, MoveDown, MoveUp, Textarea, TextareaState},
    list::ListEvent,
    menu::{DropdownMenu, PopupMenuItem},
    resizable::HandleEdge,
    text::{MarkdownExtensions, TextView, TextViewState},
    tooltip::Tooltip,
    v_flex, ActiveTheme, Disableable, Icon, IconName, Sizable,
};
use gpui_kit::component::{shimmer::ShimmerText, spinner::Spinner};
use granit_core::agent::reasoning::ModelReasoning;
use granit_core::agent::{
    build_agent_prompt, partial_turn, AgentError, AgentStream, AgentStreamItem, Approver,
    ConversationUsage, Message, ReplyActivity, TurnUsage, THOUGHT_TAIL_LINES,
};
use granit_core::cave::ResolvedLink;
use granit_types::{AgentDocInfo, AgentMode, AttachedNote, ProviderConfig, ReasoningEffort};
use log::warn;

use crate::agent_ops::{self, AgentOpsError};
use crate::assets::{note_icon_path, AppIcon};
use crate::cave_ops::{self, LeaveError};
use crate::chat_ops;
use crate::config_ops::{self, ConfigEvent, ConfigEvents};
use crate::events::{CaveEvent, CaveEvents};
use crate::external_links;
use crate::host::Host;
use crate::resize::PanelResize;
use crate::review_ops;
use crate::runtime;
use crate::ui;
use links::{LinkTarget, LinkTargets};
use tasks::{parse_command, parse_task_invocation, suggestions, Command, Suggestion};
use transcript::{ToolOutcome, Transcript, ERROR_SURFACE, TOOL_SURFACE, USER_SURFACE};

/// What the chat asks of the workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatEvent {
    /// A wiki-link was clicked: open the note `slug`, at the heading
    /// `anchor` when there is one.
    OpenNote {
        slug: String,
        anchor: Option<String>,
    },
    /// The user asked to attach the open note, with the editor's selected
    /// text: the workspace answers with [`ChatPanel::attach`].
    AttachActiveNote,
    /// A delete waits for the user's answer on the panel's card: the
    /// workspace shows the panel if it is hidden (the focus stays).
    ShowPanel,
}

/// The narrowest and widest the panel gets, whatever the config says.
const MIN_WIDTH: f32 = 240.;
const MAX_WIDTH: f32 = 640.;
/// The height of the panel's header, as the sidebar's and the note's.
const HEADER_HEIGHT: gpui::Pixels = px(44.);
/// The size of the context meter's bar in the composer's footer.
const METER_WIDTH: f32 = 36.;
const METER_HEIGHT: gpui::Pixels = px(4.);
/// What the empty chat shows, and a few things to ask.
const EMPTY_HINT: &str = "Ask about your notes";
const EXAMPLE_PROMPTS: [&str; 3] = [
    "What did I write about last week?",
    "Summarize the open note",
    "Which todos are still open?",
];

/// The note open in the main area, offered as an attachment.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ActiveNote {
    slug: String,
    /// Its frontmatter icon id.
    icon: Option<String>,
}

/// A message sent to the agent and the reply text that has arrived so far.
struct Exchange {
    /// The prompt as sent (attachments included).
    message: String,
    reply: String,
    /// The agent generation the message was sent to.
    generation: u64,
    /// What the reply is doing, for the status row, and how long each of
    /// its thoughts took (timed by the core on the executor's clock, from
    /// the instant the message was sent: `ReplyActivity::started_at`).
    activity: ReplyActivity,
}

/// What runs before a message is sent, and may refuse it.
type BeforeSend = Box<dyn Fn(&mut gpui::App) -> Result<(), LeaveError>>;

pub struct ChatPanel {
    /// The rendered conversation.
    view: Entity<TextViewState>,
    transcript: Transcript,
    links: LinkTargets,
    input: Entity<TextareaState>,
    /// The cave's `/task` prompts.
    tasks: Vec<AgentDocInfo>,
    /// The highlighted entry of the task list shown while typing `/`.
    task_highlight: usize,
    /// Escape hid the task list until the input changes.
    tasks_dismissed: bool,
    /// The model picker, which holds the selected provider's models.
    model_picker: model_picker::ModelPicker,
    models_loading: bool,
    models_error: Option<SharedString>,
    models_task: Option<Task<()>>,
    /// The provider `models` are (being) listed for.
    models_for: Option<ProviderConfig>,
    /// What is known of the reasoning of the model in use: the efforts
    /// the reasoning picker offers (see [`Self::refresh_reasoning`]).
    reasoning: ModelReasoning,
    /// Asks the Ollama daemon about the model in use, when needed.
    reasoning_task: Option<Task<()>>,
    /// The running reply; dropping it cancels the stream (see
    /// [`Self::drop_stream`]).
    stream: Option<Task<()>>,
    /// How the running reply's deletes are answered.
    approver: Option<Approver>,
    /// The delete that waits for the user, above the composer.
    delete_card: delete_card::DeleteCard,
    /// The exchange of the running reply, so a reply the user stops can
    /// still be recorded with what arrived of it.
    running: Option<Exchange>,
    /// The turn last recorded in the agent's history, for tests.
    #[cfg(test)]
    recorded: Option<Vec<Message>>,
    /// The note open in the main area.
    active_note: Option<ActiveNote>,
    /// Notes attached to every message sent, as they were when attached.
    attached: Vec<AttachedNote>,
    /// The panel's width follows a drag of its left edge.
    resize: PanelResize,
    /// Run before a message goes to the agent; an error keeps it from
    /// being sent (see [`Self::set_before_send`]).
    before_send: Option<BeforeSend>,
    /// The notes whose agent edits wait for review, above the composer.
    review_card: review_card::ReviewCard,
    /// The revision of the core's staged edits last announced (see
    /// [`Self::announce_staged`]).
    staged_revision: u64,
    /// The tokens the conversation used and how full the model's context
    /// is, for the meter in the composer's footer; reset with the chat.
    usage: ConversationUsage,
    /// The agent generation whose history the conversation was last saved
    /// (or restored) with; `None` while nothing is saved.
    saved_generation: Option<u64>,
    /// The cave the conversation belongs to (the one open at the last
    /// `CaveEvent::Opened`): it is saved for that cave only, never for one
    /// installed since.
    cave: Option<std::path::PathBuf>,
    /// The prompt last handed to the agent, for tests.
    #[cfg(test)]
    last_prompt: Option<String>,
    /// The font the panel was last drawn with, for tests.
    #[cfg(test)]
    drawn_font: Option<(SharedString, gpui::Pixels)>,
    /// Records every link URL the view parses, for tests.
    #[cfg(test)]
    link_probe: std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
    /// The cave installed in the core when [`Self::stop_reply`] last
    /// stopped a reply, for tests.
    #[cfg(test)]
    stopped_in: Option<Option<std::path::PathBuf>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ChatEvent> for ChatPanel {}

impl ChatPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let view = cx.new(|cx| TextViewState::markdown("", cx));
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 10)
                .submit_on_enter(true)
                .placeholder("Ask about your notes, or / for a task or command")
        });
        let model_picker = model_picker::ModelPicker::new(window, cx);
        let subscriptions =
            vec![
                cx.subscribe_in(
                    model_picker.list(),
                    window,
                    |this, _, event: &ListEvent, window, cx| {
                        this.on_model_list_event(event, window, cx)
                    },
                ),
                cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::PressEnter { shift: false, .. } => this.on_enter(window, cx),
                        InputEvent::Change => {
                            this.tasks_dismissed = false;
                            this.task_highlight = 0;
                            cx.notify();
                        }
                        _ => {}
                    }
                }),
                cx.subscribe(&CaveEvents::entity(cx), |this, _, event, cx| {
                    this.on_cave_event(event, cx)
                }),
                cx.subscribe(&ConfigEvents::entity(cx), |this, _, event, cx| {
                    this.on_config_event(*event, cx)
                }),
                // Quitting mid-reply keeps what arrived, and nothing saved
                // waits for a background write that may not run.
                cx.on_app_quit(|this, cx| {
                    this.leave(cx);
                    async {}
                }),
            ];
        let mut this = Self {
            view,
            transcript: Transcript::default(),
            links: LinkTargets::default(),
            input,
            tasks: Vec::new(),
            task_highlight: 0,
            tasks_dismissed: false,
            model_picker,
            models_loading: false,
            models_error: None,
            models_task: None,
            models_for: None,
            reasoning: ModelReasoning::Unknown,
            reasoning_task: None,
            stream: None,
            approver: None,
            delete_card: delete_card::DeleteCard::new(cx),
            active_note: None,
            attached: Vec::new(),
            resize: PanelResize::new("chat-panel-edge", HandleEdge::Leading, MIN_WIDTH, MAX_WIDTH),
            before_send: None,
            review_card: Default::default(),
            staged_revision: Host::core(cx).pending_edits().revision(),
            usage: ConversationUsage::default(),
            saved_generation: None,
            cave: Host::cave_path(cx),
            #[cfg(test)]
            last_prompt: None,
            running: None,
            #[cfg(test)]
            recorded: None,
            #[cfg(test)]
            drawn_font: None,
            #[cfg(test)]
            link_probe: Default::default(),
            #[cfg(test)]
            stopped_in: None,
            _subscriptions: subscriptions,
        };
        this.follow_tail(cx);
        this.tasks = agent_ops::list_tasks(cx);
        this
    }

    /// Announce [`CaveEvent::PendingEditsChanged`] if the agent's tools
    /// staged an edit for review since this last looked. Called after every
    /// tool result and when a reply ends, since the tools stage on the
    /// tokio runtime and cannot announce it themselves.
    fn announce_staged(&mut self, cx: &mut Context<Self>) {
        let revision = Host::core(cx).pending_edits().revision();
        if std::mem::replace(&mut self.staged_revision, revision) != revision {
            review_ops::announce(cx);
        }
    }

    /// Run `hook` before every message goes to the agent. The workspace
    /// writes the open note's unsaved edits in it, so the agent reads (and
    /// stages its edits against) the note as the editor shows it; if they
    /// cannot be written, the message is not sent and the error is shown.
    pub fn set_before_send(
        &mut self,
        hook: impl Fn(&mut gpui::App) -> Result<(), LeaveError> + 'static,
    ) {
        self.before_send = Some(Box::new(hook));
    }

    /// Run the before-send hook; `false`, with the error shown, when it
    /// refuses the message.
    fn ready_to_send(&mut self, cx: &mut Context<Self>) -> bool {
        let result = match &self.before_send {
            Some(hook) => hook(cx),
            None => Ok(()),
        };
        match result {
            Ok(()) => true,
            Err(err) => {
                self.show_error(&format!("The message was not sent: {err}"), cx);
                false
            }
        }
    }

    /// Whether a reply is streaming.
    pub fn is_streaming(&self) -> bool {
        self.stream.is_some()
    }

    /// The conversation's Markdown source, for tests.
    #[cfg(test)]
    pub fn transcript(&self) -> &str {
        self.transcript.source()
    }

    /// The source offset of every thought in the conversation, for tests.
    #[cfg(test)]
    pub fn thoughts(&self) -> Vec<usize> {
        self.transcript.thoughts().to_vec()
    }

    /// Whether the thought at the source offset `at` is open, for tests.
    #[cfg(test)]
    pub fn is_thought_open(&self, at: usize) -> bool {
        self.transcript.is_thought_open(at)
    }

    /// The rendered text of the conversation, for tests.
    #[cfg(test)]
    pub fn rendered_text(&self, cx: &gpui::App) -> String {
        self.view.read(cx).rendered_text().as_str().to_string()
    }

    /// Hand the running reply to a test to await.
    #[cfg(test)]
    pub fn take_stream(&mut self) -> Option<Task<()>> {
        self.stream.take()
    }

    /// The cave the core had installed when a reply was last stopped by
    /// [`Self::stop_reply`] (`None`: none was), for tests.
    #[cfg(test)]
    pub fn stopped_in(&self) -> Option<Option<std::path::PathBuf>> {
        self.stopped_in.clone()
    }

    /// Stop the running reply, keeping what arrived of it. The workspace
    /// calls it right before the core swaps caves: the agent's tools act on
    /// whichever cave is installed, so a reply must not outlive its cave.
    ///
    /// What arrived is recorded like a reply the user stopped, and the
    /// conversation is saved for the cave it belongs to and written at
    /// once ([`chat_ops::flush`]): an in-place restore swaps the cave's
    /// folder next.
    pub fn stop_reply(&mut self, cx: &mut Context<Self>) {
        if let Some(exchange) = self.end_reply(cx) {
            let turn = partial_turn(&exchange.message, &exchange.reply);
            self.record(turn, None, exchange.generation, cx);
            self.save(cx);
            chat_ops::flush(cx);
        }
    }

    /// The app quits or its window closes: stop a running reply (saved with
    /// what arrived, [`Self::stop_reply`]) and write the saved conversation
    /// now.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.stop_reply(cx);
        chat_ops::flush(cx);
    }

    /// Save the conversation as it is now for the cave it belongs to: the
    /// transcript, the meter's totals and the history the agent holds.
    /// Nothing is written once another cave is installed.
    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(cave) = self.cave.clone() else {
            return;
        };
        self.saved_generation = Some(Host::core(cx).agent_generation());
        chat_ops::save(&cave, self.transcript.source().to_string(), self.usage, cx);
    }

    /// Show the open cave's saved conversation, if it fits the selected
    /// provider, model and mode ([`chat_ops::restore`]): the transcript as
    /// it was, its thoughts closed, its links resolved against the cave as
    /// it is now, scrolled to the bottom; the meter's totals, tied to this
    /// agent generation so the next reply adds to them. The history waits
    /// in the core for the agent to be built.
    fn restore(&mut self, cx: &mut Context<Self>) {
        let Some(saved) = chat_ops::restore(cx) else {
            return;
        };
        let generation = Host::core(cx).agent_generation();
        self.transcript = Transcript::restored(saved.transcript);
        self.usage = ConversationUsage {
            generation: Some(generation),
            ..saved.usage
        };
        self.saved_generation = Some(generation);
        let source = self.transcript.source().to_string();
        self.view.update(cx, |view, cx| view.set_text(&source, cx));
        self.follow_tail(cx);
        self.push_view(String::new(), cx);
    }

    /// Stop the running reply (if one streams) and hand back its exchange.
    /// The tool calls still running get their lines, marked stopped.
    fn end_reply(&mut self, cx: &mut Context<Self>) -> Option<Exchange> {
        // Dropping the task cancels the stream.
        drop(self.drop_stream()?);
        // A tool that staged an edit before the stop delivered no result.
        self.announce_staged(cx);
        let mut running = self.running.take();
        #[cfg(test)]
        {
            self.stopped_in = Some(Host::cave_path(cx));
        }
        let mut pushed = self.transcript.finish_reply();
        pushed.push_str(&self.push_open_thought(running.as_mut(), cx));
        pushed.push_str(&self.push_stopped_calls(running.as_ref()));
        self.push_view(pushed, cx);
        running
    }

    /// Take the running reply's task (dropping it cancels the stream), and
    /// deny the delete that waits and every one the reply would still ask
    /// about, so nothing is deleted once the reply is stopped, replaced or
    /// done. Every way a reply ends goes through here.
    fn drop_stream(&mut self) -> Option<Task<()>> {
        if let Some(approver) = self.approver.take() {
            approver.deny_all();
        }
        self.delete_card.clear();
        self.stream.take()
    }

    /// Append the thought `running` is in, if any, as the reply ends: a
    /// stopped or failed reply keeps the thoughts that arrived.
    fn push_open_thought(&mut self, running: Option<&mut Exchange>, cx: &gpui::App) -> String {
        let now = cx.background_executor().now();
        match running.and_then(|exchange| exchange.activity.end_thought_at(now)) {
            Some(thought) => self
                .transcript
                .push_thought(thought.seconds, &thought.reasoning),
            None => String::new(),
        }
    }

    /// Open the thought at the source offset `at`, or close it. Only what
    /// the view draws for it changes: the view measures its rows again
    /// without parsing the document, and stops following the bottom for
    /// it, so the line clicked stays where it is and the reasoning opens
    /// below it (following resumes once the view is at the bottom again).
    pub(crate) fn toggle_thought(&mut self, at: usize, cx: &mut Context<Self>) {
        self.transcript.toggle_thought(at);
        self.view.update(cx, |view, cx| {
            view.list_state().pause_following_tail();
            view.invalidate_inline_layout(cx);
        });
        cx.notify();
    }

    /// Append a line, marked stopped, for every tool call of `running` that
    /// started and did not end, in start order: a tool that writes may
    /// already have acted, so the call must show.
    fn push_stopped_calls(&mut self, running: Option<&Exchange>) -> String {
        let mut pushed = String::new();
        for call in running
            .into_iter()
            .flat_map(|exchange| exchange.activity.running())
        {
            pushed.push_str(&self.transcript.push_tool_call(call, ToolOutcome::Stopped));
        }
        pushed
    }

    /// The stop button: end the running reply and keep what arrived of it,
    /// in the chat and in the agent's history, so the conversation can go
    /// on from there.
    pub fn stop_by_user(&mut self, cx: &mut Context<Self>) {
        let running = self.end_reply(cx).or_else(|| self.running.take());
        if let Some(exchange) = running {
            // rig hands out no message list for a run that did not finish:
            // the prompt and the text that arrived stand for it.
            let turn = partial_turn(&exchange.message, &exchange.reply);
            self.record(turn, None, exchange.generation, cx);
            self.save(cx);
        }
        // Whatever the tools did before the stop, the views catch up.
        CaveEvents::emit(CaveEvent::NotesChanged, cx);
        cx.notify();
    }

    /// Record a turn's messages in the agent's history, unless the agent
    /// was reset since the message was sent or the turn is empty, and its
    /// `usage` (a finished run's) in the meter's totals, which follow that
    /// history: they start over when the turn is the first of another
    /// agent generation (a skill change resets the agent without clearing
    /// the chat).
    fn record(
        &mut self,
        messages: Vec<Message>,
        usage: Option<TurnUsage>,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let core = Host::core(cx);
        if core.agent_generation() != generation || messages.is_empty() {
            return;
        }
        self.usage.record_for(generation, usage.as_ref());
        #[cfg(test)]
        {
            self.recorded = Some(messages.clone());
        }
        // Into the agent, or the history waiting for it when the agent was
        // refreshed (the vector index arrived) while the reply streamed.
        core.record_turn(messages);
    }

    /// The turn last recorded in the agent's history, for tests.
    #[cfg(test)]
    pub fn recorded(&self) -> Option<&[Message]> {
        self.recorded.as_deref()
    }

    /// The conversation's usage, which the meter draws, for tests.
    #[cfg(test)]
    pub fn usage(&self) -> &ConversationUsage {
        &self.usage
    }

    /// The font family and size the panel was last drawn with.
    #[cfg(test)]
    pub fn drawn_font(&self) -> Option<(SharedString, gpui::Pixels)> {
        self.drawn_font.clone()
    }

    /// Every link URL the view has parsed, for tests.
    #[cfg(test)]
    pub fn parsed_links(&self) -> Vec<String> {
        self.link_probe.lock().unwrap().iter().cloned().collect()
    }

    /// The links' targets, for tests.
    #[cfg(test)]
    pub fn link_targets(&self) -> &LinkTargets {
        &self.links
    }

    /// The prompt last handed to the agent, for tests.
    #[cfg(test)]
    pub fn last_prompt(&self) -> Option<&str> {
        self.last_prompt.as_deref()
    }

    /// The width the panel is drawn at: the saved one, or where its edge
    /// is being dragged.
    pub fn width(&self, cx: &gpui::App) -> f32 {
        self.resize
            .width(f32::from(Host::core(cx).lock_config().agent_panel.width))
    }

    /// Whether its edge is being dragged.
    pub fn is_resizing(&self) -> bool {
        self.resize.is_dragging()
    }

    /// The panel's resizing, for tests.
    #[cfg(test)]
    pub fn resize(&self) -> &PanelResize {
        &self.resize
    }

    /// The names of the `/task` prompts the input offers.
    #[cfg(test)]
    pub fn task_names(&self) -> Vec<String> {
        self.tasks.iter().map(|task| task.name.clone()).collect()
    }

    /// What the input holds, for tests.
    #[cfg(test)]
    pub fn input_text(&self, cx: &gpui::App) -> String {
        self.input.read(cx).value().to_string()
    }

    /// Put `text` in the input as if typed, for tests.
    #[cfg(test)]
    pub fn set_input(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_string();
        self.input
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }

    // ── Attached notes ───────────────────────────────────────────────

    /// The notes attached to the messages sent.
    #[cfg(test)]
    pub fn attached(&self) -> &[AttachedNote] {
        &self.attached
    }

    /// The note `slug` is open in the main area (`None`: no note): it is
    /// offered for attaching.
    pub fn set_active_note(&mut self, slug: Option<String>, cx: &mut Context<Self>) {
        self.active_note = slug.map(|slug| {
            let icon = cave_ops::read_note(&slug, cx)
                .ok()
                .and_then(|note| note.meta.icon);
            ActiveNote { slug, icon }
        });
        cx.notify();
    }

    /// Attach `note` to the messages sent from now on, as it is now. A note
    /// attached already stays as it was attached.
    pub fn attach(&mut self, note: AttachedNote, cx: &mut Context<Self>) {
        if !self.is_attached(&note.slug) {
            self.attached.push(note);
            cx.notify();
        }
    }

    /// Stop attaching the note `slug`.
    pub fn detach(&mut self, slug: &str, cx: &mut Context<Self>) {
        self.attached.retain(|note| note.slug != slug);
        cx.notify();
    }

    fn is_attached(&self, slug: &str) -> bool {
        self.attached.iter().any(|note| note.slug == slug)
    }

    /// Save the width the panel's edge was dragged to.
    fn resized(&mut self, width: f32, cx: &mut Context<Self>) {
        let width = width.round() as u16;
        if let Err(err) = config_ops::update_config(cx, |config| config.agent_panel.width = width) {
            warn!("Could not save the chat panel's width: {err}");
        }
    }

    /// The panel was shown (or a cave opened while it is): list the models
    /// if they are not listed for the selected provider yet. Listing asks
    /// the provider, so it waits until the panel is shown.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        let provider = agent_ops::selected_provider(cx);
        if provider.is_none() || provider != self.models_for || self.models_error.is_some() {
            self.load_models(cx);
        } else {
            self.refresh_reasoning(cx);
        }
    }

    /// Read again what is known of the model in use's reasoning (the
    /// reasoning picker's choices). An Ollama model rig's catalog does not
    /// describe is asked about at its daemon, once per model, in the
    /// background and only where models are listed (never in tests); the
    /// picker follows the answer. A daemon that gives no answer is asked
    /// again on the next refresh.
    pub fn refresh_reasoning(&mut self, cx: &mut Context<Self>) {
        let core = Host::core(cx);
        // Reading the catalog builds the provider's client, which may
        // expect to be built inside the runtime.
        let _runtime = runtime::handle().enter();
        self.reasoning = core.model_reasoning();
        cx.notify();
        if !Host::lists_models(cx) {
            return;
        }
        let Some((provider, model)) = core.needs_reasoning_probe() else {
            return;
        };
        self.reasoning_task = Some(cx.spawn(async move |this, cx| {
            let asked = (provider.clone(), model.clone());
            let facts = runtime::spawn_abortable(async move {
                granit_core::agent::reasoning::ModelReasoning::probe(&asked.0, &asked.1).await
            })
            .await;
            // No answer (no daemon yet, a model not pulled): nothing is
            // recorded, so the next refresh asks again.
            let Ok(Some(facts)) = facts else {
                return;
            };
            this.update(cx, |this, cx| {
                let core = Host::core(cx);
                let _runtime = runtime::handle().enter();
                core.record_reasoning_probe(&provider, &model, facts);
                this.reasoning = core.model_reasoning();
                cx.notify();
            })
            .ok();
        }));
    }

    fn follow_tail(&self, cx: &mut Context<Self>) {
        self.view
            .read(cx)
            .list_state()
            .set_follow_mode(FollowMode::Tail);
    }

    fn on_cave_event(&mut self, event: &CaveEvent, cx: &mut Context<Self>) {
        self.tasks = agent_ops::list_tasks(cx);
        // Whatever was staged, kept or rejected until now has been (or is
        // being) announced.
        self.staged_revision = Host::core(cx).pending_edits().revision();
        self.review_card.refresh(cx);
        if *event == CaveEvent::Opened {
            self.review_card.clear();
            // A new cave brings its own config; its agent starts empty.
            // The workspace calls `shown` next when the panel is shown.
            self.drop_stream();
            self.attached.clear();
            self.clear(cx);
            // From here on the chat is this cave's: its conversation of
            // last time, when there is one that fits.
            self.cave = Host::cave_path(cx);
            self.restore(cx);
        } else {
            // A skill change resets the agent (its history goes) without
            // clearing the chat: the saved history follows the agent's.
            let generation = Host::core(cx).agent_generation();
            if !self.is_streaming()
                && !self.transcript.is_empty()
                && self
                    .saved_generation
                    .is_some_and(|saved| saved != generation)
            {
                self.save(cx);
            }
            // The open note's icon may have changed.
            if let Some(active) = self.active_note.take() {
                self.set_active_note(Some(active.slug), cx);
            }
            // A note may have appeared or gone: links follow.
            let core = Host::core(cx);
            let _ = core.with_cave(|cave| {
                self.links.resolve_in(Vec::new(), true, cave);
                Ok(())
            });
        }
        cx.notify();
    }

    /// A settings change: the chat font redraws; a reset agent (its config
    /// or system prompt changed) stops the reply and starts over, and the
    /// models are listed again if the selected provider changed.
    fn on_config_event(&mut self, event: ConfigEvent, cx: &mut Context<Self>) {
        if event.agent {
            self.drop_stream();
            self.forget(cx);
            if self.models_for.is_some() && agent_ops::selected_provider(cx) != self.models_for {
                self.load_models(cx);
            }
            self.refresh_reasoning(cx);
        }
        cx.notify();
    }

    // ── Sending ──────────────────────────────────────────────────────

    /// Whether the selected model is one the provider lists, which sending
    /// requires (as in the Tauri app).
    fn has_model(&self, cx: &gpui::App) -> bool {
        let core = Host::core(cx);
        let config = core.lock_config();
        let Some(selected) = config.agent.selected_model.as_deref() else {
            return false;
        };
        !self.models_loading
            && self
                .model_picker
                .models(cx)
                .iter()
                .any(|model| model.id == selected)
    }

    fn can_send(&self, cx: &gpui::App) -> bool {
        !self.is_streaming() && self.has_model(cx)
    }

    fn on_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A built-in typed in full runs at once, though the list still
        // offers it.
        if parse_command(&self.input.read(cx).value()).is_some() {
            return self.send(window, cx);
        }
        let pick = self
            .visible_tasks(cx)
            .get(self.task_highlight)
            .map(|task| task.name.clone());
        match pick {
            Some(name) => self.complete_task(&name, window, cx),
            None => self.send(window, cx),
        }
    }

    /// Send what the input holds, or run the built-in command it is (which
    /// works while a reply streams and without a model).
    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.input.read(cx).value().to_string();
        if let Some(command) = parse_command(&raw) {
            self.input
                .update(cx, |input, cx| input.set_value("", window, cx));
            return self.run_command(command, cx);
        }
        if raw.trim().is_empty() || !self.can_send(cx) {
            return;
        }
        // Checked before the input is cleared, so a refused message stays
        // typed.
        if !self.ready_to_send(cx) {
            return;
        }
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.submit(raw, cx);
    }

    /// Send `raw` as typed: a `/task` invocation renders the task's prompt
    /// with the rest as its input, anything else is sent as it is.
    pub fn submit(&mut self, raw: String, cx: &mut Context<Self>) {
        let invocation = parse_task_invocation(&raw, &self.tasks);
        self.send_message(raw, invocation, cx);
    }

    /// Run the built-in `command`: nothing goes to the model and nothing is
    /// added to the transcript.
    fn run_command(&mut self, command: Command, cx: &mut Context<Self>) {
        match command {
            Command::Clear => self.new_conversation(cx),
        }
    }

    /// Run the task `name` with no input, as if `/name` had been typed and
    /// sent (the agent files panel's run button), without touching what
    /// the input holds. While a reply runs (or a delete waits for its
    /// answer) nothing is sent and the reply goes on. A task that no longer
    /// exists fails to render and shows the usual task error.
    pub fn run_task(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.is_streaming() {
            return;
        }
        let invocation = Some((name.to_string(), String::new()));
        self.send_message(format!("/{name}"), invocation, cx);
    }

    /// Send `raw` (shown in the transcript as typed): the prompt of the
    /// task `invocation` names, rendered with its input, or else `raw`.
    fn send_message(
        &mut self,
        raw: String,
        invocation: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        if !self.ready_to_send(cx) {
            return;
        }
        // A new message brings the view back to the bottom.
        self.follow_tail(cx);
        let shown = self.transcript.push_user(&raw);
        self.push_view(shown, cx);
        let message = match invocation {
            Some((name, input)) => match agent_ops::render_task(&name, &input, cx) {
                Ok(prompt) => prompt,
                Err(err) => return self.show_error(&format!("Task error: {err}"), cx),
            },
            None => raw,
        };
        // The attached notes go with every message, as in the Tauri app.
        let prompt = build_agent_prompt(&message, &self.attached);
        #[cfg(test)]
        {
            self.last_prompt = Some(prompt.clone());
        }
        let core = Host::core(cx);
        let built = {
            // Provider clients may expect to be built inside the runtime.
            let _runtime = runtime::handle().enter();
            core.ensure_agent()
        };
        if let Err(err) = built {
            return self.show_error(&err.to_string(), cx);
        }
        let generation = core.agent_generation();
        let Some((agent, history)) = core.lock_agent().as_ref().map(|agent| agent.snapshot())
        else {
            return self.show_error(&AgentError::NotInitialized.to_string(), cx);
        };
        let sent = prompt.clone();
        let open = async move { agent.stream_with_history(&prompt, history).await };
        self.run_stream(open, sent, generation, cx);
    }

    /// Stream the reply that `open` starts, recording its turn in the
    /// agent's history when it ends and the agent is still of `generation`:
    /// the messages of the finished run, or `message` (the prompt as sent)
    /// and the reply text when the stream ended without finishing or the
    /// user stopped it.
    pub(crate) fn run_stream(
        &mut self,
        open: impl Future<Output = Result<AgentStream, AgentError>> + Send + 'static,
        message: String,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        // A reply still running is replaced, and its deletes denied.
        self.drop_stream();
        self.running = Some(Exchange {
            message: message.clone(),
            reply: String::new(),
            generation,
            // The first thought is timed from now: see `ReplyActivity`.
            activity: ReplyActivity::started_at(cx.background_executor().now()),
        });
        let task = cx.spawn(async move |this, cx| {
            let mut stream = match runtime::spawn_abortable(open).await {
                Ok(Ok(stream)) => stream,
                Ok(Err(err)) => {
                    this.update(cx, |this, cx| this.fail(&err.to_string(), cx))
                        .ok();
                    return;
                }
                Err(err) => {
                    this.update(cx, |this, cx| this.fail(&err.to_string(), cx))
                        .ok();
                    return;
                }
            };
            // Taken before the stream is polled, so its deletes ask (see
            // `delete_card`); if the panel is gone, it drops and they are
            // denied.
            let approver = stream.approver();
            if this
                .update(cx, |this, _| this.approver = Some(approver))
                .is_err()
            {
                return;
            }
            let mut reply = String::new();
            let mut finished = None;
            loop {
                let next = runtime::spawn_abortable(async move {
                    let item = stream.next_item().await;
                    (stream, item)
                })
                .await;
                let item = match next {
                    Ok((returned, item)) => {
                        stream = returned;
                        item
                    }
                    Err(err) => {
                        this.update(cx, |this, cx| this.fail(&err.to_string(), cx))
                            .ok();
                        return;
                    }
                };
                let alive = match item {
                    Some(Ok(AgentStreamItem::Other)) => Ok(()),
                    Some(Ok(AgentStreamItem::Done(turn))) => {
                        finished = Some(turn);
                        break;
                    }
                    Some(Ok(item)) => {
                        if let AgentStreamItem::Text(text) = &item {
                            reply.push_str(text);
                        }
                        this.update(cx, |this, cx| this.on_item(item, cx))
                    }
                    None => break,
                    Some(Err(err)) => {
                        this.update(cx, |this, cx| this.fail(&err.to_string(), cx))
                            .ok();
                        return;
                    }
                };
                if alive.is_err() {
                    return;
                }
            }
            // A stream that ended without finishing has no usage: the
            // meter keeps what it showed.
            let (turn, usage) = match finished {
                Some(turn) => (turn.messages, Some(turn.usage)),
                None => (partial_turn(&message, &reply), None),
            };
            this.update(cx, |this, cx| this.finish(turn, usage, generation, cx))
                .ok();
        });
        self.stream = Some(task);
        cx.notify();
    }

    /// One item of the running reply: text streams into the transcript, a
    /// tool call's line is appended when it ends (and the views refresh,
    /// since the tool may have changed the cave), reasoning shows in the
    /// status row until something else follows, which appends the thought's
    /// line, and the status row follows what the reply is doing.
    pub(crate) fn on_item(&mut self, item: AgentStreamItem, cx: &mut Context<Self>) {
        match item {
            AgentStreamItem::Text(text) => self.on_reply_text(&text, cx),
            item => {
                self.follow(&item, cx);
                match item {
                    AgentStreamItem::ToolEnded {
                        call,
                        failed,
                        denied,
                        ..
                    } => {
                        let pushed = self
                            .transcript
                            .push_tool_call(&call, ToolOutcome::ended(failed, denied));
                        self.push_view(pushed, cx);
                        CaveEvents::emit(CaveEvent::NotesChanged, cx);
                        self.announce_staged(cx);
                    }
                    // A delete waits for the user: the card asks.
                    AgentStreamItem::ApprovalRequested(request) => {
                        self.delete_card.ask(request);
                        cx.emit(ChatEvent::ShowPanel);
                    }
                    _ => {}
                }
                cx.notify();
            }
        }
    }

    fn on_reply_text(&mut self, text: &str, cx: &mut Context<Self>) {
        // A thought the text ends goes above it. Reasoning never goes into
        // the reply, which is what a stopped reply records.
        self.follow(&AgentStreamItem::Text(String::new()), cx);
        if let Some(running) = &mut self.running {
            running.reply.push_str(text);
        }
        let pushed = self.transcript.push_reply(text);
        self.push_view(pushed, cx);
    }

    /// Follow `item` in the running reply's activity, appending the
    /// thought it ended.
    fn follow(&mut self, item: &AgentStreamItem, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let ended = self
            .running
            .as_mut()
            .and_then(|running| running.activity.follow(item, now));
        if let Some(thought) = ended {
            let pushed = self
                .transcript
                .push_thought(thought.seconds, &thought.reasoning);
            self.push_view(pushed, cx);
        }
    }

    /// What the status row says: what the running reply is doing, `None`
    /// while no reply runs or its text streams.
    pub(crate) fn status(&self) -> Option<String> {
        if !self.is_streaming() {
            return None;
        }
        self.running.as_ref()?.activity.label()
    }

    /// The last lines of the thought in progress, which the status row
    /// shows under its label; `None` while the model is not thinking or
    /// its thought has no text.
    pub(crate) fn thought_tail(&self) -> Option<String> {
        if !self.is_streaming() {
            return None;
        }
        Some(self.running.as_ref()?.activity.thought_tail()?.to_string())
    }

    /// The reply is complete; `turn` is what the agent remembers of it,
    /// `usage` what the finished run used (`None` when it did not finish).
    fn finish(
        &mut self,
        turn: Vec<Message>,
        usage: Option<TurnUsage>,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        self.drop_stream();
        let mut running = self.running.take();
        self.announce_staged(cx);
        let mut pushed = self.transcript.finish_reply();
        pushed.push_str(&self.push_open_thought(running.as_mut(), cx));
        self.push_view(pushed, cx);
        self.record(turn, usage, generation, cx);
        self.save(cx);
        // Whatever the tools did, the views catch up once more at the end.
        CaveEvents::emit(CaveEvent::NotesChanged, cx);
        cx.notify();
    }

    /// The reply failed.
    fn fail(&mut self, message: &str, cx: &mut Context<Self>) {
        warn!("The agent reply failed: {message}");
        self.drop_stream();
        let mut running = self.running.take();
        self.announce_staged(cx);
        let mut pushed = self.push_open_thought(running.as_mut(), cx);
        pushed.push_str(&self.push_stopped_calls(running.as_ref()));
        self.push_view(pushed, cx);
        self.show_error(message, cx);
        self.save(cx);
    }

    fn show_error(&mut self, message: &str, cx: &mut Context<Self>) {
        let pushed = self.transcript.push_error(message);
        self.push_view(pushed, cx);
    }

    /// Append `text` to the view and resolve the links it brought.
    fn push_view(&mut self, text: String, cx: &mut Context<Self>) {
        if !text.is_empty() {
            self.view.update(cx, |view, cx| view.push_str(&text, cx));
        }
        let targets = self.transcript.take_targets();
        if !targets.is_empty() {
            let core = Host::core(cx);
            let _ = core.with_cave(|cave| {
                self.links.resolve_in(targets, false, cave);
                Ok(())
            });
        }
        cx.notify();
    }

    /// Empty the view (not the agent's history) and reset the context
    /// meter: every way the conversation starts over comes through here (a
    /// new conversation, a provider, model or mode change, another cave).
    fn clear(&mut self, cx: &mut Context<Self>) {
        self.transcript.clear();
        self.links.clear();
        self.usage = ConversationUsage::default();
        self.saved_generation = None;
        self.view.update(cx, |view, cx| view.set_text("", cx));
        self.follow_tail(cx);
        cx.notify();
    }

    /// Start over in this cave: [`Self::clear`], and delete the saved
    /// conversation, which would otherwise come back with the cave.
    fn forget(&mut self, cx: &mut Context<Self>) {
        self.clear(cx);
        if let Some(cave) = self.cave.clone() {
            chat_ops::delete(&cave, cx);
        }
    }

    /// Start a new conversation: stop the reply, empty the view and the
    /// agent's history, and delete the saved conversation.
    pub fn new_conversation(&mut self, cx: &mut Context<Self>) {
        self.drop_stream();
        self.forget(cx);
        Host::core(cx).clear_history();
    }

    // ── Provider, model and mode ─────────────────────────────────────

    /// The agent was reset by a settings change: stop the reply and start
    /// over, as the history went with the old agent.
    /// Re-picking the current value (`Ok(false)`) changes nothing. Returns
    /// whether the agent was reset.
    fn agent_changed(
        &mut self,
        result: Result<bool, AgentOpsError>,
        cx: &mut Context<Self>,
    ) -> bool {
        match result {
            Ok(true) => {
                self.drop_stream();
                self.forget(cx);
                true
            }
            Ok(false) => false,
            Err(err) => {
                self.show_error(&err.to_string(), cx);
                false
            }
        }
    }

    fn select_provider(&mut self, index: usize, cx: &mut Context<Self>) {
        let result = agent_ops::select_provider(index, cx);
        if self.agent_changed(result, cx) {
            self.load_models(cx);
        }
    }

    fn select_model(&mut self, id: String, cx: &mut Context<Self>) {
        let result = agent_ops::select_model(id, cx);
        if self.agent_changed(result, cx) {
            self.refresh_reasoning(cx);
        }
    }

    fn select_mode(&mut self, mode: AgentMode, cx: &mut Context<Self>) {
        let result = agent_ops::select_mode(mode, cx);
        self.agent_changed(result, cx);
    }

    /// Use the reasoning effort `effort` from the next message on. The
    /// conversation stays (the core keeps the agent's history), and so does
    /// a running reply, which goes on at the effort it started with.
    fn select_reasoning(&mut self, effort: ReasoningEffort, cx: &mut Context<Self>) {
        match agent_ops::select_reasoning(effort, cx) {
            Ok(_) => cx.notify(),
            Err(err) => self.show_error(&err.to_string(), cx),
        }
    }

    /// The model picker's popover opened: the model in use is marked.
    fn open_model_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = Host::core(cx).lock_config().agent.selected_model.clone();
        self.model_picker.open(chosen, window, cx);
        cx.notify();
    }

    fn close_model_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.model_picker.close(window, cx);
        cx.notify();
    }

    /// A model was picked in the picker's list (Enter or a click), or
    /// Escape pressed in it.
    fn on_model_list_event(
        &mut self,
        event: &ListEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ListEvent::Confirm(ix) => {
                let picked = self.model_picker.model_at(ix.row, cx);
                self.close_model_picker(window, cx);
                if let Some(id) = picked {
                    self.select_model(id, cx);
                }
            }
            ListEvent::Cancel => self.close_model_picker(window, cx),
            ListEvent::Select(_) => {}
        }
    }

    /// Hand the picker `models`, as a listing would, for tests (which never
    /// ask a provider).
    #[cfg(test)]
    pub fn set_models(&mut self, models: Vec<granit_types::ModelInfo>, cx: &mut Context<Self>) {
        self.model_picker.set_models(models, cx);
        cx.notify();
    }

    /// The model picker, for tests.
    #[cfg(test)]
    pub fn model_picker(&self) -> &model_picker::ModelPicker {
        &self.model_picker
    }

    /// List the selected provider's models, in the background. The model in
    /// use stays listed even if it is one the core leaves out as not able to
    /// chat.
    fn load_models(&mut self, cx: &mut Context<Self>) {
        self.refresh_reasoning(cx);
        self.model_picker.set_models(Vec::new(), cx);
        self.models_error = None;
        let provider = agent_ops::selected_provider(cx);
        let selected = Host::core(cx).lock_config().agent.selected_model.clone();
        self.models_for = provider.clone();
        // Without model listing (tests) the provider is never asked.
        let Some(provider) = provider.filter(|_| Host::lists_models(cx)) else {
            self.models_loading = false;
            self.models_task = None;
            cx.notify();
            return;
        };
        self.models_loading = true;
        self.models_task = Some(cx.spawn(async move |this, cx| {
            let listed = runtime::spawn_abortable(async move {
                granit_core::agent::list_models(&provider, selected.as_deref()).await
            })
            .await;
            this.update(cx, |this, cx| {
                this.models_loading = false;
                match listed {
                    Ok(Ok(models)) => this.model_picker.set_models(models, cx),
                    Ok(Err(err)) => this.models_error = Some(err.to_string().into()),
                    Err(err) => this.models_error = Some(err.to_string().into()),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    // ── Tasks ────────────────────────────────────────────────────────

    /// The built-in commands and tasks offered for what is typed, unless
    /// dismissed (while a reply streams only the built-ins, which alone can
    /// run then). None while the model picker is open, whose list then has
    /// the arrow keys.
    fn visible_tasks(&self, cx: &gpui::App) -> Vec<Suggestion> {
        if self.tasks_dismissed || self.model_picker.is_open() {
            return Vec::new();
        }
        let value = self.input.read(cx).value();
        let mut offered = suggestions(&value, &self.tasks);
        if self.is_streaming() {
            offered.retain(|suggestion| suggestion.command.is_some());
        }
        offered
    }

    /// The names the `/` completion list shows for what is typed, for
    /// tests.
    #[cfg(test)]
    pub fn suggested(&self, cx: &gpui::App) -> Vec<String> {
        self.visible_tasks(cx)
            .into_iter()
            .map(|suggestion| suggestion.name)
            .collect()
    }

    fn complete_task(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = format!("/{name} ");
        self.input.update(cx, |input, cx| {
            // Inserting leaves the cursor after the name.
            input.set_value("", window, cx);
            input.insert(text, window, cx);
            input.focus(window, cx);
        });
        self.task_highlight = 0;
        cx.notify();
    }

    fn move_task_highlight(&mut self, down: bool, cx: &mut Context<Self>) -> bool {
        let count = self.visible_tasks(cx).len();
        if count == 0 {
            return false;
        }
        self.task_highlight = if down {
            (self.task_highlight + 1) % count
        } else {
            (self.task_highlight + count - 1) % count
        };
        cx.notify();
        true
    }

    // ── Rendering ────────────────────────────────────────────────────

    /// The Markdown extensions of the view: the surfaces of user messages,
    /// tool calls and errors, the model's thoughts ([`thought`]), and no
    /// raw HTML.
    fn markdown_extensions(&self, cx: &Context<Self>) -> MarkdownExtensions {
        let extensions = MarkdownExtensions::default()
            .parser_revision(1)
            .raw_html(false);
        let extensions = thought::extend(
            extensions,
            self.transcript.open_thoughts(),
            cx.entity().downgrade(),
        )
        // A user message is a bubble at the right, 85 % of the
        // transcript wide whatever its length: the Kit gives a surface
        // the full width (it cannot hug its text), which is capped here
        // and pushed right by the auto margin.
        .block_surface(USER_SURFACE, |_, cx| {
            let theme = cx.theme();
            div()
                .ml_auto()
                .max_w(gpui::relative(0.85))
                .px_3()
                .py_2()
                .rounded(px(12.))
                .rounded_br(px(4.))
                .bg(theme.border)
                .text_color(theme.foreground)
        })
        // A tool call is one muted line; a long argument is cut off.
        .block_surface(TOOL_SURFACE, |_, cx| {
            let theme = cx.theme();
            h_flex()
                .gap_2()
                .min_w_0()
                .truncate()
                .text_size(ui::TEXT_META)
                .text_color(theme.muted_foreground)
                .child(Icon::new(AppIcon::Wrench).with_size(px(14.)))
        })
        // An error keeps its full text.
        .block_surface(ERROR_SURFACE, |_, cx| {
            let theme = cx.theme();
            h_flex()
                .items_start()
                .gap_2()
                .px_3()
                .py_2()
                .rounded(ui::RADIUS_CARD)
                .bg(theme.danger.opacity(0.12))
                .text_color(theme.danger)
                .child(Icon::new(AppIcon::CircleAlert).with_size(ui::icon_size()))
        });
        #[cfg(test)]
        let extensions = {
            let probe = self.link_probe.clone();
            extensions.block_parser(move |node, _| {
                record_links(node, &mut probe.lock().unwrap());
                None
            })
        };
        extensions
    }

    fn render_conversation(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = cx.theme();
        if self.transcript.is_empty() {
            return v_flex()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .gap_1()
                .p_4()
                .text_center()
                .text_color(theme.muted_foreground)
                .child(div().mb_1().text_color(theme.foreground).child(EMPTY_HINT))
                .children(
                    EXAMPLE_PROMPTS
                        .iter()
                        .map(|prompt| div().text_size(ui::TEXT_META).child(*prompt)),
                )
                .into_any_element();
        }
        // Both hooks read the same snapshot of resolved targets: one decides
        // whether a `wiki:` link draws as a link, the other where a click goes.
        let links = self.links.clone();
        let clicked = self.links.clone();
        let this = cx.entity().downgrade();
        let view = TextView::new(&self.view)
            .scrollable(true)
            .selectable(true)
            .stream_fade(true)
            .markdown_extensions(self.markdown_extensions(cx))
            .link(move |link, _| links.retarget(link))
            .on_link_click(move |url, _, _, cx| match clicked.classify(url) {
                Some(LinkTarget::Note(ResolvedLink { slug, anchor })) => {
                    this.update(cx, |_, cx| cx.emit(ChatEvent::OpenNote { slug, anchor }))
                        .ok();
                }
                // The model writes these links: only web and mail open.
                Some(LinkTarget::External(url)) => external_links::open(&url, cx),
                // A broken link draws as text; nothing to open.
                None => {}
            });
        // `scrollable` needs a parent with a definite height.
        div()
            .debug_selector(|| "chat-conversation".into())
            .flex_1()
            .min_h_0()
            .px(px(14.))
            .py_3()
            .child(view.size_full())
            .into_any_element()
    }

    /// The status row in its slot under the transcript, drawn right below
    /// the transcript's last entry ([`after_last::AfterLast`], whose module
    /// docs say why it is not a block of the document). The transcript's
    /// list is read for where its last row ends; an empty transcript shows
    /// the empty hint instead of the list, so the row stays in its slot.
    fn render_status_after_last(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let status = self.render_status(cx)?;
        if self.transcript.is_empty() {
            return Some(status.into_any_element());
        }
        let list = self.view.read(cx).list_state().clone();
        Some(after_last::AfterLast::new(list, status).into_any_element())
    }

    /// The status row, while a reply runs and none of its text streams: a
    /// spinner and what the agent is doing, with a shimmer over it. Both
    /// animate only while the row is drawn, so the window stops repainting
    /// for them as soon as it is gone. It is never part of the transcript's
    /// document, so neither the saved conversation, a copy nor what the
    /// agent remembers of a stopped reply holds it.
    ///
    /// While the model thinks, the last lines of its thought show under the
    /// label, aligned with its text: at most [`THOUGHT_TAIL_LINES`] lines,
    /// wrapped and clipped at the top, so the newest text shows and the
    /// row grows by a line at a time until it has them all.
    fn render_status(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let label = self.status()?;
        let tail = self.thought_tail();
        let theme = cx.theme();
        let line_height = px(16.);
        Some(
            v_flex()
                .id("chat-status")
                .debug_selector(|| "chat-status".into())
                .flex_none()
                .px(px(14.))
                .font_family(theme.font_family.clone())
                .text_size(ui::TEXT_META)
                .text_color(theme.muted_foreground)
                .child(
                    h_flex()
                        .h(ui::ROW_HEIGHT)
                        .gap_2()
                        .child(
                            Spinner::new()
                                .with_size(px(14.))
                                .color(theme.muted_foreground),
                        )
                        .child(
                            div()
                                .debug_selector(|| "chat-status-label".into())
                                .flex_1()
                                .min_w_0()
                                .child(
                                    // One id for every label, so the sweep
                                    // runs on when the label changes.
                                    ShimmerText::new(label).id("chat-status-label").truncate(),
                                ),
                        ),
                )
                .when_some(tail, |row, tail| {
                    row.child(
                        // Bottom-aligned in a box of at most four lines: the
                        // lines that do not fit are cut off at the top.
                        v_flex()
                            .debug_selector(|| "chat-status-thought".into())
                            .justify_end()
                            .overflow_hidden()
                            .max_h(line_height * THOUGHT_TAIL_LINES as f32)
                            // The spinner's width and the row's gap.
                            .pl(px(14. + 8.))
                            .mb_1p5()
                            .line_height(line_height)
                            .text_color(theme.muted_foreground.opacity(0.75))
                            .child(
                                div()
                                    .debug_selector(|| "chat-status-thought-text".into())
                                    .flex_none()
                                    .child(SharedString::from(tail)),
                            ),
                    )
                }),
        )
    }

    /// The panel's title, the Ask/Agent mode and "New conversation".
    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mode = Host::core(cx).lock_config().agent.mode;
        let segment = |id: &'static str, item: AgentMode, cx: &mut Context<Self>| {
            ui::segment(id, item.label(), item == mode, cx)
                .debug_selector(move || id.to_string())
                .on_click(cx.listener(move |this, _, _, cx| this.select_mode(item, cx)))
        };
        h_flex()
            .flex_none()
            .h(HEADER_HEIGHT)
            .pl(px(14.))
            .pr_2()
            .gap_2()
            .font_family(cx.theme().font_family.clone())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Agent"),
            )
            .child(
                ui::segmented(cx)
                    .child(segment("chat-mode-ask", AgentMode::Ask, cx))
                    .child(segment("chat-mode-agent", AgentMode::Agent, cx)),
            )
            .child(
                ui::icon_button("chat-new", AppIcon::SquarePen, "New conversation")
                    .on_click(cx.listener(|this, _, _, cx| this.new_conversation(cx))),
            )
    }

    /// The provider dropdown of the composer's footer: the selected
    /// provider's icon ([`crate::assets::provider_icon`] of its type) and
    /// name, and a menu
    /// row with icon and name per provider.
    fn render_provider_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let core = Host::core(cx);
        let (providers, selected) = {
            let config = core.lock_config();
            let providers: Vec<(AppIcon, SharedString)> = config
                .agent
                .providers
                .iter()
                .map(|entry| {
                    (
                        crate::assets::provider_icon(entry.provider.provider_type()),
                        entry.display_name().into(),
                    )
                })
                .collect();
            (providers, config.agent.selected_provider)
        };
        let this = cx.entity().downgrade();
        let button = Button::new("chat-provider")
            .ghost()
            .xsmall()
            .dropdown_caret(true)
            .disabled(providers.is_empty());
        // The icon goes before the name as the button's content: the Kit's
        // own button icon is drawn at the button's size, in its text colour.
        let button = match providers.get(selected) {
            Some((icon, name)) => button.accessibility_label(name.clone()).child(
                ui::icon_label(*icon, name.clone(), false, cx)
                    .debug_selector(|| "chat-provider".into()),
            ),
            None => button.label("No provider"),
        };
        // The check goes to the right, since a row's icon takes its place
        // on the left.
        button.dropdown_menu(move |menu, _, _| {
            providers.iter().enumerate().fold(
                menu.check_side(gpui_kit::component::Side::Right),
                |menu, (index, (icon, name))| {
                    let this = this.clone();
                    let (icon, name) = (*icon, name.clone());
                    let checked = index == selected;
                    menu.item(
                        PopupMenuItem::element(move |_, cx| {
                            ui::icon_label(icon, name.clone(), checked, cx)
                                .debug_selector(move || format!("chat-provider-{index}"))
                        })
                        .checked(checked)
                        .on_click(move |_, _, cx| {
                            this.update(cx, |this, cx| this.select_provider(index, cx))
                                .ok();
                        }),
                    )
                },
            )
        })
    }

    /// The reasoning-effort dropdown of the composer's footer, after the
    /// model picker: a brain icon and the name of the effort the model is
    /// used at (`ModelReasoning::effective` of the stored one), and a menu
    /// row per effort the model takes (`ModelReasoning::choices`) with the
    /// check on that one. `None` when the model takes nothing but Auto. It
    /// stays usable while a reply streams; the pick applies from the next
    /// message.
    fn render_reasoning_picker(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let choices = self.reasoning.choices();
        if choices.len() < 2 {
            return None;
        }
        let chosen = self.reasoning.effective(agent_ops::reasoning(cx));
        let label = choices
            .iter()
            .find(|choice| choice.effort == chosen)
            .map_or(chosen.label(), |choice| choice.label);
        let this = cx.entity().downgrade();
        let button = Button::new("chat-reasoning")
            .ghost()
            .xsmall()
            .dropdown_caret(true)
            .tooltip("Reasoning effort")
            .accessibility_label(format!("Reasoning effort: {label}"))
            .child(
                ui::icon_label(AppIcon::Brain, label, false, cx)
                    .debug_selector(|| "chat-reasoning".into()),
            )
            .dropdown_menu(move |menu, _, _| {
                choices.iter().copied().fold(
                    menu.check_side(gpui_kit::component::Side::Right),
                    |menu, choice| {
                        let this = this.clone();
                        let checked = choice.effort == chosen;
                        menu.item(
                            PopupMenuItem::element(move |_, cx| {
                                let theme = cx.theme();
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .when(checked, |label| label.text_color(theme.primary))
                                    .child(choice.label)
                                    .debug_selector(move || {
                                        format!("chat-reasoning-{}", choice.effort.config_value())
                                    })
                            })
                            .checked(checked)
                            .on_click(move |_, _, cx| {
                                this.update(cx, |this, cx| {
                                    this.select_reasoning(choice.effort, cx)
                                })
                                .ok();
                            }),
                        )
                    },
                )
            });
        Some(button)
    }

    /// The efforts the reasoning picker offers, for tests.
    #[cfg(test)]
    pub fn reasoning_choices(&self) -> Vec<ReasoningEffort> {
        self.reasoning
            .choices()
            .into_iter()
            .map(|choice| choice.effort)
            .collect()
    }

    fn render_task_list(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let tasks = self.visible_tasks(cx);
        if tasks.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let highlight = self.task_highlight.min(tasks.len() - 1);
        Some(
            v_flex()
                .id("chat-tasks")
                .mx_3()
                .mb_1()
                .p_1()
                .max_h(px(200.))
                .overflow_y_scroll()
                .rounded(ui::RADIUS_CONTROL)
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .text_color(theme.popover_foreground)
                .font_family(theme.font_family.clone())
                .children(tasks.into_iter().enumerate().map(|(ix, task)| {
                    let name = task.name.clone();
                    let selector = match task.command {
                        Some(_) => format!("chat-command-{name}"),
                        None => format!("chat-task-{name}"),
                    };
                    ui::list_row(
                        SharedString::from(format!("chat-task-{ix}")),
                        ix == highlight,
                        cx,
                    )
                    .debug_selector(move || selector)
                    .gap_2()
                    .child(
                        div()
                            .flex_none()
                            .font_family(theme.mono_font_family.clone())
                            .child(SharedString::from(format!("/{}", task.name))),
                    )
                    .when(!task.description.is_empty(), |row| {
                        row.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(ui::TEXT_META)
                                .text_color(theme.muted_foreground)
                                .child(SharedString::from(task.description.clone())),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.complete_task(&name, window, cx);
                    }))
                })),
        )
    }

    /// The attached notes, each with a remove button, and the open note with
    /// an attach button while it is not attached; `None` when there is
    /// neither.
    fn render_attachments(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let offered = self
            .active_note
            .as_ref()
            .filter(|active| !self.is_attached(&active.slug));
        if self.attached.is_empty() && offered.is_none() {
            return None;
        }
        let theme = cx.theme();
        let streaming = self.is_streaming();
        let chip = |id: SharedString| {
            h_flex()
                .id(id)
                .max_w_full()
                .min_w_0()
                .h(px(22.))
                .gap_1()
                .pl_2()
                .pr(px(2.))
                .rounded(ui::RADIUS_ROW)
                .text_size(ui::TEXT_META)
        };
        let attached = self.attached.iter().enumerate().map(|(ix, note)| {
            let slug = note.slug.clone();
            chip(format!("chat-attached-{ix}").into())
                .bg(ui::accent_tint(theme))
                .text_color(theme.primary)
                .child(Icon::new(IconName::FileText).xsmall())
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(SharedString::from(note.slug.clone())),
                )
                .when_some(note.selected.as_deref(), |chip, selected| {
                    chip.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .italic()
                            .text_color(theme.muted_foreground)
                            .child(SharedString::from(format!(
                                "\"{}\"",
                                selection_preview(selected)
                            ))),
                    )
                })
                .child(
                    Button::new(SharedString::from(format!("chat-detach-{ix}")))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip("Remove attached note")
                        .disabled(streaming)
                        .on_click(cx.listener(move |this, _, _, cx| this.detach(&slug, cx))),
                )
        });
        let offered = offered.map(|active| {
            chip("chat-offered".into())
                .border_1()
                .border_dashed()
                .border_color(theme.muted_foreground.opacity(0.5))
                .text_color(theme.muted_foreground)
                .child(
                    Icon::default()
                        .path(note_icon_path(active.icon.as_deref()))
                        .xsmall(),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(SharedString::from(active.slug.clone())),
                )
                .child(
                    Button::new("chat-attach")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Plus)
                        .tooltip("Attach current note")
                        .disabled(streaming)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::AttachActiveNote))),
                )
        });
        Some(
            h_flex()
                .flex_wrap()
                .gap_1p5()
                .pb_1p5()
                .font_family(theme.font_family.clone())
                .children(attached)
                .children(offered),
        )
    }

    /// The context meter of the composer's footer, once a reply of the
    /// conversation reported its tokens (the core's [`ConversationUsage`]
    /// decides what it says): with a known context window a thin bar
    /// filled to the share used (in the warning colour from
    /// [`granit_core::agent::usage::WARNING_PERCENT`]) and "42%", else the
    /// token count ("18.4k"); its tooltip gives the breakdown.
    ///
    /// It does not grow and shrinks only once the pickers beside it are at
    /// zero width (their `flex_1` has no basis), so they truncate first;
    /// then its text is clipped away while the bar stays.
    fn render_usage(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let label = self.usage.label()?;
        let percent = self.usage.percent();
        let lines: Vec<SharedString> = self
            .usage
            .tooltip()
            .into_iter()
            .map(SharedString::from)
            .collect();
        let theme = cx.theme();
        let fill_color = if self.usage.near_limit() {
            theme.warning
        } else {
            theme.muted_foreground
        };
        let bar = percent.map(|percent| {
            let share = percent.min(100) as f32 / 100.;
            div()
                .flex_none()
                .w(px(METER_WIDTH))
                .h(METER_HEIGHT)
                .rounded_full()
                .overflow_hidden()
                .bg(theme.border)
                .child(
                    div()
                        .h_full()
                        .w(px(METER_WIDTH * share))
                        .rounded_full()
                        .bg(fill_color),
                )
        });
        Some(
            h_flex()
                .id("chat-usage")
                .debug_selector(|| "chat-usage".into())
                .min_w(px(if bar.is_some() { METER_WIDTH } else { 0. }))
                .overflow_hidden()
                .gap_1p5()
                .px_1()
                .text_size(ui::TEXT_META)
                .text_color(theme.muted_foreground)
                .children(bar)
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(SharedString::from(label)),
                )
                .tooltip(move |window, cx| {
                    let lines = lines.clone();
                    Tooltip::element(move |_, _| {
                        v_flex()
                            .py_0p5()
                            .children(lines.iter().cloned().map(|line| div().child(line)))
                    })
                    .build(window, cx)
                }),
        )
    }

    fn render_input(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let core = Host::core(cx);
        let selected_model = core.lock_config().agent.selected_model.clone();
        let models = self.model_picker.models(cx);
        let no_models = models.is_empty();
        let model_label: SharedString = if self.models_loading {
            "Loading models…".into()
        } else if no_models {
            match &self.models_error {
                Some(_) => "Models unavailable".into(),
                None => "No models".into(),
            }
        } else {
            models
                .iter()
                .find(|model| Some(&model.id) == selected_model.as_ref())
                .map(|model| SharedString::from(model.display_name().to_string()))
                .unwrap_or_else(|| "Select a model…".into())
        };
        let model_button = Button::new("chat-model")
            .ghost()
            .xsmall()
            .label(model_label)
            .dropdown_caret(true)
            .disabled(no_models)
            .when_some(self.models_error.clone(), |button, err| button.tooltip(err));
        // With models, the button opens the searchable picker above it.
        let model_button = if no_models {
            model_button.into_any_element()
        } else {
            let this = cx.entity().downgrade();
            self.model_picker
                .render(model_button, move |open, window, cx| {
                    let open = *open;
                    this.update(cx, |this, cx| {
                        if open {
                            this.open_model_picker(window, cx);
                        } else {
                            this.close_model_picker(window, cx);
                        }
                    })
                    .ok();
                })
                .into_any_element()
        };
        // One accent button: it sends, and stops the reply while one runs.
        let send = if self.is_streaming() {
            Button::new("chat-stop")
                .primary()
                .icon(AppIcon::Square)
                .size(ui::icon_button_size())
                .rounded(ui::RADIUS_CONTROL)
                .tooltip("Stop the reply")
                .on_click(cx.listener(|this, _, _, cx| this.stop_by_user(cx)))
        } else {
            Button::new("chat-send")
                .primary()
                .icon(AppIcon::ArrowUp)
                .size(ui::icon_button_size())
                .rounded(ui::RADIUS_CONTROL)
                .tooltip("Send message")
                .disabled(
                    !self.can_send(cx) && parse_command(&self.input.read(cx).value()).is_none(),
                )
                .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
        };
        let provider_button = self.render_provider_picker(cx);
        let reasoning_button = self.render_reasoning_picker(cx);
        let attachments = self.render_attachments(cx);
        let usage = self.render_usage(cx);
        let theme = cx.theme();
        // The composer: one card on the page surface inside the panel.
        v_flex()
            .flex_none()
            .mx_3()
            .mb_3()
            .p_2()
            .rounded(px(12.))
            .border_1()
            .border_color(theme.border)
            .bg(ui::surface_page(theme))
            .children(attachments)
            // Typing stays possible while a reply streams, so `/clear` can
            // run then; a message is sent only once the reply has ended.
            .child(Textarea::new(&self.input).appearance(false))
            .child(
                h_flex()
                    .pt_1()
                    .gap_1()
                    .font_family(theme.font_family.clone())
                    // The pickers give way (their labels truncate) before
                    // the send button moves.
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .gap_1()
                            .child(div().min_w_0().child(provider_button))
                            .child(
                                div()
                                    .min_w_0()
                                    .debug_selector(|| "chat-model".into())
                                    .child(model_button),
                            )
                            // The effort keeps its width: the provider and
                            // model names truncate before it.
                            .children(
                                reasoning_button.map(|button| div().flex_none().child(button)),
                            ),
                    )
                    // The context meter, right-aligned next to the send
                    // button.
                    .children(usage)
                    // The selector lets tests find the button to click it.
                    .child(
                        div()
                            .flex_none()
                            .debug_selector(|| "chat-send".into())
                            .child(send),
                    ),
            )
    }
}

impl Render for ChatPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_delete_focus(window, cx);
        self.model_picker.sync(window, cx);
        let task_list = self.render_task_list(cx);
        let theme = cx.theme();
        let (width, font) = {
            let core = Host::core(cx);
            let config = core.lock_config();
            (
                self.resize.width(f32::from(config.agent_panel.width)),
                config.agent_font.clone(),
            )
        };
        let (font_family, font_size) = crate::theme::resolve_font(&font, theme);
        #[cfg(test)]
        {
            self.drawn_font = Some((font_family.clone(), font_size));
        }
        let (sidebar, sidebar_foreground) = (theme.sidebar, theme.sidebar_foreground);
        // The resize handle on the left edge draws the border line.
        let panel = v_flex()
            .id("chat-panel")
            .key_context(delete_card::CHAT_CONTEXT)
            .w(px(width))
            .h_full()
            .flex_none()
            .overflow_hidden()
            .bg(sidebar)
            .text_color(sidebar_foreground);
        self.resize
            .attach(panel, |this: &mut Self| &mut this.resize, Self::resized, cx)
            .font_family(font_family)
            .text_size(font_size)
            // While the task list is open, the arrow keys move through it.
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                if this.move_task_highlight(false, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                if this.move_task_highlight(true, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(
                cx.listener(|this, _: &gpui_kit::component::input::Escape, _, cx| {
                    if !this.visible_tasks(cx).is_empty() {
                        this.tasks_dismissed = true;
                        cx.notify();
                        cx.stop_propagation();
                    }
                }),
            )
            .child(self.render_header(cx))
            .child(self.render_conversation(cx))
            .children(self.render_status_after_last(cx))
            .children(self.render_delete_card(cx))
            .children(self.render_review_card(cx))
            .children(task_list)
            .child(self.render_input(cx))
            .child(self.resize.handle())
    }
}

/// A selected text shortened to one line for its attachment chip.
fn selection_preview(selected: &str) -> String {
    const MAX_CHARS: usize = 28;
    let collapsed = selected.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= MAX_CHARS {
        return collapsed;
    }
    let truncated: String = collapsed.chars().take(MAX_CHARS).collect();
    format!("{truncated}…")
}

/// Add the URL of every link in `node` to `found`.
#[cfg(test)]
fn record_links(
    node: &gpui_kit::component::text::markdown_ast::Node,
    found: &mut std::collections::BTreeSet<String>,
) {
    use gpui_kit::component::text::markdown_ast::Node;
    if let Node::Link(link) = node {
        found.insert(link.url.clone());
    }
    for child in node.children().into_iter().flatten() {
        record_links(child, found);
    }
}

#[cfg(test)]
mod conversation_tests;
#[cfg(test)]
mod tests;
