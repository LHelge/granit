//! The integrated AI agent: [`Agent`], a rig agent over the configured
//! provider with the cave's tools and the conversation's history, and
//! [`AgentStream`], what one reply streams to a host.
//!
//! [`Agent::from_config_probed`] builds it from the cave's `AgentConfig`:
//! the selected provider's model as a type-erased rig model
//! (`completion_model`), the system prompt rendered from the cave's
//! `system.md` (`prompt`), the tools the config enables (`tools`), the
//! reasoning the model takes (`reasoning`), the provider's own web search
//! when it backs `web_search`, and in Ask mode the passages of the RAG
//! index added to each request (`context`, over `vectordb`). A host
//! rebuilds it whenever the config changes; the history it keeps is in
//! whole turns, so trimming never splits a tool call from its result.
//!
//! [`Agent::stream_with_history`] runs one reply and maps rig's items to
//! [`AgentStreamItem`]s, the same for every provider; every run carries the
//! hook that makes deletes wait for the user (`approval`). What a host
//! shows of a reply comes from here too: the status line (`activity`) and
//! the context meter (`usage`). Each submodule's own docs say how it works.

pub mod activity;
pub mod approval;
mod context;
mod error;
pub mod models;
mod prompt;
pub mod reasoning;
pub mod tools;
pub mod usage;
pub mod vectordb;
#[cfg(test)]
mod web_search_tests;

pub use crate::state::SharedCave;
pub use activity::{thought_label, THOUGHT_TAIL_LINES};
pub use activity::{tool_phrase, EndedThought, ReplyActivity};
pub use approval::{ApprovalRequest, Approver, DeleteSubject};
pub use error::AgentError;
pub use models::model_matches;
pub use usage::{ConversationUsage, TokenCounts, TurnUsage};

use granit_types::AttachedNote;

use std::collections::{HashMap, HashSet, VecDeque};

use granit_types::{
    AgentConfig, AgentMode, ConfigError, ProviderConfig, ReasoningEffort, ToolCallInfo,
};
use rig_agent::tool::server::ToolServer;
/// A conversation message, as the history and [`FinishedTurn`] hold it.
pub use rig_core::completion::message::Message;
use rig_core::completion::{
    CacheRetention, Effort, GenerationOptions, OnUnsupported, ProviderToolDefinition, Reasoning,
};
use rig_core::operation::Completion;
use rig_core::providers::anthropic::{self, Anthropic};
use rig_core::providers::gemini::{Gemini, GeminiConfig};
use rig_core::providers::mistral;
use rig_core::providers::ollama::{Ollama, OllamaConfig};
use rig_core::providers::openai::{self, OpenAI, OpenAIConfig};
use rig_core::DynModel;

use self::vectordb::CaveVectorIndex;

const DEFAULT_OLLAMA_BASE_URL: &str = "http://localhost:11434";

/// `max_tokens` used for Anthropic models whose output limit rig does not
/// know. 64k matches the output limit of the claude-4-generation models and
/// is accepted by every current Anthropic model.
const ANTHROPIC_FALLBACK_MAX_TOKENS: u64 = 64_000;

/// An agent backed by a configurable LLM provider, with session conversation history.
///
/// The rig agent runtime takes the provider's model erased
/// (`DynModel<Completion>`), so a single `rig_agent::Agent` covers every
/// provider; [`completion_model`] builds that model per provider.
///
/// The history is kept in whole turns, each the messages one run committed
/// (the prompt, the assistant messages with their tool calls and reasoning,
/// the tool results), so trimming it never separates a tool call from its
/// result.
#[derive(Clone)]
pub struct Agent {
    inner: rig_agent::Agent,
    /// The cave the tools work on, which the delete approval reads too.
    cave: SharedCave,
    /// The conversation so far, oldest turn first.
    turns: VecDeque<Vec<Message>>,
    /// The number of messages in `turns`.
    history_len: usize,
    max_history: usize,
    max_turns: usize,
    /// The model's context window from rig's catalog, `None` when the
    /// catalog does not list the model ([`context_window`]).
    context_window: Option<u64>,
}

impl std::fmt::Debug for Agent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Agent")
            .field("history_len", &self.history_len)
            .field("max_history", &self.max_history)
            .field("max_turns", &self.max_turns)
            .finish_non_exhaustive()
    }
}

impl Agent {
    /// [`Self::from_config_probed`] without a probe, for tests.
    #[cfg(test)]
    pub(crate) fn from_config(
        config: &AgentConfig,
        cave: SharedCave,
        vector_index: Option<CaveVectorIndex>,
    ) -> Result<Self, AgentError> {
        Self::from_config_probed(config, cave, vector_index, None)
    }

    /// Build a provider-agnostic agent from the provided config and shared
    /// cave handle, with what the Ollama daemon said of the model's
    /// reasoning (`probed`, see [`reasoning::ModelReasoning::probe`]), which
    /// decides what the effort sends for a model rig's catalog does not
    /// describe.
    pub fn from_config_probed(
        config: &AgentConfig,
        cave: SharedCave,
        vector_index: Option<CaveVectorIndex>,
        probed: Option<&reasoning::ModelReasoning>,
    ) -> Result<Self, AgentError> {
        config.validate()?;
        // `validate` checked that the selected provider exists.
        let (provider, model) = config
            .selected_model()
            .ok_or(ConfigError::SelectedOutOfRange {
                selected: config.selected_provider,
                count: config.providers.len(),
            })?;
        // The system prompt is a Tera template: the user's `.granit/agent/system.md`
        // when a cave is open, else the built-in default. The cave lock is taken
        // and released here, before the toolset/agent construction below.
        let base = match crate::state::with_shared_cave(&cave, |c| c.read_system_prompt_raw()) {
            Ok(Some(content)) => content,
            _ => granit_types::DEFAULT_SYSTEM_PROMPT_TEMPLATE.to_string(),
        };
        let skills = crate::state::with_shared_cave(&cave, |c| c.list_skills())
            .ok()
            .unwrap_or_default();
        let presentations = crate::state::with_shared_cave(&cave, |c| c.list_presentations())
            .map(|list| list.into_iter().map(|p| p.slug).collect())
            .unwrap_or_default();
        let system_prompt = prompt::PromptContext::from_config(
            config,
            vector_index.is_some(),
            skills,
            presentations,
        )
        .render(&base);
        // The toolset gets the vector index in both modes (semantic_search
        // is read-only); the Ask-only gate below applies to the automatic
        // note context.
        let cave_tools = tools::build_toolset(cave.clone(), config, vector_index.as_ref());
        let model = completion_model(provider, model);
        let sent =
            reasoning::ModelReasoning::of_model(provider, &model, probed).sent(config.reasoning);
        let window = context_window(&model);
        let hosted_search = hosted_search_for(config, provider, &model);
        let inner = configure_agent(
            model,
            cave_tools,
            hosted_search,
            &system_prompt,
            ask_context(config, vector_index),
            options_with(sent.reasoning, caches_prompts(provider)),
            sent.think.then(reasoning::ollama_think),
        );

        Ok(Self::with_inner(inner, cave, config, window))
    }

    /// An agent over `model` instead of a configured provider: `config`'s
    /// toolset (without semantic search), limits and generation options
    /// ([`generation_options`], caching on), and `system_prompt` as it is. For tests,
    /// which pass rig's `MockCompletionModel`, and hosts that bring a model
    /// of their own.
    pub fn with_model(
        model: impl Into<DynModel<Completion>>,
        cave: SharedCave,
        config: &AgentConfig,
        system_prompt: &str,
    ) -> Self {
        let model = model.into();
        let window = context_window(&model);
        let inner = configure_agent(
            model,
            tools::build_toolset(cave.clone(), config, None),
            None,
            system_prompt,
            None,
            generation_options(config.reasoning, true),
            None,
        );
        Self::with_inner(inner, cave, config, window)
    }

    /// An agent over the built rig agent `inner`, whose tools work on
    /// `cave`, with an empty history, `config`'s limits and the model's
    /// `context_window`.
    fn with_inner(
        inner: rig_agent::Agent,
        cave: SharedCave,
        config: &AgentConfig,
        context_window: Option<u64>,
    ) -> Self {
        Self {
            inner,
            cave,
            turns: VecDeque::new(),
            history_len: 0,
            max_history: config.max_history,
            max_turns: config.max_turns,
            context_window,
        }
    }

    /// The model's context window in tokens, from rig's catalog; `None`
    /// when the catalog does not list the model.
    pub fn context_window(&self) -> Option<u64> {
        self.context_window
    }

    /// Record a turn, so the next message sees it: the messages of a
    /// finished reply ([`FinishedTurn::messages`], unmodified, since rig
    /// replays signed reasoning only as it came), or of a stopped one
    /// ([`partial_turn`]). Hosts call this only when the agent is still the
    /// one that streamed the reply (same generation). An empty turn records
    /// nothing.
    ///
    /// The history holds at most `max_history` messages, trimmed by
    /// dropping the oldest turns whole; the latest turn is kept even when it
    /// alone is longer.
    pub fn record_turn(&mut self, messages: Vec<Message>) {
        if messages.is_empty() {
            return;
        }
        self.history_len += messages.len();
        self.turns.push_back(messages);
        while self.history_len > self.max_history && self.turns.len() > 1 {
            if let Some(dropped) = self.turns.pop_front() {
                self.history_len -= dropped.len();
            }
        }
    }

    /// The number of messages in the history.
    pub fn history_len(&self) -> usize {
        self.history_len
    }

    /// Clear all conversation history.
    pub fn clear_history(&mut self) {
        self.turns.clear();
        self.history_len = 0;
    }

    /// The history's turns, oldest first, each the messages one run
    /// committed: what a saved conversation keeps.
    pub fn history_turns(&self) -> Vec<Vec<Message>> {
        self.turns.iter().cloned().collect()
    }

    /// Replace the history with `turns` (a saved conversation's), oldest
    /// first, each recorded as [`Self::record_turn`] would, so it is
    /// trimmed to `max_history` the same way.
    pub fn load_history(&mut self, turns: Vec<Vec<Message>>) {
        self.clear_history();
        for turn in turns {
            self.record_turn(turn);
        }
    }

    /// Clone the agent and snapshot the current history, its turns' messages
    /// in order, for use across await points.
    pub fn snapshot(&self) -> (Self, Vec<Message>) {
        (self.clone(), self.turns.iter().flatten().cloned().collect())
    }

    /// Stream a prompt through the underlying provider agent.
    ///
    /// Returns a type-erased stream that yields the same items
    /// regardless of provider. Its deletes wait for the user
    /// ([`approval`]): a host that asks takes the stream's
    /// [`AgentStream::approver`] before polling it; without one they are
    /// denied.
    pub async fn stream_with_history(
        &self,
        prompt: &str,
        history: Vec<Message>,
    ) -> Result<AgentStream, AgentError> {
        use futures::StreamExt;

        let (approvals, requests) = approval::Approvals::new();
        let stream = self
            .inner
            .prompt(prompt)
            .add_hook(approval::DeleteApproval {
                cave: self.cave.clone(),
                approvals: approvals.clone(),
            })
            .history(history)
            .max_turns(self.max_turns)
            .stream();
        let mut items = ItemMapper {
            approvals: Some(approvals.clone()),
            context_window: self.context_window,
            ..ItemMapper::default()
        };
        Ok(AgentStream {
            inner: Box::pin(stream.flat_map(move |item| {
                let mapped = match item {
                    Ok(item) => items.items(item).into_iter().map(Ok).collect(),
                    Err(e) => {
                        let error = AgentError::from(e);
                        if let AgentError::ContextOverflow(reason) = &error {
                            log::warn!("The conversation outgrew the model's context: {reason}");
                        }
                        vec![Err(error)]
                    }
                };
                futures::stream::iter(mapped)
            })),
            approvals,
            requests: Some(requests),
            approver: approval::ApproverSlot::default(),
        })
    }
}

/// Maps the items of one of rig's streamed runs onto the
/// provider-independent [`AgentStreamItem`]s, keeping what it needs to
/// report each tool call's start and its one end.
///
/// Call ids need not be unique: rig accepts a provider that reuses an id in
/// a later turn, or for several calls of one batch. So nothing here is a
/// set of ids; per id it counts the calls still open.
#[derive(Default)]
struct ItemMapper {
    /// Per id, the committed calls that have not ended, oldest first.
    open: HashMap<String, VecDeque<ToolCallInfo>>,
    /// Per id, the calls that ended with a live item and whose committed
    /// `ToolResult` is still to come (it must then not end a call again).
    ended_live: HashMap<String, usize>,
    /// The run's approvals, which know the calls the user denied.
    approvals: Option<std::sync::Arc<approval::Approvals>>,
    /// The model's context window, for the finished turn's usage.
    context_window: Option<u64>,
    /// The provider-run web searches that started and have not ended, with
    /// their provider's id, in start order ([`Self::hosted_step`]).
    hosted: Vec<(String, ToolCallInfo)>,
}

