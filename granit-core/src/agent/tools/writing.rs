use rig_core::tool::{Tool, ToolContext, ToolExecutionError};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{model_error, with_shared_cave, SharedCave};
use crate::cave::CaveError;

// ── create_note ────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct CreateNoteArgs {
    /// The name for the new note (without .md extension).
    name: String,
    /// Optional folder path (relative to cave root) to create the note in.
    folder: Option<String>,
    /// Optional icon ID (e.g. "Star", "Book"). Omit for the default file icon.
    icon: Option<String>,
    /// Optional template slug to seed the note body from (see list_templates).
    template: Option<String>,
    /// Optional presentation template slug (a CSS file stem in
    /// `.granit/presentations/`) that makes the note presentable as slides.
    presentation: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CreateNoteOutput {
    slug: String,
    relative_path: String,
}

pub struct CreateNoteTool {
    pub cave: SharedCave,
}

impl Tool for CreateNoteTool {
    const NAME: &'static str = "create_note";
    type Error = CaveError;
    type Args = CreateNoteArgs;
    type Output = CreateNoteOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        "Create a new markdown note in the cave, optionally seeding its body from a template (use list_templates to see what is available)".to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "name": {
                    "type": "string",
                    "description": "The name for the new note (without .md extension)"
                },
                "folder": {
                    "type": "string",
                    "description": "Optional subfolder path (relative to cave root) to create the note in"
                },
                "icon": {
                    "type": "string",
                    "description": "Optional icon ID for the note (e.g. \"Star\", \"Book\", \"Code\"). Omit for the default file icon."
                },
                "template": {
                    "type": "string",
                    "description": "Optional template slug to seed the note body from. Omit for an empty note."
                },
                "presentation": {
                    "type": "string",
                    "description": "Optional presentation template slug (one of the cave's presentation templates) that makes the note presentable as slides. Omit for a plain note."
                }
            },
            "required": ["name"]
        })
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        with_shared_cave(&self.cave, |cave| {
            let meta = cave.create_note(
                &args.name,
                args.folder.as_deref().map(std::path::Path::new),
                args.template.as_deref(),
            )?;
            if let Some(icon) = args.icon {
                cave.set_note_icon(&meta.slug, Some(icon))?;
            }
            if let Some(presentation) = args.presentation {
                cave.presentation_path(&presentation)?;
                cave.set_note_presentation(&meta.slug, Some(presentation))?;
            }
            Ok(CreateNoteOutput {
                slug: meta.slug.clone(),
                relative_path: meta.relative_path,
            })
        })
    }
}

// ── update_note ────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct UpdateNoteArgs {
    /// The slug of the note to update.
    slug: String,
    /// The new markdown content for the note.
    content: String,
    /// Optional icon ID to set (e.g. "Star"). Omit to preserve the existing icon.
    icon: Option<String>,
    /// Optional presentation template slug to set; an empty string clears it.
    /// Omit to preserve the existing value.
    presentation: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct UpdateNoteOutput {
    slug: String,
    relative_path: String,
    /// The body change awaits the user's review instead of being written.
    staged: bool,
}

pub struct UpdateNoteTool {
    pub cave: SharedCave,
    /// Stage the new body for review (`agent.review_edits`) instead of
    /// writing it.
    pub review_edits: bool,
}

/// What the edit tools' descriptions add while edits are reviewed.
const STAGED_NOTE: &str = " The body change is staged for the user's review (the output says \"staged\": true) and written to the note only once the user keeps it; read_note already shows it.";

