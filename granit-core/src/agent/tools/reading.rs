use rig_core::tool::{Tool, ToolContext, ToolExecutionError};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{model_error, with_shared_cave, SharedCave};
use crate::cave::CaveError;

// ── read_note ──────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct ReadNoteArgs {
    /// The slug (filename without .md extension) of the note to read.
    /// If omitted, reads the note currently open in the editor.
    slug: Option<String>,
}

#[derive(Serialize)]
pub struct ReadNoteOutput {
    slug: String,
    relative_path: String,
    content: String,
    backlinks: Vec<String>,
    /// `content` is the agent's staged body, awaiting the user's review.
    staged: bool,
    /// Says what `staged` means, when it is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    notice: Option<&'static str>,
}

/// What `read_note` tells the model about a note with staged edits.
const STAGED_NOTICE: &str = "This note has unreviewed changes: content is your staged version, which the user has not kept yet; the note on disk still has the earlier text.";

pub struct ReadNoteTool {
    pub cave: SharedCave,
}

impl Tool for ReadNoteTool {
    const NAME: &'static str = "read_note";
    type Error = CaveError;
    type Args = ReadNoteArgs;
    type Output = ReadNoteOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        "Read the body of a note (markdown without frontmatter) and the slugs of notes linking to it. Pass a slug (filename without .md) to read a specific note, or omit it to read the note currently open in the editor."
                .to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "slug": {
                    "type": "string",
                    "description": "The slug (filename without .md) of the note to read. Omit to read the active note."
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
        with_shared_cave(&self.cave, |cave| {
            let slug = match &args.slug {
                Some(s) => cave.resolve_slug(s)?.to_string(),
                None => cave
                    .active_slug()
                    .ok_or_else(|| {
                        crate::cave::CaveError::NotFound(
                            "no note is currently open in the editor".to_string(),
                        )
                    })?
                    .to_string(),
            };
            let note = cave.read_note(&slug)?;
            let backlinks = cave.backlink_slugs(&slug)?;
            let staged = cave.pending_edits().lock().staged_body(&slug);
            Ok(ReadNoteOutput {
                slug: note.meta.slug,
                relative_path: note.meta.relative_path,
                staged: staged.is_some(),
                notice: staged.is_some().then_some(STAGED_NOTICE),
                content: staged.unwrap_or(note.content),
                backlinks,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;
    use std::sync::Arc;

    fn shared_cave(cave: crate::cave::Cave) -> SharedCave {
        Arc::new(Mutex::new(Some(cave)))
    }

    #[tokio::test]
    async fn read_note_tool_returns_backlinks_for_explicit_slug() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("target.md"), "# Target\n").unwrap();
        std::fs::write(dir.path().join("source.md"), "[[target]]\n").unwrap();

        let cave = crate::cave::Cave::open(dir.path().to_path_buf()).unwrap();
        let tool = ReadNoteTool {
            cave: shared_cave(cave),
        };

        let output = tool
            .call(
                &mut ToolContext::default(),
                ReadNoteArgs {
                    slug: Some("target".to_string()),
                },
            )
            .await
            .unwrap();

        assert_eq!(output.slug, "target");
        assert_eq!(output.backlinks, vec!["source".to_string()]);
    }

    #[tokio::test]
    async fn read_note_tool_uses_active_note_when_slug_omitted() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("target.md"), "# Target\n").unwrap();
        std::fs::write(dir.path().join("source.md"), "[[target]]\n").unwrap();

        let mut cave = crate::cave::Cave::open(dir.path().to_path_buf()).unwrap();
        cave.set_active_slug(Some("target".to_string()));
        let tool = ReadNoteTool {
            cave: shared_cave(cave),
        };

        let output = tool
            .call(&mut ToolContext::default(), ReadNoteArgs { slug: None })
            .await
            .unwrap();

        assert_eq!(output.slug, "target");
        assert_eq!(output.backlinks, vec!["source".to_string()]);
        assert!(!output.staged);
        assert!(output.notice.is_none());
    }

    #[tokio::test]
    async fn read_note_tool_returns_the_staged_body() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("target.md"), "# Target\n").unwrap();
        let cave = crate::cave::Cave::open(dir.path().to_path_buf()).unwrap();
        cave.stage_note_body("target", "# Target\nStaged.\n")
            .unwrap();
        let tool = ReadNoteTool {
            cave: shared_cave(cave),
        };

        let output = tool
            .call(
                &mut ToolContext::default(),
                ReadNoteArgs {
                    slug: Some("target".to_string()),
                },
            )
            .await
            .unwrap();
        assert_eq!(output.content, "# Target\nStaged.\n");
        let json = serde_json::to_value(&output).unwrap();
        assert_eq!(json["staged"], serde_json::Value::Bool(true));
        assert!(json["notice"]
            .as_str()
            .unwrap()
            .contains("unreviewed changes"));
    }
}
