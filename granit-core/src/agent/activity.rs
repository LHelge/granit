//! What a running reply is doing, for a host's status line: the main
//! argument of each tool call ([`tool_call_info`]), the phrase that says
//! what a call does ([`tool_phrase`]), and the state of a reply between its
//! stream items ([`ReplyActivity`]).
//!
//! Every tool of the catalogue (`tools::tool_info_list`) has its main
//! argument and its phrase here, so the two stay in one place.

use granit_types::ToolCallInfo;
use rig_core::message::ToolCall;

use super::AgentStreamItem;

/// What the status line says while the model works and no tool runs.
pub const THINKING: &str = "Thinking…";

/// The tool name of `call` and its main argument, as the chat shows it.
pub(crate) fn tool_call_info(call: &ToolCall) -> ToolCallInfo {
    let name = call.function.name.as_str().to_string();
    let args = &call.function.arguments;

    let key = match name.as_str() {
        "read_note" | "update_note" | "delete_note" | "edit_note" | "move_note" | "rename_note"
        | "list_todos" | "toggle_todo" => Some("slug"),
        "search_notes" | "search_content" | "semantic_search" | "web_search" => Some("query"),
        "web_fetch" => Some("url"),
        "open_daily_note" => Some("date"),
        "create_note" | "use_skill" | "read_agent_doc" | "write_agent_doc" => Some("name"),
        "create_folder" | "rename_folder" | "move_folder" | "delete_folder" => Some("path"),
        _ => None,
    };

    let param = key.and_then(|k| args.get(k)?.as_str().map(String::from));

    ToolCallInfo { name, param }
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
        "list_notes" => "Listing notes".to_string(),
        "create_note" => with(param, "Creating", "Creating a note"),
        "update_note" => with(param, "Rewriting", "Rewriting a note"),
        "edit_note" => with(param, "Editing", "Editing the open note"),
        "delete_note" => with(param, "Deleting", "Deleting a note"),
        "move_note" => with(param, "Moving", "Moving a note"),
        "rename_note" => with(param, "Renaming", "Renaming a note"),
        "create_folder" => with(param, "Creating the folder", "Creating a folder"),
        "rename_folder" => with(param, "Renaming the folder", "Renaming a folder"),
        "move_folder" => with(param, "Moving the folder", "Moving a folder"),
        "delete_folder" => with(param, "Deleting the folder", "Deleting a folder"),
        "open_daily_note" => with(
            param,
            "Opening the daily note of",
            "Opening today's daily note",
        ),
        "list_folders" => "Listing folders".to_string(),
        "search_notes" => with(
            quoted().as_deref(),
            "Searching note names for",
            "Searching note names",
        ),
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

/// What a running reply is doing, kept by a host from the stream's items
/// ([`Self::update`]) for its status line ([`Self::label`]).
///
/// A new reply is thinking. Reply text hides the status until the model
/// begins writing a tool call (thinking again) or a call starts; a running
/// call shows its phrase, several at once "Running N tools…"; once the
/// calls end the model is thinking again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReplyActivity {
    /// The tool calls running now, by id, in start order.
    running: Vec<(String, ToolCallInfo)>,
    /// Reply text has streamed since the model last began a tool call.
    text: bool,
}

impl ReplyActivity {
    /// Follow one stream item.
    pub fn update(&mut self, item: &AgentStreamItem) {
        match item {
            AgentStreamItem::Text(_) => self.text_arrived(),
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
            AgentStreamItem::Done(_) | AgentStreamItem::Other => {}
        }
    }

    /// Reply text arrived: the status hides until a tool call starts.
    pub fn text_arrived(&mut self) {
        self.text = true;
    }

    /// The tool calls started and not ended, in start order: what a reply
    /// that is stopped or fails leaves running.
    pub fn running(&self) -> impl Iterator<Item = &ToolCallInfo> {
        self.running.iter().map(|(_, call)| call)
    }

    /// What the status line says, `None` while reply text streams.
    pub fn label(&self) -> Option<String> {
        match self.running.as_slice() {
            [] if self.text => None,
            [] => Some(THINKING.to_string()),
            [(_, call)] => Some(tool_phrase(call)),
            several => Some(format!("Running {} tools…", several.len())),
        }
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
        }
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