/// The name a provider-run web search shows under, the same as Brave's tool.
const WEB_SEARCH: &str = "web_search";

impl ItemMapper {
    /// Map one item of the run to what the stream yields for it: one
    /// [`Self::map`] item, except for what a provider-run tool and cited
    /// text become.
    ///
    /// - A provider-hosted web search arrives as opaque provider items, not
    ///   as rig's tool calls ([`Self::hosted_step`]); it starts and ends like
    ///   one of Granit's tools, so the chat shows it the same way.
    /// - A text part that ends with web citations is followed by their
    ///   links as Markdown text ([`cited_links`]).
    /// - The run's final response first ends, as failed, every hosted search
    ///   still open: Anthropic can end a reply (`pause_turn`, which rig reads
    ///   as a stop) while its server tool runs, and the chat writes a call's
    ///   line only when it ends.
    fn items(&mut self, item: rig_agent::agent::MultiTurnStreamItem) -> Vec<AgentStreamItem> {
        use rig_agent::agent::MultiTurnStreamItem;
        use rig_core::message::AssistantContent;
        use rig_core::streaming::{Item, StreamEvent};

        if let MultiTurnStreamItem::FinalResponse(_) = &item {
            let mut items: Vec<AgentStreamItem> = std::mem::take(&mut self.hosted)
                .into_iter()
                .map(|(id, call)| AgentStreamItem::ToolEnded {
                    id,
                    call,
                    failed: true,
                    denied: false,
                })
                .collect();
            items.push(self.map(item));
            return items;
        }
        let items = match &item {
            MultiTurnStreamItem::StreamAssistantItem(Item::Event(StreamEvent::End {
                content: AssistantContent::Opaque(opaque),
                ..
            })) => self.hosted_step(&opaque.item),
            MultiTurnStreamItem::StreamAssistantItem(Item::Event(StreamEvent::End {
                content: AssistantContent::Text(text),
                ..
            })) => cited_links(text)
                .map(AgentStreamItem::Text)
                .into_iter()
                .collect(),
            MultiTurnStreamItem::StreamAssistantItem(Item::Unknown(payload)) => {
                self.hosted_progress(payload.value()).into_iter().collect()
            }
            _ => return vec![self.map(item)],
        };
        if items.is_empty() {
            vec![AgentStreamItem::Other]
        } else {
            items
        }
    }

    /// What a finished provider item of a hosted web search reports:
    ///
    /// - Anthropic's `server_tool_use` of `web_search` starts the search,
    ///   with its `query`; the `web_search_tool_result` answering it (by
    ///   `tool_use_id`) ends it, failed when its content is a
    ///   `web_search_tool_result_error`.
    /// - OpenAI's `web_search_call` ends the search, with its
    ///   `action.query`, failed when its `status` is `failed`; it starts it
    ///   too, unless its progress already did ([`Self::hosted_progress`]).
    ///
    /// Any other provider item reports nothing.
    fn hosted_step(&mut self, item: &serde_json::Value) -> Vec<AgentStreamItem> {
        let text = |pointer: &str| item.pointer(pointer).and_then(serde_json::Value::as_str);
        let search = |query: Option<&str>| ToolCallInfo {
            name: WEB_SEARCH.to_string(),
            param: query.map(str::to_string),
        };
        match text("/type") {
            Some("server_tool_use") if text("/name") == Some(WEB_SEARCH) => {
                let Some(id) = text("/id") else {
                    return Vec::new();
                };
                let call = search(text("/input/query"));
                self.hosted.push((id.to_string(), call.clone()));
                vec![AgentStreamItem::ToolStarted {
                    id: id.to_string(),
                    call,
                }]
            }
            Some("web_search_tool_result") => {
                let Some(id) = text("/tool_use_id") else {
                    return Vec::new();
                };
                let failed = text("/content/type") == Some("web_search_tool_result_error");
                let call = self.end_hosted(id).unwrap_or_else(|| search(None));
                vec![AgentStreamItem::ToolEnded {
                    id: id.to_string(),
                    call,
                    failed,
                    denied: false,
                }]
            }
            Some("web_search_call") => {
                let Some(id) = text("/id") else {
                    return Vec::new();
                };
                let call = search(text("/action/query"));
                let ended = AgentStreamItem::ToolEnded {
                    id: id.to_string(),
                    call: call.clone(),
                    failed: text("/status") == Some("failed"),
                    denied: false,
                };
                if self.end_hosted(id).is_some() {
                    vec![ended]
                } else {
                    vec![
                        AgentStreamItem::ToolStarted {
                            id: id.to_string(),
                            call,
                        },
                        ended,
                    ]
                }
            }
            _ => Vec::new(),
        }
    }

    /// A provider event rig does not model, as `frame` came: OpenAI's
    /// `response.web_search_call.in_progress` starts the search its
    /// `item_id` names (its query comes only with the finished item, so the
    /// status says "Searching the web…" until then). Anything else reports
    /// nothing.
    fn hosted_progress(&mut self, frame: &serde_json::Value) -> Option<AgentStreamItem> {
        let text = |key: &str| frame.get(key).and_then(serde_json::Value::as_str);
        if text("type") != Some("response.web_search_call.in_progress") {
            return None;
        }
        let id = text("item_id")?;
        if self.hosted.iter().any(|(open, _)| open == id) {
            return None;
        }
        let call = ToolCallInfo {
            name: WEB_SEARCH.to_string(),
            param: None,
        };
        self.hosted.push((id.to_string(), call.clone()));
        Some(AgentStreamItem::ToolStarted {
            id: id.to_string(),
            call,
        })
    }

    /// Take the open hosted search of `id` off the open ones.
    fn end_hosted(&mut self, id: &str) -> Option<ToolCallInfo> {
        let at = self.hosted.iter().position(|(open, _)| open == id)?;
        Some(self.hosted.remove(at).1)
    }

    /// Map one item of the run.
    ///
    /// - A call starts with rig's live `ToolExecutionStarted`
    ///   ([`AgentStreamItem::ToolStarted`]).
    /// - It ends ([`AgentStreamItem::ToolEnded`], once per call) with its
    ///   first live `ToolResultItem` (`index` 0), which comes as soon as the
    ///   call is done rather than when its whole batch settles; a call that
    ///   reports no live item (an empty JSON array, or one answered without
    ///   running) ends with its committed `ToolResult`, which for a call
    ///   that ended live is `Other`. Whether it failed is the result's
    ///   `is_error`, which rig sets for a tool error, a refused call and a
    ///   call that never ran, whatever text the model gets; whether the user
    ///   denied it, the run's approvals. Calls of one id end in the order
    ///   they were committed.
    /// - The model opening a tool-call part (`StreamEvent::Start` of
    ///   `PartKind::ToolCall`, before its arguments stream) is
    ///   [`AgentStreamItem::ToolCallOpened`].
    /// - A reasoning part's start is an empty [`AgentStreamItem::Reasoning`]
    ///   (a redacted thought streams no text), each of its deltas one with
    ///   the text.
    /// - The committed `ToolCall` only records the call's main argument.
    /// - The final response is [`AgentStreamItem::Done`] with the run's
    ///   messages and usage ([`TurnUsage::of_run`]: its totals, the input
    ///   tokens of its last model call, the model's context window).
    /// - The rest of the provider's events (`StreamEvent::{Start}` of other
    ///   parts, `Arguments`, `End`), `ToolExecutionCommitted`, the per-call
    ///   `CompletionCall` usage (the final response has it all) and the
    ///   rest are `Other`.
    fn map(&mut self, item: rig_agent::agent::MultiTurnStreamItem) -> AgentStreamItem {
        use rig_agent::agent::MultiTurnStreamItem;
        use rig_core::streaming::{Item, PartKind, StreamEvent};

        match item {
            MultiTurnStreamItem::StreamAssistantItem(Item::Event(StreamEvent::Text {
                text,
                ..
            })) => AgentStreamItem::Text(text),
            MultiTurnStreamItem::StreamAssistantItem(Item::Event(StreamEvent::Start {
                kind: PartKind::ToolCall,
                ..
            })) => AgentStreamItem::ToolCallOpened,
            // A reasoning part opens before its text streams, and a
            // redacted one streams none: its start is an empty delta.
            MultiTurnStreamItem::StreamAssistantItem(Item::Event(StreamEvent::Start {
                kind: PartKind::Reasoning,
                ..
            })) => AgentStreamItem::Reasoning(String::new()),
            MultiTurnStreamItem::StreamAssistantItem(Item::Event(StreamEvent::Reasoning {
                text,
                ..
            })) => AgentStreamItem::Reasoning(text),
            MultiTurnStreamItem::ToolCall { tool_call } => {
                self.open
                    .entry(tool_call.id.to_string())
                    .or_default()
                    .push_back(activity::tool_call_info(&tool_call));
                AgentStreamItem::Other
            }
            MultiTurnStreamItem::ToolExecutionStarted { tool_call } => {
                AgentStreamItem::ToolStarted {
                    id: tool_call.id.to_string(),
                    call: activity::tool_call_info(&tool_call),
                }
            }
            MultiTurnStreamItem::ToolResultItem {
                tool_result, index, ..
            } => {
                if index != 0 {
                    return AgentStreamItem::Other;
                }
                *self
                    .ended_live
                    .entry(tool_result.call.to_string())
                    .or_default() += 1;
                self.end(&tool_result)
            }
            MultiTurnStreamItem::ToolResult { tool_result } => {
                let id = tool_result.call.to_string();
                if let Some(count) = self.ended_live.get_mut(&id).filter(|count| **count > 0) {
                    *count -= 1;
                    return AgentStreamItem::Other;
                }
                self.end(&tool_result)
            }
            MultiTurnStreamItem::FinalResponse(response) => AgentStreamItem::Done(FinishedTurn {
                usage: TurnUsage::of_run(&response, self.context_window),
                messages: response.messages,
            }),
            _ => AgentStreamItem::Other,
        }
    }

    /// The end of the oldest open call of `result`'s id.
    fn end(&mut self, result: &rig_core::message::ToolResult) -> AgentStreamItem {
        let id = result.call.to_string();
        let call = self
            .open
            .get_mut(&id)
            .and_then(VecDeque::pop_front)
            .unwrap_or_else(|| ToolCallInfo {
                name: result.name.as_str().to_string(),
                param: None,
            });
        // rig reports a refusal as an error; whether the user refused is
        // the approvals' to say.
        let denied = result.is_error
            && self
                .approvals
                .as_ref()
                .is_some_and(|approvals| approvals.take_denied(&id));
        AgentStreamItem::ToolEnded {
            id,
            call,
            failed: result.is_error,
            denied,
        }
    }
}

/// The web pages `text` cites (a provider's web search found them) that its
/// text does not already link, as Markdown links to append after it:
/// ` ([Title](<url>), …)`, each page once, titled by its title or else its
/// URL. A text that ends a paragraph gets them as a line of their own.
/// `None` when there is nothing to add.
///
/// Anthropic's answer cites its sources beside the text and links none
/// itself; OpenAI's writes its links into the text, so its citations add
/// nothing.
fn cited_links(text: &rig_core::message::Text) -> Option<String> {
    use rig_core::message::SourceLocation;

    let mut seen = HashSet::new();
    let links: Vec<String> = text
        .citations()
        .iter()
        .flat_map(|citation| &citation.sources)
        .filter_map(|source| match &source.location {
            SourceLocation::Url { url } => Some((url.as_str(), source.title.as_deref())),
            _ => None,
        })
        .filter(|(url, _)| !url.is_empty() && !text.text.contains(url) && seen.insert(*url))
        .map(|(url, title)| {
            let title = title.map(str::trim).filter(|title| !title.is_empty());
            format!(
                "[{}](<{}>)",
                markdown_label(title.unwrap_or(url)),
                url.replace('<', "%3C").replace('>', "%3E")
            )
        })
        .collect();
    if links.is_empty() {
        return None;
    }
    let links = format!("({})", links.join(", "));
    Some(if text.text.ends_with('\n') {
        format!("{links}\n\n")
    } else if text.text.is_empty() || text.text.ends_with(char::is_whitespace) {
        links
    } else {
        format!(" {links}")
    })
}

