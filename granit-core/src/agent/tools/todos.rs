//! The todo tools: `list_todos` (the cave's checkboxes, split into
//! incomplete and completed, optionally of one note) and `toggle_todo`
//! (check or uncheck one by its line in the file). `toggle_todo` writes at
//! once and refuses a note with staged edits, whose lines it cannot see.

use rig_core::tool::{Tool, ToolContext, ToolExecutionError};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{model_error, on_cave, IndexUpdates, SharedCave};
use crate::cave::CaveError;

// ── list_todos ─────────────────────────────────────────────────────

/// Optional slug filter for the list_todos tool.
#[derive(Deserialize)]
pub struct ListTodosArgs {
    /// If provided, only return todos from this note slug.
    slug: Option<String>,
}

#[derive(Serialize)]
pub struct ListTodosOutput {
    incomplete: Vec<TodoEntry>,
    completed: Vec<TodoEntry>,
}

#[derive(Serialize)]
struct TodoEntry {
    slug: String,
    relative_path: String,
    line: usize,
    text: String,
}

pub(super) struct ListTodosTool {
    pub(super) cave: SharedCave,
}

impl Tool for ListTodosTool {
    const NAME: &'static str = "list_todos";
    type Error = CaveError;
    type Args = ListTodosArgs;
    type Output = ListTodosOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        "List todo items (checkboxes) from notes in the cave, pre-split into incomplete and completed. Optionally filter by note slug.".to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "slug": {
                    "type": "string",
                    "description": "Only return todos from this note slug. Omit to list todos from all notes."
                }
            },
            "required": []
        })
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        on_cave(&self.cave, move |cave| {
            let list = cave.list_todos()?;
            let to_entry = |t: granit_types::TodoItem| TodoEntry {
                slug: t.slug,
                relative_path: t.relative_path,
                line: t.line,
                text: t.text,
            };
            let filter =
                |t: &granit_types::TodoItem| args.slug.as_ref().is_none_or(|s| &t.slug == s);
            Ok(ListTodosOutput {
                incomplete: list
                    .incomplete
                    .into_iter()
                    .filter(filter)
                    .map(to_entry)
                    .collect(),
                completed: list
                    .completed
                    .into_iter()
                    .filter(filter)
                    .map(to_entry)
                    .collect(),
            })
        })
        .await
    }
}

// ── toggle_todo ────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct ToggleTodoArgs {
    /// The note slug containing the todo.
    slug: String,
    /// The 1-based line number of the todo checkbox in the raw file.
    line: usize,
}

#[derive(Serialize)]
pub struct ToggleTodoOutput {
    message: String,
}

pub(super) struct ToggleTodoTool {
    pub(super) cave: SharedCave,
    /// Told about the note this tool wrote.
    pub(super) index: IndexUpdates,
}

impl Tool for ToggleTodoTool {
    const NAME: &'static str = "toggle_todo";
    type Error = CaveError;
    type Args = ToggleTodoArgs;
    type Output = ToggleTodoOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        "Toggle the completion status of a todo checkbox in a note. Use list_todos to find the slug and line number.".to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "slug": {
                    "type": "string",
                    "description": "The slug of the note containing the todo"
                },
                "line": {
                    "type": "integer",
                    "description": "The 1-based line number of the todo checkbox in the note file"
                }
            },
            "required": ["slug", "line"]
        })
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        let (slug, output) = on_cave(&self.cave, move |cave| {
            // Writing the note would move it off the base of its staged
            // edits (which could then not be kept), and the line comes from
            // the disk while the agent reads the staged text.
            if cave.pending_edits().lock().contains(&args.slug) {
                return Err(CaveError::TodoInStagedNote(args.slug.clone()));
            }
            cave.toggle_todo(&args.slug, args.line)?;
            let slug = cave.resolve_slug(&args.slug)?;
            Ok((
                slug,
                ToggleTodoOutput {
                    message: format!("Toggled todo on line {} in '{}'", args.line, args.slug),
                },
            ))
        })
        .await?;
        self.index.changed([slug]);
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;
    use std::sync::Arc;

    #[tokio::test]
    async fn toggle_todo_refuses_a_note_with_staged_edits() {
        let dir = tempfile::tempdir().unwrap();
        let staged_raw = "- [ ] one\n";
        std::fs::write(dir.path().join("staged.md"), staged_raw).unwrap();
        std::fs::write(dir.path().join("plain.md"), "- [ ] two\n").unwrap();
        let cave = crate::cave::Cave::open(dir.path().to_path_buf()).unwrap();
        cave.stage_note_body("staged", "- [ ] one\n- [ ] new\n")
            .unwrap();
        let tool = ToggleTodoTool {
            cave: Arc::new(Mutex::new(Some(cave))),
            index: IndexUpdates::default(),
        };

        let err = tool
            .call(
                &mut ToolContext::default(),
                ToggleTodoArgs {
                    slug: "Staged".to_string(),
                    line: 1,
                },
            )
            .await
            .err()
            .unwrap();
        assert!(matches!(err, CaveError::TodoInStagedNote(_)), "{err:?}");
        assert!(err.to_string().contains("edit_note"), "{err}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("staged.md")).unwrap(),
            staged_raw,
            "nothing is written"
        );

        tool.call(
            &mut ToolContext::default(),
            ToggleTodoArgs {
                slug: "plain".to_string(),
                line: 1,
            },
        )
        .await
        .unwrap();
        let plain = std::fs::read_to_string(dir.path().join("plain.md")).unwrap();
        assert!(plain.contains("- [x] two"), "{plain}");
    }
}