impl Tool for UpdateNoteTool {
    const NAME: &'static str = "update_note";
    type Error = CaveError;
    type Args = UpdateNoteArgs;
    type Output = UpdateNoteOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        let mut description = "Update the content of an existing note by slug. Overwrites the note body. Frontmatter is managed automatically — do not include it.".to_string();
        if self.review_edits {
            description.push_str(STAGED_NOTE);
            description.push_str(" An icon or presentation change is applied at once.");
        }
        description
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "slug": {
                    "type": "string",
                    "description": "The slug (filename without .md) of the note to update"
                },
                "content": {
                    "type": "string",
                    "description": "The new markdown body (no frontmatter)"
                },
                "icon": {
                    "type": "string",
                    "description": "Optional icon ID to set (e.g. \"Star\", \"Book\", \"Code\"). Omit to preserve the existing icon."
                },
                "presentation": {
                    "type": "string",
                    "description": "Optional presentation template slug (one of the cave's presentation templates) to make the note presentable as slides; an empty string removes it. Omit to preserve the existing value."
                }
            },
            "required": ["slug", "content"]
        })
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        with_shared_cave(&self.cave, |cave| {
            let slug = cave.resolve_slug(&args.slug)?;
            if let Some(presentation) = args.presentation.as_deref().filter(|p| !p.is_empty()) {
                cave.presentation_path(presentation)?;
            }
            if !self.review_edits {
                let meta = cave.update_note(
                    &slug,
                    &slug,
                    &args.content,
                    None,
                    args.icon,
                    None,
                    args.presentation,
                )?;
                return Ok(UpdateNoteOutput {
                    slug: meta.slug,
                    relative_path: meta.relative_path,
                    staged: false,
                });
            }
            // The frontmatter changes are not reviewed: write them now,
            // around the body on disk, then stage the body.
            let disk = cave.read_note(&slug)?;
            let meta = if args.icon.is_some() || args.presentation.is_some() {
                cave.update_note(
                    &slug,
                    &slug,
                    &disk.content,
                    None,
                    args.icon,
                    None,
                    args.presentation,
                )?
            } else {
                disk.meta
            };
            cave.stage_note_body(&slug, &args.content)?;
            Ok(UpdateNoteOutput {
                staged: cave.pending_edits().lock().contains(&slug),
                slug: meta.slug,
                relative_path: meta.relative_path,
            })
        })
    }
}

// ── edit_note ──────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct EditNoteArgs {
    /// The slug of the note to edit. If omitted, edits the note currently open in the editor.
    slug: Option<String>,
    /// The exact text to find in the note.
    old_text: String,
    /// The replacement text.
    new_text: String,
}

#[derive(Serialize)]
pub struct EditNoteOutput {
    slug: String,
    relative_path: String,
    /// The change awaits the user's review instead of being written.
    staged: bool,
}

pub struct EditNoteTool {
    pub cave: SharedCave,
    /// Stage the edited body for review (`agent.review_edits`) instead of
    /// writing it.
    pub review_edits: bool,
}

impl Tool for EditNoteTool {
    const NAME: &'static str = "edit_note";
    type Error = CaveError;
    type Args = EditNoteArgs;
    type Output = EditNoteOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        let mut description = "Replace text in a note (find and replace on the body only, excluding frontmatter). Pass a slug to target a specific note, or omit it to edit the note currently open in the editor. Fails if the text is not found.".to_string();
        if self.review_edits {
            description.push_str(STAGED_NOTE);
            description.push_str(" The text is found in the note's staged body when it has one.");
        }
        description
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "slug": {
                    "type": "string",
                    "description": "The slug (filename without .md) of the note to edit. Omit to edit the active note."
                },
                "old_text": {
                    "type": "string",
                    "description": "The exact text to find in the note"
                },
                "new_text": {
                    "type": "string",
                    "description": "The replacement text"
                }
            },
            "required": ["old_text", "new_text"]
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
            if !self.review_edits {
                let meta = cave.edit_note(&slug, &args.old_text, &args.new_text)?;
                return Ok(EditNoteOutput {
                    slug: meta.slug,
                    relative_path: meta.relative_path,
                    staged: false,
                });
            }
            let body = cave.staged_or_disk_body(&slug)?;
            if !body.contains(&args.old_text) {
                return Err(CaveError::EditNotFound);
            }
            cave.stage_note_body(&slug, &body.replacen(&args.old_text, &args.new_text, 1))?;
            let meta = cave.read_note(&slug)?.meta;
            Ok(EditNoteOutput {
                staged: cave.pending_edits().lock().contains(&slug),
                slug: meta.slug,
                relative_path: meta.relative_path,
            })
        })
    }
}