/// `label` as the text of a Markdown link: on one line, with the characters
/// that would end or format it escaped.
fn markdown_label(label: &str) -> String {
    let mut escaped = String::with_capacity(label.len());
    for c in label.chars() {
        match c {
            '\r' | '\n' => escaped.push(' '),
            '\\' | '[' | ']' | '*' | '_' | '`' | '<' | '>' => {
                escaped.push('\\');
                escaped.push(c);
            }
            c => escaped.push(c),
        }
    }
    escaped
}

/// The messages of a reply that was stopped before it finished, for
/// [`Agent::record_turn`]: the prompt as sent and the reply text that
/// arrived. Its tool calls are left out, since rig hands out no complete
/// message list for a run that did not finish. Empty when no text arrived.
pub fn partial_turn(prompt: &str, reply: &str) -> Vec<Message> {
    if reply.is_empty() {
        return Vec::new();
    }
    vec![Message::user(prompt), Message::assistant(reply)]
}

/// The erased completion model of `provider` for `model`, on rig's shared
/// reqwest transport. Building it touches no network.
///
/// - Ollama: the daemon's native `/api/chat` (`native_completion`), not its
///   OpenAI-compatible `/v1`, which rig's `completion` would pick.
/// - Anthropic: the Messages API, with `max_tokens` filled in when rig's
///   catalog does not know the model ([`anthropic_completion_model`]).
/// - OpenAI: OpenAI's own API on the Responses endpoint (`responses`, the
///   OpenAI dialect's default route), where reasoning is returned.
/// - Gemini: the native GenerateContent API.
/// - Mistral: the OpenAI client in its Mistral dialect, on Chat Completions.
/// - OpenRouter: the OpenAI client in its OpenRouter dialect, on Chat
///   Completions.
/// - OpenAI-compatible: the OpenAI dialect at the configured base URL, always
///   on Chat Completions (`chat`), never the Responses API that rig's OpenAI
///   dialect defaults to.
fn completion_model(provider: &ProviderConfig, model: &str) -> DynModel<Completion> {
    match provider {
        ProviderConfig::Ollama { base_url } => ollama_client(base_url.as_deref())
            .native_completion(model)
            .into(),
        ProviderConfig::Anthropic { api_key } => {
            anthropic_completion_model(&Anthropic::new(api_key.expose()), model).into()
        }
        ProviderConfig::OpenAi { api_key } => {
            openai_model(OpenAIConfig::new(api_key.expose()), model)
        }
        ProviderConfig::Gemini { api_key } => {
            gemini_model(GeminiConfig::new(api_key.expose()), model)
        }
        ProviderConfig::Mistral { api_key } => mistral::new(api_key.expose()).chat(model).into(),
        ProviderConfig::OpenRouter { api_key } => {
            openrouter_model(openrouter_config(api_key.expose()), model)
        }
        ProviderConfig::OpenAiCompatible { api_key, base_url } => {
            openai_compatible_client(api_key.expose(), base_url)
                .chat(model)
                .into()
        }
    }
}

/// The provider's own web search, as rig sends it among the request's
/// tools, for a provider whose search Granit uses when no Brave key is set
/// and `provider_search` is on
/// ([`tools::web_search_source`]); `None` for the others. The provider runs
/// the search and bills each one.
///
/// - Anthropic: the `web_search_20250305` server tool, named `web_search`,
///   at most [`HOSTED_SEARCHES_PER_REQUEST`] searches per request.
/// - OpenAI (Responses API): the hosted `web_search` tool.
/// - Gemini: none. Its Google Search grounding streams no call or result rig
///   reports (only grounding metadata, cited after the text has streamed),
///   and Gemini 2.x refuses it beside function declarations, which every
///   Granit request carries.
/// - Ollama, Mistral, OpenRouter, an OpenAI-compatible endpoint: none.
pub(crate) fn hosted_web_search(provider: &ProviderConfig) -> Option<ProviderToolDefinition> {
    match provider {
        ProviderConfig::Anthropic { .. } => Some(
            ProviderToolDefinition::new("web_search_20250305")
                .with_config("name", serde_json::json!("web_search"))
                .with_config("max_uses", serde_json::json!(HOSTED_SEARCHES_PER_REQUEST)),
        ),
        ProviderConfig::OpenAi { .. } => Some(ProviderToolDefinition::new("web_search")),
        ProviderConfig::Gemini { .. }
        | ProviderConfig::Ollama { .. }
        | ProviderConfig::Mistral { .. }
        | ProviderConfig::OpenRouter { .. }
        | ProviderConfig::OpenAiCompatible { .. } => None,
    }
}

/// The most searches Anthropic's web search makes for one request, to
/// bound what one message costs.
const HOSTED_SEARCHES_PER_REQUEST: u32 = 5;

/// `provider`'s hosted web search for `model`, when `config` asks for it
/// ([`tools::web_search_source`] is the provider's): left out for a model
/// rig's catalog says calls no tools, which would refuse the request. A
/// model the catalog does not list gets it, and a refusal reaches the chat
/// as the provider's error.
fn hosted_search_for(
    config: &AgentConfig,
    provider: &ProviderConfig,
    model: &DynModel<Completion>,
) -> Option<ProviderToolDefinition> {
    if tools::web_search_source(config) != Some(tools::WebSearchSource::Provider) {
        return None;
    }
    if model.spec().is_some_and(|spec| !spec.tools) {
        return None;
    }
    hosted_web_search(provider)
}

/// OpenAI's `model` on the Responses endpoint, as `config` reaches it.
fn openai_model(config: OpenAIConfig, model: &str) -> DynModel<Completion> {
    config.client().responses(model).into()
}

/// Gemini's `model` on GenerateContent, as `config` reaches it.
fn gemini_model(config: GeminiConfig, model: &str) -> DynModel<Completion> {
    config.client().completion(model).into()
}

/// OpenRouter: the OpenAI client in rig's OpenRouter dialect, at its public
/// base URL.
fn openrouter_config(api_key: &str) -> OpenAIConfig {
    OpenAIConfig::with_key(&openai::wire::OPENROUTER, api_key)
}

/// OpenRouter's `model` on Chat Completions, as `config` reaches it.
fn openrouter_model(config: OpenAIConfig, model: &str) -> DynModel<Completion> {
    config.client().chat(model).into()
}

/// The Ollama daemon at `base_url`, or the local one.
fn ollama_client(base_url: Option<&str>) -> Ollama {
    OllamaConfig::new()
        .with_base_url(base_url.unwrap_or(DEFAULT_OLLAMA_BASE_URL))
        .client()
}

/// An OpenAI-shaped server at `base_url`: the OpenAI dialect with its base URL
/// replaced.
fn openai_compatible_client(api_key: &str, base_url: &str) -> OpenAI {
    OpenAIConfig::with_key(&openai::wire::OPENAI, api_key)
        .with_base_url(base_url)
        .client()
}

/// Build the Anthropic completion model, ensuring `max_tokens` will be set.
///
/// Anthropic requires `max_tokens` on every request. rig only knows per-model
/// defaults for the model ids in its catalog and otherwise leaves it unset,
/// which fails at request time — so fill in a fallback for model ids rig
/// doesn't recognize.
fn anthropic_completion_model(
    client: &Anthropic,
    model: &str,
) -> rig_core::Model<anthropic::Messages> {
    let mut completion_model = client.completion(model);
    if completion_model.wire.default_max_tokens.is_none() {
        completion_model.wire.default_max_tokens = Some(ANTHROPIC_FALLBACK_MAX_TOKENS);
    }
    completion_model
}

/// The automatic note context of `config`'s mode: the matching passages of
/// `vector_index` in Ask mode ([`context::PassageContext`], limited by
/// `config.rag`), none in Agent mode or without an index.
fn ask_context(
    config: &AgentConfig,
    vector_index: Option<CaveVectorIndex>,
) -> Option<context::PassageContext> {
    match config.mode {
        AgentMode::Ask => vector_index.map(|index| {
            context::PassageContext::new(index, context::ContextLimits::from_config(&config.rag))
        }),
        AgentMode::Agent => None,
    }
}

/// Apply the provider-independent agent configuration — preamble, toolset,
/// the provider's hosted web search ([`hosted_search_for`]), Ask mode's note
/// context ([`ask_context`]) and the generation options (see
/// [`generation_options`]) — to a rig agent over `model`.
fn configure_agent(
    model: DynModel<Completion>,
    cave_tools: ToolServer,
    hosted_search: Option<ProviderToolDefinition>,
    system_prompt: &str,
    note_context: Option<context::PassageContext>,
    options: GenerationOptions,
    additional_params: Option<serde_json::Value>,
) -> rig_agent::Agent {
    let mut builder = rig_agent::AgentBuilder::new(model)
        .preamble(system_prompt)
        .options(options);
    if let Some(params) = additional_params {
        builder = builder.additional_params(params);
    }
    if let Some(search) = hosted_search {
        builder = builder.provider_tool(search);
    }
    if let Some(note_context) = note_context {
        builder = builder.add_hook(note_context);
    }
    builder.tool_server_handle(cave_tools.run()).build()
}

/// The context window of `model` in tokens, from rig's catalog
/// (`DynModel::spec`: the built-in catalog's entry for the provider's
/// catalog key, `model.name()`, and the model id); `None` for a model the
/// catalog does not list, such as most local Ollama models.
fn context_window(model: &DynModel<Completion>) -> Option<u64> {
    model.spec()?.context_window.map(u64::from)
}

/// The generation options every request carries:
///
/// - Prompt caching, when `cache`, whatever the effort: rig's portable `CacheRetention::Short`, which
///   each provider maps to its own (Anthropic's top-level `cache_control`
///   breakpoint, OpenAI's in-memory retention, OpenRouter's
///   `cache_control` on Anthropic upstreams; omitted where caching is
///   implicit, as on Gemini). The unchanged prefix of a growing
///   conversation (system prompt, tools, earlier turns) is then read from
///   the cache instead of paid for in full.
/// - The reasoning for `effort`: none for `Auto` (the provider's default,
///   as before the setting existed), else rig's portable reasoning option,
///   `Off` or an effort level (Anthropic's adaptive thinking, Ollama's
///   `think`, OpenAI's `reasoning_effort`, …). An agent built from the
///   config sends what [`reasoning::ModelReasoning::sent`] picks for the
///   model ([`options_with`]).
///
/// An option a model cannot honour (a model that does not reason, or
/// cannot stop reasoning, or has no cache control) is skipped with a
/// warning instead of failing the request (`OnUnsupported::Ignore`), so it
/// still answers. Options that set anything turn on rig's catalog checks,
/// which only ever leave out what the request sets from a typed source;
/// the agent sets no `temperature` or `top_p`, and the tools are always
/// sent as they are, so caching alone changes nothing else in a request.
///
/// `cache` is false for an OpenAI-compatible endpoint ([`caches_prompts`]).
fn generation_options(effort: ReasoningEffort, cache: bool) -> GenerationOptions {
    options_with(rig_reasoning(effort), cache)
}

/// [`generation_options`] with rig's portable `reasoning` itself, as
/// [`reasoning::ModelReasoning`] picks it for a model (`None`: the
/// provider's default).
fn options_with(reasoning: Option<Reasoning>, cache: bool) -> GenerationOptions {
    let mut options = GenerationOptions::default().on_unsupported(OnUnsupported::Ignore);
    if cache {
        options = options.cache(CacheRetention::Short);
    }
    match reasoning {
        Some(reasoning) => options.reasoning(reasoning),
        None => options,
    }
}

/// Rig's portable reasoning option for `effort`; `None` for `Auto`.
fn rig_reasoning(effort: ReasoningEffort) -> Option<Reasoning> {
    Some(match effort {
        ReasoningEffort::Auto => return None,
        ReasoningEffort::Off => Reasoning::Off,
        ReasoningEffort::Low => Reasoning::Effort(Effort::Low),
        ReasoningEffort::Medium => Reasoning::Effort(Effort::Medium),
        ReasoningEffort::High => Reasoning::Effort(Effort::High),
    })
}

/// Whether requests to `provider` ask for prompt caching: every hosted
/// provider, not Ollama or an OpenAI-compatible endpoint.
///
/// - Ollama: rig's native wire refuses every retention ("Ollama has no
///   prompt cache retention"), so asking would only log a warning on every
///   model call; Ollama reuses the loaded prompt by itself.
/// - OpenAI-compatible: rig cannot tell what such a server is, so it would
///   send OpenAI's own `prompt_cache_retention` field for a model it does
///   not list, which a strict server (Groq, for one) refuses with an error
///   instead of ignoring; these servers cache implicitly where they cache
///   at all.
fn caches_prompts(provider: &ProviderConfig) -> bool {
    !matches!(
        provider,
        ProviderConfig::Ollama { .. } | ProviderConfig::OpenAiCompatible { .. }
    )
}

