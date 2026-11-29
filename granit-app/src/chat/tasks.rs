//! `/task` invocations typed into the chat input.
//!
//! Tasks are the prompts in `.granit/agent/tasks/`. Typing `/` at the
//! start of the input lists the tasks whose names start with what follows;
//! `/name rest of text` sends the task `name` with `rest of text` as its
//! input. Ported from the Tauri app's chat panel.
//!
//! Beside the tasks the chat has a fixed list of built-in commands
//! ([`Command`]), which the app runs itself: they are never sent to the
//! model. A built-in is typed alone (`/clear`); with more text after it,
//! the message is a task invocation or plain text as before. A built-in
//! shadows a task of the same name in the completion list and when typed
//! alone.

use granit_types::AgentDocInfo;

/// A built-in chat command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// `/clear`: start a new conversation, as the header's button does.
    Clear,
}

impl Command {
    /// Every built-in, in the order the completion list shows them.
    pub const ALL: [Command; 1] = [Command::Clear];

    /// The name typed after the `/`.
    pub fn name(self) -> &'static str {
        match self {
            Command::Clear => "clear",
        }
    }

    /// The one line the completion list shows beside the name.
    pub fn description(self) -> &'static str {
        match self {
            Command::Clear => "Start a new conversation",
        }
    }
}

/// The built-in command `raw` is, if it is exactly `/name` of one
/// (surrounding whitespace ignored). `/clear more text` is not a command.
pub fn parse_command(raw: &str) -> Option<Command> {
    let name = raw.trim().strip_prefix('/')?;
    Command::ALL
        .into_iter()
        .find(|command| command.name() == name)
}

/// One row of the `/` completion list: a built-in command or a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    /// The name typed after the `/`.
    pub name: String,
    /// The line shown beside it (a task's may be empty).
    pub description: String,
    /// The built-in this row is, `None` for a task.
    pub command: Option<Command>,
}

/// What the `/` completion list offers while `input` is being typed: the
/// built-in commands, then the tasks ([`matching_tasks`]), leaving out a
/// task of a built-in's name. Empty when the input does not start with `/`.
pub fn suggestions(input: &str, tasks: &[AgentDocInfo]) -> Vec<Suggestion> {
    let Some(query) = input.strip_prefix('/') else {
        return Vec::new();
    };
    let query = query.to_lowercase();
    let commands = Command::ALL
        .into_iter()
        .filter(|command| command.name().starts_with(&query))
        .map(|command| Suggestion {
            name: command.name().to_string(),
            description: command.description().to_string(),
            command: Some(command),
        });
    let tasks = matching_tasks(input, tasks)
        .into_iter()
        .filter(|task| !Command::ALL.iter().any(|c| c.name() == task.name))
        .map(|task| Suggestion {
            name: task.name.clone(),
            description: task.description.clone(),
            command: None,
        });
    commands.chain(tasks).collect()
}

/// Parse a task invocation out of a typed message.
///
/// `/name rest of text` (or exactly `/name`) invokes the task `name` with
/// `rest of text` as its input. Task names may contain spaces, so the
/// longest matching name wins. Returns `None` when the message is not a
/// task invocation: it is then sent as a plain message.
pub fn parse_task_invocation(raw: &str, tasks: &[AgentDocInfo]) -> Option<(String, String)> {
    let rest = raw.strip_prefix('/')?;
    let name = tasks
        .iter()
        .map(|t| t.name.as_str())
        .filter(|name| {
            rest == *name
                || rest
                    .strip_prefix(name)
                    .is_some_and(|r| r.starts_with(char::is_whitespace))
        })
        .max_by_key(|name| name.len())?;
    let input = rest[name.len()..].trim().to_string();
    Some((name.to_string(), input))
}

/// The tasks to offer while `input` is being typed: those whose names
/// start with the text after a leading `/`, case-insensitively. None when
/// the input does not start with `/`.
pub fn matching_tasks<'a>(input: &str, tasks: &'a [AgentDocInfo]) -> Vec<&'a AgentDocInfo> {
    let Some(query) = input.strip_prefix('/') else {
        return Vec::new();
    };
    let query = query.to_lowercase();
    tasks
        .iter()
        .filter(|task| task.name.to_lowercase().starts_with(&query))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tasks(names: &[&str]) -> Vec<AgentDocInfo> {
        names
            .iter()
            .map(|n| AgentDocInfo {
                name: n.to_string(),
                description: String::new(),
            })
            .collect()
    }

    #[test]
    fn plain_messages_are_not_task_invocations() {
        let tasks = tasks(&["summarize"]);
        assert_eq!(parse_task_invocation("hello world", &tasks), None);
        assert_eq!(parse_task_invocation("/unknown-task text", &tasks), None);
        assert_eq!(parse_task_invocation("/summarizer", &tasks), None);
    }

    #[test]
    fn task_invocation_with_and_without_input() {
        let tasks = tasks(&["summarize"]);
        assert_eq!(
            parse_task_invocation("/summarize", &tasks),
            Some(("summarize".to_string(), String::new()))
        );
        assert_eq!(
            parse_task_invocation("/summarize chapter two", &tasks),
            Some(("summarize".to_string(), "chapter two".to_string()))
        );
    }

    #[test]
    fn longest_task_name_wins_for_names_with_spaces() {
        let tasks = tasks(&["daily", "daily review"]);
        assert_eq!(
            parse_task_invocation("/daily review extra input", &tasks),
            Some(("daily review".to_string(), "extra input".to_string()))
        );
        assert_eq!(
            parse_task_invocation("/daily stand-up", &tasks),
            Some(("daily".to_string(), "stand-up".to_string()))
        );
    }

    #[test]
    fn matching_tasks_filters_by_prefix() {
        let tasks = tasks(&["Daily", "weekly"]);
        let names = |input| -> Vec<String> {
            matching_tasks(input, &tasks)
                .into_iter()
                .map(|t| t.name.clone())
                .collect()
        };
        assert_eq!(names("/d"), vec!["Daily"]);
        assert_eq!(names("/"), vec!["Daily", "weekly"]);
        assert!(names("d").is_empty());
    }

    #[test]
    fn clear_alone_is_the_command() {
        assert_eq!(parse_command("/clear"), Some(Command::Clear));
        assert_eq!(parse_command("  /clear \n"), Some(Command::Clear));
        assert_eq!(parse_command("/clear the notes"), None);
        assert_eq!(parse_command("/clearer"), None);
        assert_eq!(parse_command("/Clear"), None);
        assert_eq!(parse_command("clear"), None);
    }

    #[test]
    fn suggestions_list_the_built_ins_first_and_shadow_a_same_name_task() {
        let tasks = tasks(&["clear", "clean up", "weekly"]);
        let rows = |input| -> Vec<(String, bool)> {
            suggestions(input, &tasks)
                .into_iter()
                .map(|s| (s.name, s.command.is_some()))
                .collect()
        };
        assert_eq!(
            rows("/"),
            vec![
                ("clear".to_string(), true),
                ("clean up".to_string(), false),
                ("weekly".to_string(), false),
            ]
        );
        assert_eq!(
            rows("/CL"),
            vec![("clear".to_string(), true), ("clean up".to_string(), false)]
        );
        assert_eq!(rows("/w"), vec![("weekly".to_string(), false)]);
        assert!(rows("clear").is_empty());
        assert_eq!(
            suggestions("/cle", &[])[0].description,
            "Start a new conversation"
        );
    }
}