// ── open_daily_note ────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct OpenDailyNoteArgs {
    /// Date of the daily note in YYYY-MM-DD format. Omit for today.
    date: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct OpenDailyNoteOutput {
    slug: String,
    relative_path: String,
    content: String,
}

pub struct OpenDailyNoteTool {
    pub cave: SharedCave,
}

impl Tool for OpenDailyNoteTool {
    const NAME: &'static str = "open_daily_note";
    type Error = CaveError;
    type Args = OpenDailyNoteArgs;
    type Output = OpenDailyNoteOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        "Open or create a daily note in the configured daily note folder. Pass a date (YYYY-MM-DD) to open that day's note — past, present, or future — or omit it for today. Creates the folder and note if they don't exist."
                    .to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "date": {
                    "type": "string",
                    "description": "The date of the daily note in YYYY-MM-DD format. Omit for today."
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
            let config = cave.load_config()?;
            let note = match args.date.as_deref() {
                Some(date) => cave.open_daily_note_for_date(
                    date,
                    &config.daily_note_folder,
                    config.daily_note_template_slug.as_deref(),
                )?,
                None => cave.open_daily_note(
                    &config.daily_note_folder,
                    config.daily_note_template_slug.as_deref(),
                )?,
            };
            Ok(OpenDailyNoteOutput {
                slug: note.meta.slug,
                relative_path: note.meta.relative_path,
                content: note.content,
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
    async fn create_note_tool_seeds_from_template() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".granit/templates")).unwrap();
        std::fs::write(
            dir.path().join(".granit/templates/meeting.md"),
            "# Meeting: {{ slug }}\n",
        )
        .unwrap();
        let cave = crate::cave::Cave::open(dir.path().to_path_buf()).unwrap();
        let tool = CreateNoteTool {
            cave: shared_cave(cave),
        };

        let output = tool
            .call(
                &mut ToolContext::default(),
                CreateNoteArgs {
                    name: "weekly-sync".to_string(),
                    folder: None,
                    icon: None,
                    template: Some("meeting".to_string()),
                    presentation: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(output.slug, "weekly-sync");
        let raw = std::fs::read_to_string(dir.path().join("weekly-sync.md")).unwrap();
        assert!(raw.contains("# Meeting: weekly-sync"), "got: {raw}");

        // A missing template errors instead of silently creating an empty note.
        let err = tool
            .call(
                &mut ToolContext::default(),
                CreateNoteArgs {
                    name: "other".to_string(),
                    folder: None,
                    icon: None,
                    template: Some("missing".to_string()),
                    presentation: None,
                },
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CaveError::TemplateNotFound(_)), "{err:?}");
    }

    #[tokio::test]
    async fn note_tools_set_and_validate_the_presentation_template() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = crate::cave::Cave::open(dir.path().to_path_buf()).unwrap();
        cave.seed_presentation_defaults().unwrap();
        let cave = shared_cave(cave);

        let create = CreateNoteTool { cave: cave.clone() };
        let output = create
            .call(
                &mut ToolContext::default(),
                CreateNoteArgs {
                    name: "talk".to_string(),
                    folder: None,
                    icon: None,
                    template: None,
                    presentation: Some("default-dark".to_string()),
                },
            )
            .await
            .unwrap();
        let raw = std::fs::read_to_string(dir.path().join("talk.md")).unwrap();
        assert!(raw.contains("presentation: default-dark"), "got: {raw}");
        assert_eq!(output.slug, "talk");

        // An unknown template is refused up front, before anything is written.
        let err = create
            .call(
                &mut ToolContext::default(),
                CreateNoteArgs {
                    name: "other".to_string(),
                    folder: None,
                    icon: None,
                    template: None,
                    presentation: Some("corporate".to_string()),
                },
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CaveError::PresentationNotFound(_)), "{err:?}");