/// Query the selected provider's API for the models the agent can chat
/// with: models that cannot chat (embedding, speech, image models, …) are
/// left out ([`models::chats`]), except `selected`, the model in use, which
/// stays listed whenever the provider lists it. Deduplicated by id, in the
/// provider's order, except OpenRouter's (hundreds of models from many
/// vendors), which are sorted by name so each vendor's models stand
/// together ([`sort_by_name`]).
pub async fn list_models(
    provider: &ProviderConfig,
    selected: Option<&str>,
) -> Result<Vec<granit_types::ModelInfo>, AgentError> {
    let models = match provider {
        ProviderConfig::Ollama { base_url } => {
            ollama_client(base_url.as_deref()).list_models().await?
        }
        ProviderConfig::Anthropic { api_key } => {
            Anthropic::new(api_key.expose()).list_models().await?
        }
        ProviderConfig::OpenAi { api_key } => OpenAI::new(api_key.expose()).list_models().await?,
        ProviderConfig::Gemini { api_key } => Gemini::new(api_key.expose()).list_models().await?,
        ProviderConfig::Mistral { api_key } => mistral::new(api_key.expose()).list_models().await?,
        ProviderConfig::OpenRouter { api_key } => {
            openrouter_config(api_key.expose())
                .client()
                .list_models()
                .await?
        }
        ProviderConfig::OpenAiCompatible { api_key, base_url } => {
            openai_compatible_client(api_key.expose(), base_url)
                .list_models()
                .await?
        }
    };

    Ok(chat_models(provider, models, selected))
}

/// The models of a provider's listing that the chat offers (see
/// [`list_models`]).
fn chat_models(
    provider: &ProviderConfig,
    listed: impl IntoIterator<Item = rig_core::model::ModelInfo>,
    selected: Option<&str>,
) -> Vec<granit_types::ModelInfo> {
    let chat = listed
        .into_iter()
        .filter(|model| Some(model.id.as_str()) == selected || models::chats(provider, model))
        .map(|model| granit_types::ModelInfo {
            id: model.id,
            name: model.name,
        });
    let mut models = dedup_model_infos(chat);
    if matches!(provider, ProviderConfig::OpenRouter { .. }) {
        sort_by_name(&mut models);
    }
    models
}

/// Sort `models` by their shown name, ignoring case, then by id.
/// OpenRouter names its models "Vendor: Model", so a vendor's models end up
/// together.
fn sort_by_name(models: &mut [granit_types::ModelInfo]) {
    models.sort_by_cached_key(|model| (model.display_name().to_lowercase(), model.id.clone()));
}

fn dedup_model_infos(
    models: impl IntoIterator<Item = granit_types::ModelInfo>,
) -> Vec<granit_types::ModelInfo> {
    let mut seen_ids = HashSet::new();

    models
        .into_iter()
        // Keep the first occurrence of each id across the full unsorted list.
        .filter(|model| seen_ids.insert(model.id.clone()))
        .collect()
}

/// A type-erased stream item from the agent, independent of provider.
#[derive(Clone, Debug, PartialEq)]
pub enum AgentStreamItem {
    /// A chunk of the reply text.
    Text(String),
    /// A chunk of the model's reasoning, never part of the reply text. A
    /// reasoning part starts with an empty one, so a redacted thought (which
    /// streams no text) is still seen; the thought lasts until anything but
    /// reasoning follows ([`ReplyActivity::follow`]).
    Reasoning(String),
    /// The model began writing a tool call: its arguments stream now, and
    /// it starts running later ([`Self::ToolStarted`]).
    ToolCallOpened,
    /// A tool call starts running. `id` is the call's id, which its
    /// [`Self::ToolEnded`] carries too.
    ToolStarted { id: String, call: ToolCallInfo },
    /// A tool call ended, once per call: as soon as it is done, not when
    /// its batch settles. `failed` when the tool failed, was refused or
    /// never ran; `denied` (with `failed`) when the user declined it
    /// ([`approval`]). A call that never started can still end.
    ToolEnded {
        id: String,
        call: ToolCallInfo,
        failed: bool,
        denied: bool,
    },
    /// A delete waits for the user: answer it through the stream's
    /// [`AgentStream::approver`]. The reply goes on once it is answered;
    /// until then the stream's waits are not timed.
    ApprovalRequested(ApprovalRequest),
    /// The run finished; the last item of a successful stream.
    Done(FinishedTurn),
    /// Anything else rig streams that a host has nothing to show for: the
    /// committed tool call, tool-call argument deltas, a model call's
    /// usage. It neither ends a thought nor restarts a thought's clock
    /// ([`ReplyActivity::follow`]).
    Other,
}

/// What a finished run hands back with [`AgentStreamItem::Done`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FinishedTurn {
    /// The messages the run committed, as rig returns them
    /// (`PromptResponse::messages`): the prompt as sent, every assistant
    /// message with its text, reasoning and tool calls, and every tool
    /// result, without the history the run started from. What a host hands
    /// to [`Agent::record_turn`], unmodified.
    pub messages: Vec<Message>,
    /// The tokens the run used, as the provider reported them, and how
    /// full the model's context is now; for the chat's meter
    /// ([`ConversationUsage::record`]).
    pub usage: TurnUsage,
}

/// A type-erased stream over agent responses.
pub struct AgentStream {
    inner:
        std::pin::Pin<Box<dyn futures::Stream<Item = Result<AgentStreamItem, AgentError>> + Send>>,
    /// The run's delete approvals ([`approval`]).
    approvals: std::sync::Arc<approval::Approvals>,
    /// Where the run's hook hands its requests to the stream.
    requests: Option<tokio::sync::mpsc::UnboundedReceiver<ApprovalRequest>>,
    approver: approval::ApproverSlot,
}

impl AgentStream {
    /// Maximum time to wait between successive stream items before giving up.
    /// Chosen to be generous enough for slow tool calls and long inference
    /// turns while still bounding a stuck connection.
    const ITEM_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

    /// A stream that yields `items`, for hosts that replay a canned response
    /// (tests) instead of calling a provider.
    pub fn from_items(items: Vec<Result<AgentStreamItem, AgentError>>) -> Self {
        let (approvals, _) = approval::Approvals::new();
        Self {
            inner: Box::pin(futures::stream::iter(items)),
            approvals,
            requests: None,
            approver: approval::ApproverSlot::default(),
        }
    }

    /// How the host answers the stream's
    /// [`AgentStreamItem::ApprovalRequested`]: taking it is what makes the
    /// run ask, so take it before polling the stream. Without it every
    /// delete is denied, and once every clone of it is dropped so is the
    /// request that waits and any later one. Asking again while it lives
    /// hands out a clone.
    pub fn approver(&mut self) -> Approver {
        self.approver.get(&self.approvals)
    }

    /// Wait for the next item, bounded by [`Self::ITEM_TIMEOUT`] like
    /// [`Self::collect_with`], except while a delete waits for the user's
    /// answer: that wait has no limit, and the bound applies again from the
    /// answer on. `None` once the stream has ended.
    ///
    /// Hosts that hand items to a UI one at a time use this instead of
    /// `collect_with`; it must run on the tokio runtime.
    pub async fn next_item(&mut self) -> Option<Result<AgentStreamItem, AgentError>> {
        use futures::StreamExt;

        loop {
            if self.approvals.waiting() {
                let approvals = self.approvals.clone();
                tokio::select! {
                    item = self.next() => return item,
                    // Answered: the wait goes on with its bound.
                    _ = approvals.answered.notified() => continue,
                }
            }
            return match tokio::time::timeout(Self::ITEM_TIMEOUT, self.next()).await {
                Ok(item) => item,
                Err(_) => Some(Err(AgentError::StreamTimeout(Self::ITEM_TIMEOUT.as_secs()))),
            };
        }
    }

    /// Consume the stream, collecting the full response text.
    /// Calls `on_chunk` for each text chunk received, and `on_tool` for
    /// each tool call's start and end.
    ///
    /// Each wait for the next item is bounded by [`Self::ITEM_TIMEOUT`]; if
    /// the provider produces nothing in that window the stream is aborted
    /// with [`AgentError::StreamTimeout`].
    pub async fn collect_with(
        &mut self,
        mut on_chunk: impl FnMut(&str),
        mut on_tool: impl FnMut(AgentStreamItem),
    ) -> Result<String, AgentError> {
        let mut full_response = String::new();
        loop {
            match self.next_item().await {
                Some(Ok(AgentStreamItem::Text(text))) => {
                    full_response.push_str(&text);
                    on_chunk(&text);
                }
                Some(Ok(item @ AgentStreamItem::ToolStarted { .. }))
                | Some(Ok(item @ AgentStreamItem::ToolEnded { .. })) => {
                    on_tool(item);
                }
                Some(Ok(AgentStreamItem::Done(_))) | None => break,
                Some(Err(e)) => return Err(e),
                // Nobody took the approver, so no request is ever made.
                Some(Ok(
                    AgentStreamItem::Other
                    | AgentStreamItem::ToolCallOpened
                    | AgentStreamItem::Reasoning(_)
                    | AgentStreamItem::ApprovalRequested(_),
                )) => {}
            }
        }
        Ok(full_response)
    }
}

impl futures::Stream for AgentStream {
    type Item = Result<AgentStreamItem, AgentError>;

    /// A request of the run's hook comes first: the run waits for its
    /// answer, so nothing else would come.
    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        use std::task::Poll;

        if let Some(requests) = self.requests.as_mut() {
            match requests.poll_recv(cx) {
                Poll::Ready(Some(request)) => {
                    return Poll::Ready(Some(Ok(AgentStreamItem::ApprovalRequested(request))))
                }
                Poll::Ready(None) => self.requests = None,
                Poll::Pending => {}
            }
        }
        self.inner.as_mut().poll_next(cx)
    }
}

/// The prompt sent for the user's message `msg` with `attached_notes`: the
/// message as it is without attachments; with them, a line telling the
/// model to use them, then `<attached_notes>` holding one
/// `<attached_note>` per note (its `<slug>`, the `<selected_text>` when the
/// user selected some, and its `<content>`), then the message in
/// `<user_request>`. This is the wire format the model sees, and a saved
/// conversation keeps it.
pub fn build_agent_prompt(msg: &str, attached_notes: &[AttachedNote]) -> String {
    if attached_notes.is_empty() {
        return msg.to_string();
    }

    let attachment_size: usize = attached_notes
        .iter()
        .map(|note| {
            note.slug.len() + note.content.len() + note.selected.as_deref().map_or(0, str::len)
        })
        .sum();
    let mut prompt = String::with_capacity(msg.len() + attachment_size + 256);
    prompt.push_str(
        "Use the attached note contexts below for this turn. If the user refers to an attached note or selected text, use these attachments directly.\n\n",
    );
    prompt.push_str("<attached_notes>\n");

    for attached_note in attached_notes {
        prompt.push_str("<attached_note>\n");
        prompt.push_str("<slug>");
        prompt.push_str(&attached_note.slug);
        prompt.push_str("</slug>\n");

        if let Some(selected) = attached_note.selected.as_deref() {
            prompt.push_str("<selected_text>\n");
            prompt.push_str(selected);
            prompt.push_str("\n</selected_text>\n");
        }

        prompt.push_str("<content>\n");
        prompt.push_str(&attached_note.content);
        prompt.push_str("\n</content>\n");
        prompt.push_str("</attached_note>\n");
    }

    prompt.push_str("</attached_notes>\n\n");
    prompt.push_str("<user_request>\n");
    prompt.push_str(msg);
    prompt.push_str("\n</user_request>");

    prompt
}

#[cfg(test)]
mod tests {
    use super::*;
    use granit_types::{
        AgentMode, AttachedNote, ModelInfo, ProviderConfig, ProviderEntry, RagConfig,
        ReasoningEffort, ToolsConfig,
    };

    fn empty_cave() -> SharedCave {
        std::sync::Arc::new(parking_lot::Mutex::new(None))
    }

    fn ollama_config(base_url: Option<&str>) -> AgentConfig {
        AgentConfig {
            providers: vec![ProviderEntry {
                name: None,
                provider: ProviderConfig::Ollama {
                    base_url: base_url.map(String::from),
                },
            }],
            selected_provider: 0,
            selected_model: None,
            mode: AgentMode::default(),
            max_history: 100,
            max_turns: 10,
            system_prompt: None,
            disabled_tools: Vec::new(),
            tool_config: ToolsConfig::default(),
            rag: RagConfig::default(),
            review_edits: true,
            brain_folder: None,
            reasoning: ReasoningEffort::Auto,
            reasoning_migrated: true,
        }
    }

