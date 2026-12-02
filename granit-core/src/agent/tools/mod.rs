//! The agent's tools: the catalogue ([`tool_info_list`]), which of them a
//! config enables (`enabled_tool_names`) and the `ToolServer` that
//! registers exactly those (`build_toolset`).
//!
//! Each tool is a struct implementing rig's `Tool` in the module of its
//! area: notes read (`reading`), listed and searched (`navigation`),
//! written (`writing`), moved and deleted (`organization`), todos
//! (`todos`), skills and agent docs (`skills`), the RAG index (`semantic`)
//! and the web (`web`). A cave tool holds the `SharedCave` and does its
//! work in one closure through `on_cave`, off the async runtime; one that
//! writes notes at once also holds an `IndexUpdates` and tells the RAG
//! index after the cave lock is released. Every tool hands its errors to
//! the model through `model_error`.
//!
//! The list of tools exists once: `enabled_tool_names` is both the system
//! prompt's list and what `build_toolset` registers, so the two cannot
//! disagree. The exceptions: `web_search` backed by the provider's own
//! search, which the provider runs (`Agent::from_config_probed` adds it), so
//! no tool of that name is registered here; and `web_fetch` or the Brave
//! `web_search` when their HTTP client cannot be built (logged).

mod navigation;
mod organization;
mod reading;
mod semantic;
mod skills;
#[cfg(test)]
mod tests;
mod todos;
mod web;
mod writing;

use crate::agent::vectordb::CaveVectorIndex;
use crate::cave::{Cave, CaveError, ReviewPolicy};
use crate::state::{with_shared_cave, SharedCave};
use granit_types::{AgentConfig, AgentMode};
use navigation::{
    ListBrokenLinksTool, ListFoldersTool, ListNotesTool, ListTagsTool, ListTemplatesTool,
    SearchContentTool,
};
use organization::{
    CreateFolderTool, DeleteFolderTool, DeleteNoteTool, MoveFolderTool, MoveNoteTool,
};
use reading::ReadNoteTool;
use rig_agent::tool::server::ToolServer;
use semantic::SemanticSearchTool;
use skills::{ReadAgentDocTool, UseSkillTool, WriteAgentDocTool};
use todos::{ListTodosTool, ToggleTodoTool};
use web::{WebFetchTool, WebSearchTool};
use writing::{AppendNoteTool, CreateNoteTool, EditNoteTool, OpenDailyNoteTool, UpdateNoteTool};

use rig_core::tool::ToolExecutionError;

/// Runs `f` on the open cave ([`with_shared_cave`]: lock, scan if not yet
/// scanned, run) on tokio's blocking pool, so that neither the file work
/// nor the wait for the cave lock holds a runtime thread.
///
/// Every cave tool goes through it, the index lookups too (`list_tags`,
/// `list_broken_links`, `use_skill`, …): none stays inline, since even a
/// lookup takes the cave lock, which a scan or a folder walk elsewhere can
/// hold for long, and the first call on a cave scans it. Lock order inside
/// `f` is the usual one, cave then pending edits; no lock is held across an
/// `.await`. When the run is cancelled while `f` runs, `f` finishes and its
/// result is dropped.
pub(super) async fn on_cave<F, T>(cave: &SharedCave, f: F) -> Result<T, CaveError>
where
    F: FnOnce(&mut Cave) -> Result<T, CaveError> + Send + 'static,
    T: Send + 'static,
{
    let cave = cave.clone();
    tokio::task::spawn_blocking(move || with_shared_cave(&cave, f)).await?
}

/// The error of a failed tool call as the model sees it: the `Display` of
/// the tool's own error, so the model learns why the call failed ("Note not
/// found: …", "Text to replace not found in note") and can correct itself.
///
/// rig's default `Tool::map_error` (`ToolExecutionError::from_error`) shows
/// the model only "the tool failed". Every tool opts in by overriding it:
///
/// ```ignore
/// fn map_error(&self, error: Self::Error) -> ToolExecutionError {
///     model_error(error)
/// }
/// ```
///
/// The result is still a failure for rig (`ToolResult::failed`), so the
/// tool result in the run's history has `is_error` set. The error itself is
/// kept as the source for the host. A tool error's `Display` must therefore
/// hold nothing the model must not see (API keys, request headers).
pub(crate) fn model_error<E>(error: E) -> ToolExecutionError
where
    E: std::error::Error + Send + Sync + 'static,
{
    ToolExecutionError::other(error.to_string()).with_source(error)
}