        // update_note switches, validates, and clears the field.
        let update = UpdateNoteTool {
            cave: cave.clone(),
            review_edits: false,
        };
        update
            .call(
                &mut ToolContext::default(),
                UpdateNoteArgs {
                    slug: "talk".to_string(),
                    content: "# Talk\n".to_string(),
                    icon: None,
                    presentation: Some("default-light".to_string()),
                },
            )
            .await
            .unwrap();
        let raw = std::fs::read_to_string(dir.path().join("talk.md")).unwrap();
        assert!(raw.contains("presentation: default-light"), "got: {raw}");

        let err = update
            .call(
                &mut ToolContext::default(),
                UpdateNoteArgs {
                    slug: "talk".to_string(),
                    content: "# Talk\n".to_string(),
                    icon: None,
                    presentation: Some("corporate".to_string()),
                },
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CaveError::PresentationNotFound(_)), "{err:?}");

        update
            .call(
                &mut ToolContext::default(),
                UpdateNoteArgs {
                    slug: "talk".to_string(),
                    content: "# Talk\n".to_string(),
                    icon: None,
                    presentation: Some(String::new()),
                },
            )
            .await
            .unwrap();
        let raw = std::fs::read_to_string(dir.path().join("talk.md")).unwrap();
        assert!(!raw.contains("presentation:"), "got: {raw}");
    }

    fn pending_of(cave: &SharedCave) -> crate::cave::SharedPendingEdits {
        cave.lock().as_ref().unwrap().pending_edits().clone()
    }

    #[tokio::test]
    async fn edit_note_stages_and_builds_on_the_staged_body() {
        let dir = tempfile::tempdir().unwrap();
        let raw = "---\ntags: [a]\n---\nOne two.\nThree.\n";
        std::fs::write(dir.path().join("note.md"), raw).unwrap();
        let cave = shared_cave(crate::cave::Cave::open(dir.path().to_path_buf()).unwrap());
        let tool = EditNoteTool {
            cave: cave.clone(),
            review_edits: true,
        };

        let output = tool
            .call(
                &mut ToolContext::default(),
                EditNoteArgs {
                    slug: Some("NOTE".to_string()),
                    old_text: "two".to_string(),
                    new_text: "2".to_string(),
                },
            )
            .await
            .unwrap();
        assert!(output.staged);
        assert_eq!(output.slug, "note");
        let json = serde_json::to_value(&output).unwrap();
        assert_eq!(json["staged"], serde_json::Value::Bool(true));
        // Nothing reached the disk.
        assert_eq!(
            std::fs::read_to_string(dir.path().join("note.md")).unwrap(),
            raw
        );

        // The second edit finds text only the first one wrote.
        tool.call(
            &mut ToolContext::default(),
            EditNoteArgs {
                slug: Some("note".to_string()),
                old_text: "One 2.".to_string(),
                new_text: "One 2!".to_string(),
            },
        )
        .await
        .unwrap();
        let pending = pending_of(&cave);
        assert_eq!(
            pending.lock().base("note").as_deref(),
            Some("One two.\nThree.\n")
        );
        assert_eq!(
            pending.lock().staged_body("note").as_deref(),
            Some("One 2!\nThree.\n")
        );

        let err = tool
            .call(
                &mut ToolContext::default(),
                EditNoteArgs {
                    slug: Some("note".to_string()),
                    old_text: "One two.".to_string(),
                    new_text: "x".to_string(),
                },
            )
            .await
            .err()
            .unwrap();
        assert!(matches!(err, CaveError::EditNotFound), "{err:?}");
    }

    #[tokio::test]
    async fn edit_note_writes_at_once_with_review_off() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "old\n").unwrap();
        let cave = shared_cave(crate::cave::Cave::open(dir.path().to_path_buf()).unwrap());
        let tool = EditNoteTool {
            cave: cave.clone(),
            review_edits: false,
        };
        let output = tool
            .call(
                &mut ToolContext::default(),
                EditNoteArgs {
                    slug: Some("note".to_string()),
                    old_text: "old".to_string(),
                    new_text: "new".to_string(),
                },
            )
            .await
            .unwrap();
        assert!(!output.staged);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("note.md")).unwrap(),
            "new\n"
        );
        assert!(pending_of(&cave).lock().is_empty());
    }

    #[tokio::test]
    async fn update_note_stages_the_body_and_writes_the_icon() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "Body").unwrap();
        let cave = shared_cave(crate::cave::Cave::open(dir.path().to_path_buf()).unwrap());
        let tool = UpdateNoteTool {
            cave: cave.clone(),
            review_edits: true,
        };
        let output = tool
            .call(
                &mut ToolContext::default(),
                UpdateNoteArgs {
                    slug: "note".to_string(),
                    content: "Body\nMore".to_string(),
                    icon: Some("Star".to_string()),
                    presentation: None,
                },
            )
            .await
            .unwrap();
        assert!(output.staged);
        let raw = std::fs::read_to_string(dir.path().join("note.md")).unwrap();
        assert!(raw.contains("icon: Star"), "the icon is applied: {raw}");
        assert!(raw.ends_with("\nBody"), "the body is not: {raw}");
        let pending = pending_of(&cave);
        let changes = pending.lock().changes("note");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].removed, ["Body"]);
        assert_eq!(changes[0].added, ["Body", "More"]);
    }

    #[tokio::test]
    async fn create_then_edit_stages_against_the_created_body() {
        let dir = tempfile::tempdir().unwrap();
        let cave = shared_cave(crate::cave::Cave::open(dir.path().to_path_buf()).unwrap());
        let create = CreateNoteTool { cave: cave.clone() };
        create
            .call(
                &mut ToolContext::default(),
                CreateNoteArgs {
                    name: "fresh".to_string(),
                    folder: None,
                    icon: None,
                    template: None,
                    presentation: None,
                },
            )
            .await
            .unwrap();
        assert!(
            dir.path().join("fresh.md").exists(),
            "creation is immediate"
        );
        let update = UpdateNoteTool {
            cave: cave.clone(),
            review_edits: true,
        };
        update
            .call(
                &mut ToolContext::default(),
                UpdateNoteArgs {
                    slug: "fresh".to_string(),
                    content: "# Fresh\n".to_string(),
                    icon: None,
                    presentation: None,
                },
            )
            .await
            .unwrap();
        let created = cave
            .lock()
            .as_ref()
            .unwrap()
            .read_note("fresh")
            .unwrap()
            .content;
        let pending = pending_of(&cave);
        assert_eq!(pending.lock().base("fresh"), Some(created));
        assert_eq!(
            pending.lock().staged_body("fresh").as_deref(),
            Some("# Fresh\n")
        );
    }

    #[tokio::test]
    async fn open_daily_note_tool_accepts_a_date() {
        let dir = tempfile::tempdir().unwrap();
        let cave = crate::cave::Cave::open(dir.path().to_path_buf()).unwrap();
        cave.ensure_config().unwrap();
        let tool = OpenDailyNoteTool {
            cave: shared_cave(cave),
        };

        let output = tool
            .call(
                &mut ToolContext::default(),
                OpenDailyNoteArgs {
                    date: Some("2026-08-21".to_string()),
                },
            )
            .await
            .unwrap();
        assert_eq!(output.slug, "2026-08-21");
        assert!(dir.path().join("Daily/2026-08-21.md").exists());

        // Omitting the date still opens today's note.
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let output = tool
            .call(
                &mut ToolContext::default(),
                OpenDailyNoteArgs { date: None },
            )
            .await
            .unwrap();
        assert_eq!(output.slug, today);
    }

    #[tokio::test]
    async fn open_daily_note_tool_rejects_invalid_dates() {
        let dir = tempfile::tempdir().unwrap();
        let cave = crate::cave::Cave::open(dir.path().to_path_buf()).unwrap();
        cave.ensure_config().unwrap();
        let tool = OpenDailyNoteTool {
            cave: shared_cave(cave),
        };

        for bad in ["not-a-date", "2026-13-99", "../escape"] {
            let err = tool
                .call(
                    &mut ToolContext::default(),
                    OpenDailyNoteArgs {
                        date: Some(bad.to_string()),
                    },
                )
                .await
                .unwrap_err();
            assert!(matches!(err, CaveError::InvalidName(_)), "{bad}: {err:?}");
        }
    }
}