    fn provider_config(entry: ProviderEntry) -> AgentConfig {
        AgentConfig {
            providers: vec![entry],
            selected_provider: 0,
            selected_model: None,
            mode: AgentMode::default(),
            max_history: 100,
            max_turns: 10,
            system_prompt: None,
            disabled_tools: Vec::new(),
            tool_config: ToolsConfig::default(),
            rag: RagConfig::default(),
            review_edits: true,
            brain_folder: None,
            reasoning: ReasoningEffort::Auto,
            reasoning_migrated: true,
        }
    }

    #[tokio::test]
    async fn agent_builds_from_default_config() {
        let config = AgentConfig::default();
        let agent = Agent::from_config(&config, empty_cave(), None);
        assert!(agent.is_ok(), "Agent should build without error");
    }

    #[tokio::test]
    async fn agent_builds_with_custom_base_url() {
        let config = ollama_config(Some("http://192.168.1.10:11434"));
        let agent = Agent::from_config(&config, empty_cave(), None);
        assert!(agent.is_ok(), "Agent should build with a custom base URL");
    }

    #[tokio::test]
    async fn no_providers_returns_error() {
        let config = AgentConfig {
            providers: vec![],
            selected_provider: 0,
            selected_model: None,
            mode: AgentMode::default(),
            max_history: 100,
            max_turns: 10,
            system_prompt: None,
            disabled_tools: Vec::new(),
            tool_config: ToolsConfig::default(),
            rag: RagConfig::default(),
            review_edits: true,
            brain_folder: None,
            reasoning: ReasoningEffort::Auto,
            reasoning_migrated: true,
        };
        let result = Agent::from_config(&config, empty_cave(), None);
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(
            matches!(err, AgentError::Config(ConfigError::NoProviders)),
            "Expected NoProviders, got: {err}"
        );
    }

    #[tokio::test]
    async fn selected_provider_out_of_range_returns_error() {
        let mut config = ollama_config(None);
        config.selected_provider = 5;
        let result = Agent::from_config(&config, empty_cave(), None);
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(
            matches!(
                err,
                AgentError::Config(ConfigError::SelectedOutOfRange {
                    selected: 5,
                    count: 1
                })
            ),
            "Expected SelectedOutOfRange, got: {err}"
        );
    }

    #[tokio::test]
    async fn a_provider_without_a_key_fails_with_its_config_error() {
        let config = provider_config(ProviderEntry {
            name: None,
            provider: ProviderConfig::Anthropic {
                api_key: " ".to_string().into(),
            },
        });
        let Err(err) = Agent::from_config(&config, empty_cave(), None) else {
            panic!("an empty key must not build");
        };
        let AgentError::Config(ConfigError::Provider { number, error }) = &err else {
            panic!("expected the provider's config error, got: {err}");
        };
        assert_eq!(*number, 1);
        assert_eq!(
            **error,
            ConfigError::MissingApiKey {
                provider: "Anthropic"
            }
        );
        assert_eq!(
            err.to_string(),
            "Failed to build agent: Provider 1: Anthropic provider requires an API key"
        );
    }

    #[tokio::test]
    async fn anthropic_builds_with_api_key() {
        let config = provider_config(ProviderEntry {
            name: None,
            provider: ProviderConfig::Anthropic {
                api_key: "test-key-123".to_string().into(),
            },
        });
        let result = Agent::from_config(&config, empty_cave(), None);
        assert!(result.is_ok(), "Agent should build with Anthropic API key");
    }

    #[tokio::test]
    async fn mistral_builds_with_api_key() {
        let config = provider_config(ProviderEntry {
            name: None,
            provider: ProviderConfig::Mistral {
                api_key: "test-key-456".to_string().into(),
            },
        });
        let result = Agent::from_config(&config, empty_cave(), None);
        assert!(result.is_ok(), "Agent should build with Mistral API key");
    }

    #[tokio::test]
    async fn openai_compatible_builds_with_api_key_and_base_url() {
        let config = provider_config(ProviderEntry {
            name: None,
            provider: ProviderConfig::OpenAiCompatible {
                api_key: "test-key-789".to_string().into(),
                base_url: "https://api.openai.com/v1".to_string(),
            },
        });
        let result = Agent::from_config(&config, empty_cave(), None);
        assert!(
            result.is_ok(),
            "Agent should build with OpenAI-compatible config"
        );
    }

    #[test]
    fn anthropic_model_gets_fallback_max_tokens_for_unknown_ids() {
        let client = Anthropic::new("test-key");

        // A model id rig's catalog doesn't know must get the fallback,
        // otherwise every request fails with "`max_tokens` must be set".
        let unknown = anthropic_completion_model(&client, "claude-unknown-9");
        assert_eq!(
            unknown.wire.default_max_tokens,
            Some(ANTHROPIC_FALLBACK_MAX_TOKENS)
        );

        // A model id rig knows keeps rig's own default (128k for opus-4-8),
        // not the fallback.
        let known = anthropic_completion_model(&client, "claude-opus-4-8");
        assert!(unknown.wire.default_max_tokens < known.wire.default_max_tokens);
    }

    /// Send one completion through `model` to a loopback server and return
    /// the request line it received (`POST /api/chat HTTP/1.1`). The server
    /// answers 400, so the call fails without a retry; nothing leaves the
    /// machine.
    fn request_line_of(model: impl FnOnce(&str) -> DynModel<Completion>) -> String {
        answer_once(
            b"HTTP/1.1 400 Bad Request\r\ncontent-length: 2\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{}",
            model,
        )
        .0
    }