/// Keeps the note-context index ([`CaveVectorIndex`]) current for the notes
/// a tool writes to disk at once. The app's `cave_ops` does the same for the
/// UI's writes; an agent tool writes through the `Cave` directly, so it
/// tells the index itself, once it has released the cave lock. A staged
/// body is not written, so it is not indexed: keeping it saves the note
/// through `cave_ops`, which updates the index then.
///
/// Updates are the index's debounced ones (`schedule_note_update`),
/// removals run at once. Without an index (RAG off, or not built yet) every
/// call does nothing; the mtime-based rebuild on the next cave open catches
/// up on what was missed.
#[derive(Clone, Default)]
pub(crate) struct IndexUpdates(Option<CaveVectorIndex>);

impl IndexUpdates {
    fn new(index: Option<CaveVectorIndex>) -> Self {
        Self(index)
    }

    /// Re-embed the notes `slugs`, created or changed on disk.
    pub(crate) fn changed<I, S>(&self, slugs: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        if let Some(index) = &self.0 {
            for slug in slugs {
                index.schedule_note_update(slug.into());
            }
        }
    }

    /// Drop the notes `slugs`, deleted or renamed away.
    pub(crate) fn removed<I, S>(&self, slugs: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        if let Some(index) = &self.0 {
            for slug in slugs {
                index.schedule_note_removal(slug.into());
            }
        }
    }
}

/// Static metadata about each tool, for the settings UI.
struct ToolMeta {
    name: &'static str,
    description: &'static str,
}

/// The complete catalogue of tool metadata. Order is stable.
const TOOL_CATALOGUE: &[ToolMeta] = &[
    ToolMeta {
        name: "read_note",
        description: "Read a note (or the active one), in parts if long: body, tags, dates, headings and backlinks",
    },
    ToolMeta {
        name: "list_notes",
        description: "List or find notes by name, folder or tag, by name or most recently modified",
    },
    ToolMeta {
        name: "create_note",
        description: "Create a new markdown note in the cave, with optional tags and favorite",
    },
    ToolMeta {
        name: "update_note",
        description: "Replace the body of a note, or set its tags, favorite, icon or presentation",
    },
    ToolMeta {
        name: "edit_note",
        description: "Find and replace text within a note's body",
    },
    ToolMeta {
        name: "append_note",
        description: "Add text at the end of a note's body",
    },
    ToolMeta {
        name: "delete_note",
        description: "Delete a note from the cave",
    },
    ToolMeta {
        name: "move_note",
        description: "Rename a note, move it to another folder, or both",
    },
    ToolMeta {
        name: "create_folder",
        description: "Create a new folder in the cave",
    },
    ToolMeta {
        name: "move_folder",
        description: "Rename a folder, move it under another parent, or both",
    },
    ToolMeta {
        name: "delete_folder",
        description: "Delete a folder and all its notes",
    },
    ToolMeta {
        name: "open_daily_note",
        description: "Open or create a daily note (today or a given date)",
    },
    ToolMeta {
        name: "list_folders",
        description: "List all folders in the cave",
    },
    ToolMeta {
        name: "search_content",
        description: "Search inside note bodies (full-text), at most 50 notes by default",
    },
    ToolMeta {
        name: "semantic_search",
        description: "Find notes semantically related to a query (requires embeddings/RAG enabled)",
    },
    ToolMeta {
        name: "list_templates",
        description: "List the note templates available in the cave",
    },
    ToolMeta {
        name: "list_tags",
        description: "List all note tags with the number of notes carrying each tag",
    },
    ToolMeta {
        name: "list_broken_links",
        description: "List wiki-links that point to no note and no heading anchor, with the notes containing them",
    },
    ToolMeta {
        name: "list_todos",
        description: "List todo checkboxes from notes, with optional filtering",
    },
    ToolMeta {
        name: "toggle_todo",
        description: "Toggle the completion status of a todo checkbox in a note",
    },
    ToolMeta {
        name: "use_skill",
        description: "Load the full instructions of a skill by name",
    },
    ToolMeta {
        name: "read_agent_doc",
        description: "Read one of the agent's skills or tasks (description + body)",
    },
    ToolMeta {
        name: "write_agent_doc",
        description: "Create or update one of the agent's skills or tasks",
    },
    ToolMeta {
        name: "web_fetch",
        description: "Fetch a webpage and return its content as markdown",
    },
    ToolMeta {
        name: "web_search",
        description: "Search the web: Brave Search with a key, else the provider's own search",
    },
];