    /// Send one completion through `model` to a loopback server that
    /// answers `response` (an error status, so the call fails without a
    /// retry). Returns the request line it received and the call's error.
    fn answer_once(
        response: &'static [u8],
        model: impl FnOnce(&str) -> DynModel<Completion>,
    ) -> (String, String) {
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut head = Vec::new();
            let mut buf = [0u8; 1024];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = socket.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                head.extend_from_slice(&buf[..n]);
            }
            socket.write_all(response).unwrap();
            let head = String::from_utf8_lossy(&head).into_owned();
            head.lines().next().unwrap_or_default().to_string()
        });

        let model = model(&base_url);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let result = runtime.block_on(async {
            tokio::time::timeout(
                std::time::Duration::from_secs(10),
                model.call(rig_core::completion::CompletionRequest::new("hi")),
            )
            .await
        });
        let error = match result {
            Ok(Err(error)) => error.to_string(),
            Ok(Ok(_)) => panic!("the error status fails the call"),
            Err(_) => panic!("the call timed out"),
        };
        (server.join().unwrap(), error)
    }

    #[test]
    fn ollama_sends_to_the_native_chat_route() {
        let line = request_line_of(|base_url| {
            completion_model(
                &ProviderConfig::Ollama {
                    base_url: Some(base_url.to_string()),
                },
                "llama3.2",
            )
        });
        assert_eq!(line, "POST /api/chat HTTP/1.1");
    }

    #[test]
    fn openai_compatible_sends_to_chat_completions() {
        let line = request_line_of(|base_url| {
            completion_model(
                &ProviderConfig::OpenAiCompatible {
                    api_key: "test-key".to_string().into(),
                    base_url: format!("{base_url}/v1"),
                },
                // A model the OpenAI dialect would send to the Responses API.
                "gpt-5.2",
            )
        });
        assert_eq!(line, "POST /v1/chat/completions HTTP/1.1");
    }

    #[test]
    fn openai_sends_to_the_responses_api() {
        let line = request_line_of(|base_url| {
            openai_model(
                OpenAIConfig::new("test-key").with_base_url(format!("{base_url}/v1")),
                ProviderConfig::OpenAi {
                    api_key: granit_types::Secret::default(),
                }
                .default_model(),
            )
        });
        assert_eq!(line, "POST /v1/responses HTTP/1.1");
    }

    #[test]
    fn gemini_sends_to_generate_content() {
        let line = request_line_of(|base_url| {
            gemini_model(
                GeminiConfig::new("test-key").with_base_url(base_url),
                "gemini-4-hydrogen",
            )
        });
        assert_eq!(
            line,
            "POST /v1beta/models/gemini-4-hydrogen:generateContent HTTP/1.1"
        );
    }

    #[test]
    fn openrouter_sends_to_chat_completions() {
        let line = request_line_of(|base_url| {
            openrouter_model(
                openrouter_config("test-key").with_base_url(format!("{base_url}/api/v1")),
                "anthropic/claude-sonnet-5.5",
            )
        });
        assert_eq!(line, "POST /api/v1/chat/completions HTTP/1.1");
        // The dialect's own base URL is OpenRouter's.
        assert_eq!(
            openrouter_config("k").base_url,
            "https://openrouter.ai/api/v1"
        );
    }

    #[test]
    fn a_model_without_tools_fails_with_the_providers_reason() {
        // OpenRouter's answer when no endpoint of a model takes tools.
        let (_, error) = answer_once(
            b"HTTP/1.1 404 Not Found\r\ncontent-length: 75\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{\"error\":{\"message\":\"No endpoints found that support tool use\",\"code\":404}}",
            |base_url| {
                openrouter_model(
                    openrouter_config("test-key").with_base_url(base_url),
                    "some/tool-less-model",
                )
            },
        );
        assert!(
            error.contains("No endpoints found that support tool use"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn the_hosted_providers_build_with_an_api_key() {
        for provider in [
            ProviderConfig::OpenAi {
                api_key: "test-key".to_string().into(),
            },
            ProviderConfig::Gemini {
                api_key: "test-key".to_string().into(),
            },
            ProviderConfig::OpenRouter {
                api_key: "test-key".to_string().into(),
            },
        ] {
            let config = provider_config(ProviderEntry {
                name: None,
                provider: provider.clone(),
            });
            let result = Agent::from_config(&config, empty_cave(), None);
            assert!(result.is_ok(), "{provider:?} builds");

            // Without a key it does not, and says which provider.
            let mut empty = config.clone();
            empty.providers[0]
                .provider
                .set_api_key(granit_types::Secret::default());
            let err = Agent::from_config(&empty, empty_cave(), None).unwrap_err();
            assert!(
                err.to_string().contains(provider.label()),
                "{provider:?}: {err}"
            );
        }
    }

    #[test]
    fn models_sorted_by_name_group_by_vendor() {
        let model = |id: &str, name: Option<&str>| ModelInfo {
            id: id.to_string(),
            name: name.map(String::from),
        };
        let mut models = vec![
            model("openai/gpt-6.2-sol", Some("OpenAI: GPT-6.2 Sol")),
            model(
                "anthropic/claude-sonnet-5.5",
                Some("Anthropic: Claude Sonnet 5.5"),
            ),
            model("zeta/unnamed", None),
            model("openai/gpt-6-luna", Some("openai: GPT-6 Luna")),
            model(
                "anthropic/claude-haiku-5.5",
                Some("Anthropic: Claude Haiku 5.5"),
            ),
        ];
        sort_by_name(&mut models);
        let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "anthropic/claude-haiku-5.5",
                "anthropic/claude-sonnet-5.5",
                "openai/gpt-6-luna",
                "openai/gpt-6.2-sol",
                "zeta/unnamed",
            ]
        );
    }

    #[test]
    fn the_mapper_reports_text_and_each_calls_start_and_one_end() {
        use rig_agent::agent::MultiTurnStreamItem;
        use rig_core::message::{ToolCall, ToolFunction, ToolName, ToolResultContent};
        use rig_core::streaming::{Item, Part, StreamEvent};

        let mut mapper = ItemMapper::default();
        let text = mapper.map(MultiTurnStreamItem::StreamAssistantItem(Item::Event(
            StreamEvent::Text {
                part: Part::new(0),
                text: "Hello".to_string(),
            },
        )));
        assert_eq!(text, AgentStreamItem::Text("Hello".into()));

        let reasoning = mapper.map(MultiTurnStreamItem::StreamAssistantItem(Item::Event(
            StreamEvent::Reasoning {
                part: Part::new(1),
                text: "Hmm".to_string(),
            },
        )));
        assert_eq!(reasoning, AgentStreamItem::Reasoning("Hmm".into()));

        // The model opening a tool-call part is told apart from a text part,
        // and a reasoning part's start is an empty delta.
        let start = |kind| {
            MultiTurnStreamItem::StreamAssistantItem(Item::Event(StreamEvent::Start {
                part: Part::new(2),
                kind,
                name: None,
            }))
        };
        assert_eq!(
            mapper.map(start(rig_core::streaming::PartKind::Reasoning)),
            AgentStreamItem::Reasoning(String::new())
        );
        assert_eq!(
            mapper.map(start(rig_core::streaming::PartKind::ToolCall)),
            AgentStreamItem::ToolCallOpened
        );
        assert_eq!(
            mapper.map(start(rig_core::streaming::PartKind::Text)),
            AgentStreamItem::Other
        );

        let call = |id: &str, name: &str, args| {
            ToolCall::from_wire(id, ToolFunction::new(ToolName::new(name).unwrap(), args))
        };
        let read = call(
            "call-1",
            "read_note",
            serde_json::json!({ "slug": "inbox" }),
        );
        let info = ToolCallInfo {
            name: "read_note".into(),
            param: Some("inbox".into()),
        };

        // The committed call comes first and reports nothing by itself.
        let committed = mapper.map(MultiTurnStreamItem::ToolCall {
            tool_call: read.clone(),
        });
        assert_eq!(committed, AgentStreamItem::Other);
        let started = mapper.map(MultiTurnStreamItem::ToolExecutionStarted {
            tool_call: read.clone(),
        });
        assert_eq!(
            started,
            AgentStreamItem::ToolStarted {
                id: "call-1".into(),
                call: info.clone(),
            }
        );

        // The first live item ends the call; its other items and the
        // committed result do not end it again.
        let ended = AgentStreamItem::ToolEnded {
            id: "call-1".into(),
            call: info.clone(),
            failed: false,
            denied: false,
        };
        let result = read.result(vec![ToolResultContent::text("body")]);
        for (index, expected) in [ended, AgentStreamItem::Other].into_iter().enumerate() {
            let item = mapper.map(MultiTurnStreamItem::ToolResultItem {
                tool_result: result.clone(),
                index,
                count: 2,
            });
            assert_eq!(item, expected);
        }
        let settled = mapper.map(MultiTurnStreamItem::ToolResult {
            tool_result: result,
        });
        assert_eq!(settled, AgentStreamItem::Other);

        // A failed call is told by the result's error flag, not its text.
        let fetch = call(
            "call-2",
            "web_fetch",
            serde_json::json!({ "url": "https://a.b" }),
        );
        mapper.map(MultiTurnStreamItem::ToolExecutionStarted {
            tool_call: fetch.clone(),
        });
        let mut failure = fetch.result(vec![ToolResultContent::text("the tool failed")]);
        failure.is_error = true;
        let failed = mapper.map(MultiTurnStreamItem::ToolResultItem {
            tool_result: failure,
            index: 0,
            count: 1,
        });
        assert!(matches!(
            failed,
            AgentStreamItem::ToolEnded { ref id, failed: true, .. } if id == "call-2"
        ));

        // A call with no live item (an empty array, or one never run) ends
        // with its committed result.
        let empty = call("call-3", "list_tags", serde_json::json!({}));
        mapper.map(MultiTurnStreamItem::ToolCall {
            tool_call: empty.clone(),
        });
        let settled = mapper.map(MultiTurnStreamItem::ToolResult {
            tool_result: empty.result(Vec::new()),
        });
        assert_eq!(
            settled,
            AgentStreamItem::ToolEnded {
                id: "call-3".into(),
                call: ToolCallInfo {
                    name: "list_tags".into(),
                    param: None,
                },
                failed: false,
                denied: false,
            }
        );

        let mut response = rig_agent::agent::PromptResponse::new("Hi", Default::default());
        response.messages = vec![Message::user("Hello"), Message::assistant("Hi")];
        let done = mapper.map(MultiTurnStreamItem::FinalResponse(response.clone()));
        assert_eq!(
            done,
            AgentStreamItem::Done(FinishedTurn {
                messages: response.messages,
                ..FinishedTurn::default()
            })
        );
    }

    #[test]
    fn every_provider_builds_its_completion_model() {
        let providers = [
            ProviderConfig::Ollama { base_url: None },
            ProviderConfig::Anthropic {
                api_key: "test-key".to_string().into(),
            },
            ProviderConfig::OpenAi {
                api_key: "test-key".to_string().into(),
            },
            ProviderConfig::Gemini {
                api_key: "test-key".to_string().into(),
            },
            ProviderConfig::Mistral {
                api_key: "test-key".to_string().into(),
            },
            ProviderConfig::OpenRouter {
                api_key: "test-key".to_string().into(),
            },
            ProviderConfig::OpenAiCompatible {
                api_key: "test-key".to_string().into(),
                base_url: "http://localhost:1234/v1".to_string(),
            },
        ];
        assert_eq!(providers.len(), ProviderConfig::TYPES.len());
        let names: Vec<String> = providers
            .iter()
            .map(|provider| {
                let model = completion_model(provider, provider.default_model());
                assert_eq!(model.id(), Some(provider.default_model()));
                model.name().to_string()
            })
            .collect();
        assert_eq!(
            names,
            [
                "ollama",
                "anthropic",
                "openai",
                // rig's catalog key for Gemini's API.
                "gcp.gemini",
                "mistral",
                "openrouter",
                "openai"
            ]
        );
    }

    #[tokio::test]
    async fn a_canned_stream_yields_its_items_then_ends() {
        let mut stream = AgentStream::from_items(vec![
            Ok(AgentStreamItem::Text("Hel".into())),
            Ok(AgentStreamItem::ToolEnded {
                id: "1".into(),
                call: ToolCallInfo {
                    name: "list_tags".into(),
                    param: None,
                },
                failed: false,
                denied: false,
            }),
            Ok(AgentStreamItem::Text("lo".into())),
            Ok(AgentStreamItem::Done(FinishedTurn::default())),
        ]);
        let mut tools = 0;
        let reply = stream.collect_with(|_| {}, |_| tools += 1).await.unwrap();
        assert_eq!(reply, "Hello");
        assert_eq!(tools, 1);
        assert!(stream.next_item().await.is_none());
    }

    #[tokio::test]
    async fn a_stopped_reply_records_the_prompt_and_the_text_that_arrived() {
        let mut agent = Agent::from_config(&AgentConfig::default(), empty_cave(), None).unwrap();
        agent.record_turn(partial_turn("question", "answ"));
        let (_, history) = agent.snapshot();
        assert_eq!(
            history,
            vec![Message::user("question"), Message::assistant("answ")]
        );
        // A reply stopped before any text arrived records nothing.
        agent.record_turn(partial_turn("again", ""));
        assert_eq!(agent.history_len(), 2);
        agent.clear_history();
        assert_eq!(agent.history_len(), 0);
        assert!(agent.snapshot().1.is_empty());
    }

    /// A turn of `len` messages: the prompt `name`, then tool calls and
    /// results, then the answer.
    fn turn(name: &str, len: usize) -> Vec<Message> {
        let mut messages = vec![Message::user(name)];
        messages.extend((1..len).map(|i| Message::assistant(format!("{name} {i}"))));
        messages
    }

    #[tokio::test]
    async fn the_history_is_trimmed_in_whole_turns() {
        let config = AgentConfig {
            max_history: 6,
            ..AgentConfig::default()
        };
        let mut agent = Agent::from_config(&config, empty_cave(), None).unwrap();

        agent.record_turn(turn("first", 2));
        agent.record_turn(turn("second", 4));
        assert_eq!(agent.history_len(), 6, "exactly at the limit, nothing goes");

        // One message over: the whole first turn goes, not just its prompt.
        agent.record_turn(turn("third", 1));
        assert_eq!(agent.history_len(), 5);
        let (_, history) = agent.snapshot();
        assert_eq!(history[0], Message::user("second"));
        assert_eq!(history[4], Message::user("third"));

        // Over again: the oldest turns go until the history fits.
        agent.record_turn(turn("fourth", 3));
        let (_, history) = agent.snapshot();
        assert_eq!(history.len(), 4);
        assert_eq!(history[0], Message::user("third"));
        assert_eq!(history[1], Message::user("fourth"));

        // A turn longer than the limit is still kept, alone.
        agent.record_turn(turn("long", 9));
        let (_, history) = agent.snapshot();
        assert_eq!(agent.history_len(), 9);
        assert_eq!(history, turn("long", 9));

        // An empty turn changes nothing.
        agent.record_turn(Vec::new());
        assert_eq!(agent.history_len(), 9);
    }

    #[tokio::test]
    async fn a_loaded_history_replaces_the_turns_and_is_trimmed_alike() {
        let config = AgentConfig {
            max_history: 6,
            ..AgentConfig::default()
        };
        let mut agent = Agent::from_config(&config, empty_cave(), None).unwrap();
        agent.record_turn(turn("old", 2));

        agent.load_history(vec![turn("first", 3), turn("second", 2), turn("third", 2)]);
        assert_eq!(
            agent.history_turns(),
            vec![turn("second", 2), turn("third", 2)],
            "the old turn is gone, and the oldest loaded one did not fit"
        );
        assert_eq!(agent.history_len(), 4);
    }

    #[tokio::test]
    async fn a_later_turn_sees_the_tool_calls_and_results_of_an_earlier_one() {
        use rig_agent::test_utils::{MockCompletionModel, MockStreamEvent};
        use rig_core::message::{AssistantContent, UserContent};

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("target.md"), "The secret is 42.\n").unwrap();
        let cave: SharedCave = std::sync::Arc::new(parking_lot::Mutex::new(Some(
            crate::cave::Cave::open(dir.path().to_path_buf()).unwrap(),
        )));
        // The first reply reads the note, then answers; the second answers.
        let model = MockCompletionModel::from_stream_turns([
            vec![
                MockStreamEvent::tool_call(
                    "t1",
                    "read_note",
                    serde_json::json!({"slug": "target"}),
                ),
                MockStreamEvent::final_response_with_default_usage(),
            ],
            vec![
                MockStreamEvent::text("It says 42."),
                MockStreamEvent::final_response_with_default_usage(),
            ],
            vec![
                MockStreamEvent::text("Yes, 42."),
                MockStreamEvent::final_response_with_default_usage(),
            ],
        ]);
        let config = AgentConfig::default();
        let mut agent = Agent::with_model(model.clone(), cave, &config, "You are a test.");

        let (running, history) = agent.snapshot();
        let mut stream = running
            .stream_with_history("What does target say?", history)
            .await
            .unwrap();
        let mut finished = None;
        while let Some(item) = stream.next_item().await {
            if let AgentStreamItem::Done(turn) = item.unwrap() {
                finished = Some(turn);
            }
        }
        let finished = finished.expect("the run finishes");
        // The prompt, the tool call, its result and the answer.
        assert_eq!(finished.messages.len(), 4, "{:?}", finished.messages);
        assert!(matches!(
            &finished.messages[0],
            Message::User { content } if matches!(
                content.first(),
                Some(UserContent::Text(text)) if text.text == "What does target say?"
            )
        ));
        agent.record_turn(finished.messages.clone());

        let (running, history) = agent.snapshot();
        assert_eq!(history, finished.messages, "recorded unmodified");
        let reply = running
            .stream_with_history("Are you sure?", history)
            .await
            .unwrap()
            .collect_with(|_| {}, |_| {})
            .await
            .unwrap();
        assert_eq!(reply, "Yes, 42.");

        // The second message's request carries the first turn's tool call
        // and the note's text from its result.
        let requests = model.requests();
        let sent = &requests.last().unwrap().chat_history;
        let has_call = sent.iter().any(|message| match &**message {
            Message::Assistant(turn) => turn.content.iter().any(|part| {
                matches!(part, AssistantContent::ToolCall(call)
                    if call.function.name.as_str() == "read_note")
            }),
            _ => false,
        });
        let has_result = sent.iter().any(|message| match &**message {
            Message::User { content } => content.iter().any(|part| {
                matches!(part, UserContent::ToolResult(_))
                    && serde_json::to_string(part)
                        .unwrap()
                        .contains("The secret is 42.")
            }),
            _ => false,
        });
        assert!(has_call, "{sent:?}");
        assert!(has_result, "{sent:?}");
    }

    /// One call `name(slug)` with the wire id `id`.
    fn tool_call(id: &str, name: &str, slug: &str) -> rig_core::message::ToolCall {
        use rig_core::message::{ToolCall, ToolFunction, ToolName};
        ToolCall::from_wire(
            id,
            ToolFunction::new(
                ToolName::new(name).unwrap(),
                serde_json::json!({ "slug": slug }),
            ),
        )
    }

    /// The `(name, param)` of every `ToolEnded` that `items` map to.
    fn ends(
        mapper: &mut ItemMapper,
        items: Vec<rig_agent::agent::MultiTurnStreamItem>,
    ) -> Vec<(String, String)> {
        items
            .into_iter()
            .filter_map(|item| match mapper.map(item) {
                AgentStreamItem::ToolEnded { call, .. } => {
                    Some((call.name, call.param.unwrap_or_default()))
                }
                _ => None,
            })
            .collect()
    }

    fn pair(name: &str, slug: &str) -> (String, String) {
        (name.to_string(), slug.to_string())
    }

    #[test]
    fn an_id_reused_in_a_later_turn_still_ends_its_call() {
        use rig_agent::agent::MultiTurnStreamItem as I;
        use rig_core::message::ToolResultContent;

        let mut mapper = ItemMapper::default();
        for (name, slug) in [("read_note", "a"), ("edit_note", "b")] {
            let call = tool_call("call_1", name, slug);
            let result = call.result(vec![ToolResultContent::text("ok")]);
            let turn = vec![
                I::ToolCall {
                    tool_call: call.clone(),
                },
                I::ToolExecutionStarted { tool_call: call },
                I::ToolResultItem {
                    tool_result: result.clone(),
                    index: 0,
                    count: 1,
                },
                I::ToolResult {
                    tool_result: result,
                },
            ];
            assert_eq!(ends(&mut mapper, turn), [pair(name, slug)]);
        }
    }

    #[test]
    fn calls_of_one_batch_sharing_an_id_each_end_once() {
        use rig_agent::agent::MultiTurnStreamItem as I;
        use rig_core::message::ToolResultContent;

        let mut mapper = ItemMapper::default();
        let first = tool_call("dup", "read_note", "a");
        let second = tool_call("dup", "read_note", "b");
        let third = tool_call("dup", "list_tags", "");
        let items = |call: &rig_core::message::ToolCall, content: Vec<ToolResultContent>| {
            call.result(content)
        };
        let first_result = items(&first, vec![ToolResultContent::text("A")]);
        let second_result = items(&second, vec![ToolResultContent::text("B")]);
        // An empty array: no live item, so its committed result ends it.
        let third_result = items(&third, Vec::new());
        let batch = vec![
            I::ToolCall {
                tool_call: first.clone(),
            },
            I::ToolCall {
                tool_call: second.clone(),
            },
            I::ToolCall {
                tool_call: third.clone(),
            },
            I::ToolExecutionStarted { tool_call: first },
            I::ToolExecutionStarted { tool_call: second },
            I::ToolExecutionStarted { tool_call: third },
            I::ToolResultItem {
                tool_result: first_result.clone(),
                index: 0,
                count: 2,
            },
            I::ToolResultItem {
                tool_result: first_result.clone(),
                index: 1,
                count: 2,
            },
            I::ToolResultItem {
                tool_result: second_result.clone(),
                index: 0,
                count: 1,
            },
            I::ToolResult {
                tool_result: first_result,
            },
            I::ToolResult {
                tool_result: second_result,
            },
            I::ToolResult {
                tool_result: third_result,
            },
        ];
        assert_eq!(
            ends(&mut mapper, batch),
            [
                pair("read_note", "a"),
                pair("read_note", "b"),
                pair("list_tags", "")
            ]
        );
    }

    #[tokio::test]
    async fn a_run_reports_each_tool_calls_start_and_end_and_whether_it_failed() {
        use rig_agent::test_utils::{MockCompletionModel, MockStreamEvent};

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("target.md"), "The secret is 42.\n").unwrap();
        let cave: SharedCave = std::sync::Arc::new(parking_lot::Mutex::new(Some(
            crate::cave::Cave::open(dir.path().to_path_buf()).unwrap(),
        )));
        let model = MockCompletionModel::from_stream_turns([
            vec![
                MockStreamEvent::tool_call(
                    "t1",
                    "read_note",
                    serde_json::json!({"slug": "target"}),
                ),
                MockStreamEvent::final_response_with_default_usage(),
            ],
            vec![
                MockStreamEvent::tool_call("t2", "read_note", serde_json::json!({"slug": "ghost"})),
                MockStreamEvent::final_response_with_default_usage(),
            ],
            vec![
                MockStreamEvent::text("Only one exists."),
                MockStreamEvent::final_response_with_default_usage(),
            ],
        ]);
        let config = AgentConfig::default();
        let agent = Agent::with_model(model, cave, &config, "You are a test.");

        let mut stream = agent
            .stream_with_history("Read target and ghost", Vec::new())
            .await
            .unwrap();
        let mut tools = Vec::new();
        while let Some(item) = stream.next_item().await {
            match item.unwrap() {
                AgentStreamItem::ToolStarted { id, call } => {
                    tools.push(format!("start {id} {}", call.param.unwrap()))
                }
                AgentStreamItem::ToolEnded {
                    id, call, failed, ..
                } => tools.push(format!("end {id} {} {failed}", call.param.unwrap())),
                _ => {}
            }
        }
        assert_eq!(
            tools,
            [
                "start t1 target",
                "end t1 target false",
                "start t2 ghost",
                "end t2 ghost true",
            ]
        );
    }

    #[test]
    fn each_reasoning_effort_maps_to_rigs_option_and_caching_is_always_asked() {
        let cached = || {
            GenerationOptions::default()
                .cache(CacheRetention::Short)
                .on_unsupported(OnUnsupported::Ignore)
        };
        // Auto sends no reasoning, but still the cache.
        assert_eq!(generation_options(ReasoningEffort::Auto, true), cached());
        let expected = [
            (ReasoningEffort::Off, Reasoning::Off),
            (ReasoningEffort::Low, Reasoning::Effort(Effort::Low)),
            (ReasoningEffort::Medium, Reasoning::Effort(Effort::Medium)),
            (ReasoningEffort::High, Reasoning::Effort(Effort::High)),
        ];
        for (effort, reasoning) in expected {
            let options = generation_options(effort, true);
            assert_eq!(options.reasoning, Some(reasoning), "{effort:?}");
            assert_eq!(options.cache, Some(CacheRetention::Short), "{effort:?}");
            // A model that cannot honour them still answers.
            assert_eq!(
                options.unsupported_policy(),
                OnUnsupported::Ignore,
                "{effort:?}"
            );
            // Nothing but the reasoning and the cache is set.
            assert_eq!(options, cached().reasoning(reasoning));
            // Without caching, only the reasoning.
            assert_eq!(
                generation_options(effort, false),
                GenerationOptions::default()
                    .reasoning(reasoning)
                    .on_unsupported(OnUnsupported::Ignore)
            );
        }
        assert_eq!(generation_options(ReasoningEffort::Auto, false).cache, None);
    }

    #[test]
    fn every_hosted_provider_asks_for_caching() {
        for provider in [
            ProviderConfig::Anthropic {
                api_key: "k".to_string().into(),
            },
            ProviderConfig::OpenAi {
                api_key: "k".to_string().into(),
            },
            ProviderConfig::Gemini {
                api_key: "k".to_string().into(),
            },
            ProviderConfig::Mistral {
                api_key: "k".to_string().into(),
            },
            ProviderConfig::OpenRouter {
                api_key: "k".to_string().into(),
            },
        ] {
            assert!(caches_prompts(&provider), "{provider:?}");
        }
        assert!(!caches_prompts(&ProviderConfig::Ollama { base_url: None }));
        assert!(!caches_prompts(&ProviderConfig::OpenAiCompatible {
            api_key: "k".to_string().into(),
            base_url: "http://localhost:1234/v1".into(),
        }));
    }

    #[tokio::test]
    async fn rigs_ollama_wire_refuses_a_cache_retention() {
        // Why Ollama is not asked: under the default `Error` policy the
        // option fails the request before anything is sent (nothing listens
        // on port 9 of the loopback address).
        let model = completion_model(
            &ProviderConfig::Ollama {
                base_url: Some("http://127.0.0.1:9".into()),
            },
            "llama3.2",
        );
        let request = rig_core::completion::CompletionRequest::new("hi")
            .options(GenerationOptions::default().cache(CacheRetention::Short));
        let error = model.call(request).await.unwrap_err().to_string();
        assert!(error.contains("no prompt cache retention"), "{error}");
    }

    #[tokio::test]
    async fn every_request_of_a_run_asks_for_the_cache() {
        use rig_agent::test_utils::{MockCompletionModel, MockStreamEvent};

        let model = MockCompletionModel::from_stream_turns([vec![
            MockStreamEvent::text("Hi."),
            MockStreamEvent::final_response_with_default_usage(),
        ]]);
        // The default effort is Medium, sent beside the cache.
        let config = AgentConfig::default();
        assert_eq!(config.reasoning, ReasoningEffort::Medium);
        let agent = Agent::with_model(model.clone(), empty_cave(), &config, "You are a test.");
        agent
            .stream_with_history("Hello", Vec::new())
            .await
            .unwrap()
            .collect_with(|_| {}, |_| {})
            .await
            .unwrap();
        let requests = model.requests();
        assert_eq!(requests[0].options.cache, Some(CacheRetention::Short));
        assert_eq!(
            requests[0].options.reasoning,
            Some(Reasoning::Effort(Effort::Medium))
        );
    }

    /// Send `request` through `model` to a loopback server that answers
    /// 400, and return the JSON body it received.
    fn request_body_of(
        request: rig_core::completion::CompletionRequest,
        model: impl FnOnce(&str) -> DynModel<Completion>,
    ) -> serde_json::Value {
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut received = Vec::new();
            let mut buf = [0u8; 4096];
            let body_start = loop {
                let n = socket.read(&mut buf).unwrap();
                assert!(n > 0, "the request ends before its body");
                received.extend_from_slice(&buf[..n]);
                if let Some(at) = received.windows(4).position(|w| w == b"\r\n\r\n") {
                    break at + 4;
                }
            };
            let head = String::from_utf8_lossy(&received[..body_start]).to_lowercase();
            let length: usize = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .map(|value| value.trim().parse().unwrap())
                .expect("a content-length");
            while received.len() < body_start + length {
                let n = socket.read(&mut buf).unwrap();
                assert!(n > 0, "the body is cut short");
                received.extend_from_slice(&buf[..n]);
            }
            socket
                .write_all(b"HTTP/1.1 400 Bad Request\r\ncontent-length: 2\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{}")
                .unwrap();
            serde_json::from_slice(&received[body_start..body_start + length]).unwrap()
        });

        let model = model(&base_url);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let result = runtime.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(10), model.call(request)).await
        });
        assert!(
            matches!(result, Ok(Err(_))),
            "the error status fails the call"
        );
        server.join().unwrap()
    }

    #[test]
    fn an_anthropic_request_carries_a_cache_breakpoint() {
        let anthropic = |base_url: &str| -> DynModel<Completion> {
            let client = anthropic::AnthropicConfig::new("test-key")
                .with_base_url(base_url)
                .client();
            anthropic_completion_model(&client, "claude-sonnet-5-5").into()
        };
        let request = |options| rig_core::completion::CompletionRequest::new("hi").options(options);

        let body = request_body_of(
            request(generation_options(ReasoningEffort::Auto, true)),
            anthropic,
        );
        assert_eq!(
            body.get("cache_control"),
            Some(&serde_json::json!({"type": "ephemeral"})),
            "{body}"
        );

        // Without the option, no breakpoint.
        let body = request_body_of(
            request(generation_options(ReasoningEffort::Auto, false)),
            anthropic,
        );
        assert!(!body.to_string().contains("cache_control"), "{body}");
    }

    #[test]
    fn a_request_carries_only_the_reasoning_its_model_takes() {
        let ollama = |base: &str| ProviderConfig::Ollama {
            base_url: Some(base.to_string()),
        };
        let compatible = |base: &str| ProviderConfig::OpenAiCompatible {
            api_key: "k".to_string().into(),
            base_url: format!("{base}/v1"),
        };
        use reasoning::ModelReasoning;
        let medium = ReasoningEffort::Medium;
        // The body a request at `effort` sends to `name`, as the agent
        // builds it from the model's facts.
        let body = |effort,
                    name: &str,
                    provider: &dyn Fn(&str) -> ProviderConfig,
                    probed: Option<&ModelReasoning>| {
            let local = provider("http://127.0.0.1:9");
            let sent = reasoning::ModelReasoning::of(&local, name, probed).sent(effort);
            let mut request = rig_core::completion::CompletionRequest::new("hi")
                .options(options_with(sent.reasoning, false));
            if sent.think {
                request = request.additional_params(reasoning::ollama_think());
            }
            request_body_of(request, |base| completion_model(&provider(base), name))
        };
        let think =
            |effort, name: &str, probed| body(effort, name, &ollama, probed).get("think").cloned();
        // Rig lists llama3.2 as not reasoning; an unlisted model the daemon
        // was not (yet) asked about is unknown: neither gets `think`.
        assert_eq!(think(medium, "llama3.2", None), None);
        assert_eq!(think(medium, "my-model:7b", None), None);
        assert_eq!(think(ReasoningEffort::Off, "my-model:7b", None), None);
        // One the daemon says thinks takes a boolean.
        let thinking = Some(&ModelReasoning::OllamaThinking);
        assert_eq!(
            think(medium, "qwen3:8b", thinking),
            Some(serde_json::json!(true))
        );
        assert_eq!(
            think(ReasoningEffort::Off, "qwen3:8b", thinking),
            Some(serde_json::json!(false))
        );
        // gpt-oss takes its levels as rig maps them.
        assert_eq!(
            think(medium, "gpt-oss:20b", None),
            Some(serde_json::json!("medium"))
        );
        // An OpenAI-compatible endpoint's unlisted model gets nothing.
        let sent = body(medium, "my-model", &compatible, None);
        assert!(sent.get("reasoning_effort").is_none(), "{sent}");
    }

    #[tokio::test]
    async fn the_raw_think_field_reaches_every_request_of_a_run() {
        use rig_agent::test_utils::{MockCompletionModel, MockStreamEvent};

        let model = MockCompletionModel::from_stream_turns([vec![
            MockStreamEvent::text("Hi."),
            MockStreamEvent::final_response_with_default_usage(),
        ]]);
        let config = AgentConfig::default();
        let inner = configure_agent(
            model.clone().into(),
            tools::build_toolset(empty_cave(), &config, None),
            None,
            "You are a test.",
            None,
            generation_options(ReasoningEffort::Auto, false),
            Some(reasoning::ollama_think()),
        );
        let agent = Agent::with_inner(inner, empty_cave(), &config, None);
        agent
            .stream_with_history("Hello", Vec::new())
            .await
            .unwrap()
            .collect_with(|_| {}, |_| {})
            .await
            .unwrap();
        let requests = model.requests();
        assert_eq!(
            requests[0].additional_params,
            Some(reasoning::ollama_think())
        );
        assert_eq!(requests[0].options.reasoning, None);
    }

    #[test]
    fn the_context_window_comes_from_rigs_catalog() {
        let window = |provider: ProviderConfig, model: &str| {
            context_window(&completion_model(&provider, model))
        };
        let anthropic = || ProviderConfig::Anthropic {
            api_key: "k".to_string().into(),
        };
        let known = window(anthropic(), "claude-sonnet-5-5");
        assert!(known.is_some_and(|tokens| tokens >= 100_000), "{known:?}");
        assert_eq!(window(anthropic(), "claude-unknown-9"), None);
        assert_eq!(
            window(ProviderConfig::Ollama { base_url: None }, "my-local-model"),
            None
        );
    }

    #[tokio::test]
    async fn a_finished_run_reports_its_usage_and_the_last_calls_context() {
        use rig_agent::test_utils::{MockCompletionModel, MockStreamEvent};
        use rig_core::completion::Usage;

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("target.md"), "The secret is 42.\n").unwrap();
        let cave: SharedCave = std::sync::Arc::new(parking_lot::Mutex::new(Some(
            crate::cave::Cave::open(dir.path().to_path_buf()).unwrap(),
        )));
        // Two model calls: a tool call, then the answer over a context that
        // grew by the tool's result, partly read from the cache.
        let model = MockCompletionModel::from_stream_turns([
            vec![
                MockStreamEvent::tool_call(
                    "t1",
                    "read_note",
                    serde_json::json!({"slug": "target"}),
                ),
                MockStreamEvent::final_response(
                    Usage::new()
                        .input_tokens(1_000)
                        .output_tokens(50)
                        .total_tokens(1_050)
                        .reasoning_tokens(20),
                ),
            ],
            vec![
                MockStreamEvent::text("It says 42."),
                MockStreamEvent::final_response(
                    Usage::new()
                        .input_tokens(1_200)
                        .output_tokens(10)
                        .total_tokens(1_210)
                        .cached_input_tokens(1_000),
                ),
            ],
        ]);
        let agent = Agent::with_model(model, cave, &AgentConfig::default(), "You are a test.");

        let mut stream = agent
            .stream_with_history("What does target say?", Vec::new())
            .await
            .unwrap();
        let mut finished = None;
        while let Some(item) = stream.next_item().await {
            if let AgentStreamItem::Done(turn) = item.unwrap() {
                finished = Some(turn);
            }
        }
        let usage = finished.expect("the run finishes").usage;
        assert_eq!(
            usage.tokens,
            TokenCounts {
                input: Some(2_200),
                cached: Some(1_000),
                output: Some(60),
                reasoning: Some(20),
            }
        );
        assert_eq!(usage.context, Some(1_200), "the last call's input");
        // rig's mock is no catalog model.
        assert_eq!(usage.context_window, None);
    }

    #[test]
    fn a_context_overflow_is_told_apart_from_other_failures() {
        use rig_agent::run::PromptError;
        use rig_core::error::ProviderError;

        // Anthropic's words for it.
        let overflow = PromptError::Provider(ProviderError::from_provider_body(
            r#"{"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 214000 tokens > 200000 maximum"}}"#,
        ));
        let error = AgentError::from(overflow);
        assert!(matches!(error, AgentError::ContextOverflow(_)), "{error:?}");
        let message = error.to_string();
        assert!(message.contains("too long"), "{message}");
        assert!(message.contains("new conversation"), "{message}");
        assert!(
            !message.contains("214000"),
            "not the provider's text: {message}"
        );

        // A relayed report says so too.
        let relayed = PromptError::Report(
            rig_core::error::ErrorReport::new(rig_core::error::ErrorKind::ProviderResponse, "x")
                .with_code("context_length_exceeded"),
        );
        assert!(matches!(
            AgentError::from(relayed),
            AgentError::ContextOverflow(_)
        ));

        // Anything else keeps rig's message.
        let other = PromptError::Provider(ProviderError::from_provider_body(
            r#"{"error":{"message":"No endpoints found that support tool use"}}"#,
        ));
        let error = AgentError::from(other);
        assert!(matches!(error, AgentError::Stream(_)), "{error:?}");
        assert!(error.to_string().contains("support tool use"), "{error}");
    }

    #[tokio::test]
    async fn an_overflowing_request_fails_the_stream_with_the_overflow() {
        use futures::StreamExt;

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut socket, _) = listener.accept().unwrap();
            let mut buf = [0u8; 65536];
            let _ = socket.read(&mut buf).unwrap();
            let body = r#"{"error":{"message":"This model's maximum context length is 8192 tokens.","type":"invalid_request_error","code":"context_length_exceeded"}}"#;
            let response = format!(
                "HTTP/1.1 400 Bad Request\r\ncontent-length: {}\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).unwrap();
        });
        let model = openai_compatible_client("test-key", &base_url).chat("some-model");
        let agent = Agent::with_model(model, empty_cave(), &AgentConfig::default(), "Test.");
        let mut stream = agent
            .stream_with_history("Hello", Vec::new())
            .await
            .unwrap();
        let mut failure = None;
        while let Some(item) = stream.next().await {
            if let Err(error) = item {
                failure = Some(error);
                break;
            }
        }
        server.join().unwrap();
        let failure = failure.expect("the stream fails");
        assert!(
            matches!(failure, AgentError::ContextOverflow(_)),
            "{failure:?}"
        );
    }

    #[tokio::test]
    async fn a_run_streams_its_reasoning_apart_from_the_text_and_sends_the_effort() {
        use rig_agent::test_utils::{MockCompletionModel, MockStreamEvent};

        let model = MockCompletionModel::from_stream_turns([vec![
            MockStreamEvent::reasoning_delta("Let me "),
            MockStreamEvent::reasoning_delta("think."),
            MockStreamEvent::text("The answer."),
            MockStreamEvent::final_response_with_default_usage(),
        ]]);
        let config = AgentConfig {
            reasoning: ReasoningEffort::High,
            ..AgentConfig::default()
        };
        let inner = configure_agent(
            model.clone().into(),
            tools::build_toolset(empty_cave(), &config, None),
            None,
            "You are a test.",
            None,
            generation_options(config.reasoning, true),
            None,
        );
        let agent = Agent::with_inner(inner, empty_cave(), &config, None);

        let mut stream = agent
            .stream_with_history("Think hard", Vec::new())
            .await
            .unwrap();
        let mut reasoning = String::new();
        let mut text = String::new();
        let mut started = 0;
        while let Some(item) = stream.next_item().await {
            match item.unwrap() {
                AgentStreamItem::Reasoning(delta) => {
                    if delta.is_empty() {
                        started += 1;
                    }
                    reasoning.push_str(&delta);
                }
                AgentStreamItem::Text(delta) => text.push_str(&delta),
                _ => {}
            }
        }
        assert_eq!(reasoning, "Let me think.");
        assert_eq!(text, "The answer.");
        assert_eq!(started, 1, "the reasoning part's start");

        let requests = model.requests();
        assert_eq!(
            requests[0].options.reasoning,
            Some(Reasoning::Effort(Effort::High))
        );
    }

    #[test]
    fn dedup_model_infos_keeps_first_model_per_id() {
        let models = vec![
            ModelInfo {
                id: "alpha".to_string(),
                name: Some("Alpha".to_string()),
            },
            ModelInfo {
                id: "beta".to_string(),
                name: Some("Beta".to_string()),
            },
            ModelInfo {
                id: "alpha".to_string(),
                name: Some("Alpha Duplicate".to_string()),
            },
        ];

        let deduped = dedup_model_infos(models);

        assert_eq!(
            deduped,
            vec![
                ModelInfo {
                    id: "alpha".to_string(),
                    name: Some("Alpha".to_string()),
                },
                ModelInfo {
                    id: "beta".to_string(),
                    name: Some("Beta".to_string()),
                },
            ]
        );
    }

    /// The chat's list leaves out what cannot chat, but never the model in
    /// use, and is still deduplicated (and sorted for OpenRouter).
    #[test]
    fn chat_models_drop_non_chat_models_but_keep_the_selected_one() {
        let listed = || {
            [
                "gpt-6.2-sol",
                "text-embedding-3-small",
                "whisper-1",
                "gpt-6.2-sol",
            ]
            .map(rig_core::model::ModelInfo::from_id)
        };
        let openai = ProviderConfig::OpenAi {
            api_key: "key".to_string().into(),
        };
        let ids = |models: Vec<ModelInfo>| -> Vec<String> {
            models.into_iter().map(|model| model.id).collect()
        };
        assert_eq!(ids(chat_models(&openai, listed(), None)), ["gpt-6.2-sol"]);
        assert_eq!(
            ids(chat_models(&openai, listed(), Some("whisper-1"))),
            ["gpt-6.2-sol", "whisper-1"],
            "the selected model stays, in the provider's order"
        );
        assert_eq!(
            ids(chat_models(&openai, listed(), Some("gone"))),
            ["gpt-6.2-sol"],
            "a selected model the provider does not list is not made up"
        );

        let openrouter = ProviderConfig::OpenRouter {
            api_key: "key".to_string().into(),
        };
        let listed = [
            rig_core::model::ModelInfo::new("openai/gpt-6.2-sol", "OpenAI: GPT-6.2 Sol"),
            rig_core::model::ModelInfo::new("openai/gpt-5-image", "OpenAI: GPT-5 Image"),
            rig_core::model::ModelInfo::new(
                "anthropic/claude-sonnet-5.5",
                "Anthropic: Claude Sonnet 5.5",
            ),
        ];
        assert_eq!(
            ids(chat_models(&openrouter, listed, None)),
            [
                "anthropic/claude-sonnet-5.5",
                "openai/gpt-5-image",
                "openai/gpt-6.2-sol"
            ],
            "OpenRouter's models are sorted by name, and none is filtered by its id"
        );
    }

    #[test]
    fn test_build_agent_prompt_without_attachment() {
        let prompt = build_agent_prompt("Summarize this", &[]);

        assert_eq!(prompt, "Summarize this");
    }

    #[test]
    fn test_build_agent_prompt_with_attachments_and_selection() {
        let prompt = build_agent_prompt(
            "Summarize this",
            &[
                AttachedNote {
                    slug: "daily-note".into(),
                    content: "# Heading\n\nBody".into(),
                    selected: Some("Heading".into()),
                },
                AttachedNote {
                    slug: "shopping".into(),
                    content: "Milk\nEggs".into(),
                    selected: None,
                },
            ],
        );

        assert!(prompt.contains("Use the attached note contexts below for this turn"));
        assert!(prompt.contains("<attached_notes>"));
        assert!(prompt.contains("<slug>daily-note</slug>"));
        assert!(prompt.contains("<slug>shopping</slug>"));
        assert!(prompt.contains("<selected_text>\nHeading\n</selected_text>"));
        assert!(prompt.contains("<content>\n# Heading\n\nBody\n</content>"));
        assert!(prompt.contains("<content>\nMilk\nEggs\n</content>"));
        assert!(prompt.contains("<user_request>\nSummarize this\n</user_request>"));
    }
}