/// Which search backs the agent's `web_search` ([`web_search_backend`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebSearchSource {
    /// Granit's Brave Search tool, with the configured key.
    Brave,
    /// The selected provider's own search, which the provider runs (and
    /// bills) itself: Anthropic's and OpenAI's ([`super::hosted_web_search`]).
    Provider,
}

/// The search `web_search` uses for `config`, whether or not the tool is
/// switched off: a Brave key set → [`WebSearchSource::Brave`]; no key,
/// `provider_search` on and a selected provider with a search of its own →
/// [`WebSearchSource::Provider`]; otherwise `None`. The provider's search
/// is opt-in, since the provider bills every search and some models or
/// organisations refuse it.
pub fn web_search_backend(config: &AgentConfig) -> Option<WebSearchSource> {
    let has_brave_key = config
        .tool_config
        .web_search
        .api_key
        .as_ref()
        .is_some_and(|key| !key.is_empty());
    if has_brave_key {
        return Some(WebSearchSource::Brave);
    }
    if !config.tool_config.web_search.provider_search {
        return None;
    }
    selected_provider_searches(config).then_some(WebSearchSource::Provider)
}

/// Whether the selected provider has a web search of its own
/// ([`super::hosted_web_search`]), whether or not it is switched on.
pub(crate) fn selected_provider_searches(config: &AgentConfig) -> bool {
    config
        .providers
        .get(config.selected_provider)
        .is_some_and(|entry| super::hosted_web_search(&entry.provider).is_some())
}

/// The search the agent gets: [`web_search_backend`], unless `web_search`
/// is in `disabled_tools`, which switches either off. Both are read-only, so
/// Ask mode has it too.
pub(crate) fn web_search_source(config: &AgentConfig) -> Option<WebSearchSource> {
    if config.disabled_tools.iter().any(|d| d == "web_search") {
        return None;
    }
    web_search_backend(config)
}

/// Return metadata for all known tools (for the settings UI).
pub fn tool_info_list() -> Vec<granit_types::ToolInfo> {
    TOOL_CATALOGUE
        .iter()
        .map(|e| granit_types::ToolInfo {
            name: e.name.to_string(),
            description: e.description.to_string(),
        })
        .collect()
}

/// Tools that modify the cave. Excluded in Ask mode.
const MUTATING_TOOLS: &[&str] = &[
    "create_note",
    "update_note",
    "edit_note",
    "append_note",
    "delete_note",
    "move_note",
    "create_folder",
    "move_folder",
    "delete_folder",
    "open_daily_note",
    "toggle_todo",
    "write_agent_doc",
];

/// Names of the tools the agent has for `config`: the catalogue minus
/// disabled tools, minus mutating tools in Ask mode, minus tools whose
/// availability requirement is unmet (`semantic_search` needs the vector
/// index, `web_search` a Brave API key or a provider that searches itself,
/// [`web_search_backend`]). [`build_toolset`] registers exactly these, and
/// the system prompt's `tools` variable lists them, `web_search` whichever
/// search backs it.
pub(crate) fn enabled_tool_names(config: &AgentConfig, has_vector_index: bool) -> Vec<String> {
    let ask_mode = config.mode == AgentMode::Ask;
    let has_web_search = web_search_backend(config).is_some();
    TOOL_CATALOGUE
        .iter()
        .map(|meta| meta.name)
        .filter(|name| {
            let available = match *name {
                "semantic_search" => has_vector_index,
                "web_search" => has_web_search,
                _ => true,
            };
            available
                && !config.disabled_tools.iter().any(|d| d == name)
                && !(ask_mode && MUTATING_TOOLS.contains(name))
        })
        .map(str::to_string)
        .collect()
}

/// The tools of [`enabled_tool_names`] for `config`, registered on one
/// `ToolServer`: the agent's toolset.
///
/// `vector_index` powers `semantic_search` (enabled only with one) and
/// keeps the note-context index current for the tools that write notes at
/// once (`IndexUpdates`). The body-editing tools stage their change for
/// the user's review per `config` (`ReviewPolicy`). A web tool whose HTTP
/// client cannot be built (TLS or proxy misconfiguration) is left out with
/// a warning instead of failing the whole agent.
pub(crate) fn build_toolset(
    cave: SharedCave,
    config: &AgentConfig,
    vector_index: Option<&CaveVectorIndex>,
) -> ToolServer {
    let index = IndexUpdates::new(vector_index.cloned());
    let review = ReviewPolicy::from_config(config);
    let mut server = ToolServer::new();
    for name in enabled_tool_names(config, vector_index.is_some()) {
        let cave = cave.clone();
        let index = index.clone();
        server = match name.as_str() {
            "read_note" => server.tool(ReadNoteTool { cave }),
            "list_notes" => server.tool(ListNotesTool { cave }),
            "create_note" => server.tool(CreateNoteTool { cave, index }),
            "update_note" => server.tool(UpdateNoteTool {
                cave,
                review: review.clone(),
                index,
            }),
            "edit_note" => server.tool(EditNoteTool {
                cave,
                review: review.clone(),
                index,
            }),
            "append_note" => server.tool(AppendNoteTool {
                cave,
                review: review.clone(),
                index,
            }),
            "delete_note" => server.tool(DeleteNoteTool { cave, index }),
            "move_note" => server.tool(MoveNoteTool { cave, index }),
            "create_folder" => server.tool(CreateFolderTool { cave }),
            "move_folder" => server.tool(MoveFolderTool { cave }),
            "delete_folder" => server.tool(DeleteFolderTool { cave, index }),
            "open_daily_note" => server.tool(OpenDailyNoteTool { cave, index }),
            "list_folders" => server.tool(ListFoldersTool { cave }),
            "search_content" => server.tool(SearchContentTool { cave }),
            "list_templates" => server.tool(ListTemplatesTool { cave }),
            "list_tags" => server.tool(ListTagsTool { cave }),
            "list_broken_links" => server.tool(ListBrokenLinksTool { cave }),
            "list_todos" => server.tool(ListTodosTool { cave }),
            "toggle_todo" => server.tool(ToggleTodoTool { cave, index }),
            "use_skill" => server.tool(UseSkillTool { cave }),
            "read_agent_doc" => server.tool(ReadAgentDocTool { cave }),
            "write_agent_doc" => server.tool(WriteAgentDocTool { cave }),
            // Enabled only with an index.
            "semantic_search" => match vector_index {
                Some(index) => server.tool(SemanticSearchTool {
                    index: index.clone(),
                    default_top_n: config.rag.top_n,
                }),
                None => server,
            },
            "web_fetch" => match WebFetchTool::new(&config.tool_config.web_fetch) {
                Ok(tool) => server.tool(tool),
                Err(e) => {
                    log::warn!("web_fetch unavailable: failed to build HTTP client: {e}");
                    server
                }
            },
            // Brave's search runs here; the provider's own search is added
            // to the agent instead (`Agent::from_config_probed`), since the
            // provider runs it.
            "web_search" if web_search_source(config) == Some(WebSearchSource::Brave) => {
                match WebSearchTool::new(&config.tool_config.web_search) {
                    Ok(tool) => server.tool(tool),
                    Err(e) => {
                        log::warn!("web_search unavailable: failed to build HTTP client: {e}");
                        server
                    }
                }
            }
            "web_search" => server,
            other => {
                // A catalogue entry without a tool; a test keeps this from
                // happening.
                log::warn!("no tool is registered for {other}");
                server
            }
        };
    }
    server
}
