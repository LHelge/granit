//! The tools that write notes: `create_note`, `update_note` (the whole
//! body and the header fields), `edit_note` (find and replace),
//! `append_note` and `open_daily_note`. All are mutating, so Ask mode has
//! none of them.
//!
//! Header fields (tags, favorite, icon, presentation) are written at once.
//! A body change of `update_note`, `edit_note` and `append_note` is staged
//! for the user's review instead while the tool's `ReviewPolicy` says so
//! (`Cave::stages_agent_edit`): `edit_note` and `append_note` then work on
//! the staged body. A tool whose call changed a file names the note to the
//! RAG index (`IndexUpdates`) after the cave lock is released; a staged
//! body is not indexed until it is kept.

use rig_core::tool::{Tool, ToolContext, ToolExecutionError};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{model_error, on_cave, IndexUpdates, SharedCave};
use crate::cave::{append_to_body, Cave, CaveError, HeaderEdit, ReviewPolicy};

/// The frontmatter fields a note tool sets. They are written at once, never
/// staged for review, each through the core's header edit (or, for the
/// presentation, `Cave::set_note_presentation`), which keeps the body as it
/// is on disk and splices only its own key.
#[derive(Default)]
struct HeaderFields {
    tags: Option<Vec<String>>,
    favorite: Option<bool>,
    icon: Option<String>,
    presentation: Option<String>,
}

impl HeaderFields {
    fn is_empty(&self) -> bool {
        self.tags.is_none()
            && self.favorite.is_none()
            && self.icon.is_none()
            && self.presentation.is_none()
    }

    /// Refuse an unknown presentation template before anything is written.
    fn validate(&self, cave: &Cave) -> Result<(), CaveError> {
        if let Some(presentation) = self.presentation.as_deref().filter(|p| !p.is_empty()) {
            cave.presentation_path(presentation)?;
        }
        Ok(())
    }

    /// Write the given fields to the note `slug`. Since the body on disk is
    /// kept, a staged body's `base` still matches the note afterwards.
    fn apply(self, cave: &Cave, slug: &str) -> Result<(), CaveError> {
        if let Some(tags) = self.tags {
            cave.edit_note_header(slug, HeaderEdit::SetTags(tags))?;
        }
        if let Some(favorite) = self.favorite {
            cave.edit_note_header(slug, HeaderEdit::Favorite(favorite))?;
        }
        if let Some(icon) = self.icon {
            cave.edit_note_header(slug, HeaderEdit::Icon(Some(icon)))?;
        }
        if let Some(presentation) = self.presentation {
            cave.set_note_presentation(slug, Some(presentation))?;
        }
        Ok(())
    }
}

const TAGS_DESCRIPTION: &str = "Optional full list of the note's frontmatter tags (replaces the existing ones; stored trimmed, lowercased and without duplicates). An empty list removes every frontmatter tag. #tags written in the body are tags too but are not part of this list: change them by editing the text. Omit to keep the tags.";
const FAVORITE_DESCRIPTION: &str =
    "Optional: true marks the note as a favorite, false unmarks it. Omit to keep it as it is.";

// ── create_note ────────────────────────────────────────────────────

#[derive(Deserialize)]
#[cfg_attr(test, derive(Default))]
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
    /// Optional tags of the new note.
    #[serde(default)]
    tags: Option<Vec<String>>,
    /// Optional favorite flag of the new note.
    #[serde(default)]
    favorite: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct CreateNoteOutput {
    slug: String,
    relative_path: String,
    /// The note's frontmatter tags as stored.
    tags: Vec<String>,
    favorite: bool,
}

pub(super) struct CreateNoteTool {
    pub(super) cave: SharedCave,
    /// Told about the created note.
    pub(super) index: IndexUpdates,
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
        "Create a new markdown note in the cave, optionally seeding its body from a template (use list_templates to see what is available), with optional tags, favorite flag, icon and presentation".to_string()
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
                },
                "tags": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Optional frontmatter tags of the new note (stored trimmed, lowercased and without duplicates). #tags written in the body count as tags too."
                },
                "favorite": {
                    "type": "boolean",
                    "description": "Optional: true marks the new note as a favorite."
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
        let (result, created) = on_cave(&self.cave, move |cave| {
            let mut created = None;
            let result = args.create(cave, &mut created);
            Ok((result, created))
        })
        .await?;
        self.index.changed(created);
        result
    }
}

impl CreateNoteArgs {
    /// Creates the note in `cave`. `created` names it as soon as it exists,
    /// even when a header field fails after that.
    fn create(
        self,
        cave: &mut Cave,
        created: &mut Option<String>,
    ) -> Result<CreateNoteOutput, CaveError> {
        let fields = HeaderFields {
            tags: self.tags,
            favorite: self.favorite,
            icon: self.icon,
            presentation: self.presentation,
        };
        // An unknown presentation template refuses the call before the
        // note is created.
        fields.validate(cave)?;
        let meta = cave.create_note(
            &self.name,
            self.folder.as_deref().map(std::path::Path::new),
            self.template.as_deref(),
        )?;
        *created = Some(meta.slug.clone());
        fields.apply(cave, &meta.slug)?;
        let header = cave.note_header(&meta.slug)?;
        Ok(CreateNoteOutput {
            slug: meta.slug,
            relative_path: meta.relative_path,
            tags: header.tags,
            favorite: header.favorite,
        })
    }
}

// ── update_note ────────────────────────────────────────────────────

#[derive(Deserialize)]
#[cfg_attr(test, derive(Default))]
pub struct UpdateNoteArgs {
    /// The slug of the note to update.
    slug: String,
    /// The new markdown body; omit to change only frontmatter fields.
    #[serde(default)]
    content: Option<String>,
    /// Optional icon ID to set (e.g. "Star"); an empty string removes it.
    /// Omit to preserve the existing icon.
    icon: Option<String>,
    /// Optional presentation template slug to set; an empty string clears it.
    /// Omit to preserve the existing value.
    presentation: Option<String>,
    /// Optional full tag list; an empty list removes every tag.
    #[serde(default)]
    tags: Option<Vec<String>>,
    /// Optional favorite flag.
    #[serde(default)]
    favorite: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct UpdateNoteOutput {
    slug: String,
    relative_path: String,
    /// This call's body change awaits the user's review instead of being
    /// written.
    staged: bool,
    /// The note's frontmatter tags as stored.
    tags: Vec<String>,
    favorite: bool,
}

pub(super) struct UpdateNoteTool {
    pub(super) cave: SharedCave,
    /// Which new bodies are staged for review (`agent.review_edits`,
    /// `agent.brain_folder`) instead of written.
    pub(super) review: ReviewPolicy,
    /// Told about a note this tool wrote (not a staged body).
    pub(super) index: IndexUpdates,
}

/// What the edit tools' descriptions add while edits are reviewed.
const STAGED_NOTE: &str = " The body change is staged for the user's review (the output says \"staged\": true) and written to the note only once the user keeps it; read_note already shows it.";

/// [`STAGED_NOTE`] and, with a brain folder, its exception, when `review`
/// stages edits at all; else nothing.
fn staged_note(review: &ReviewPolicy) -> String {
    if !review.reviews() {
        return String::new();
    }
    let mut note = STAGED_NOTE.to_string();
    if let Some(folder) = review.brain_folder() {
        note.push_str(&format!(
            " Notes in your brain folder \"{folder}\" and the folders below it are the exception: their body changes are written at once (\"staged\": false), unless the note already has a staged change."
        ));
    }
    note
}

impl Tool for UpdateNoteTool {
    const NAME: &'static str = "update_note";
    type Error = CaveError;
    type Args = UpdateNoteArgs;
    type Output = UpdateNoteOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        let mut description = "Update an existing note by slug: replace its whole body with content, and/or set its frontmatter tags, favorite flag, icon or presentation (pass only what changes; at least one; #tags in the body are changed through the body). Use it to rewrite a note or to change its tags or favorite without resending the body; to change part of the body use edit_note, to add to its end use append_note. Frontmatter is managed automatically — never put it in content.".to_string();
        if self.review.reviews() {
            description.push_str(&staged_note(&self.review));
            description.push_str(" Tags, favorite, icon and presentation are applied at once.");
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
                    "description": "The new markdown body (no frontmatter), replacing the whole body. Omit to keep the body."
                },
                "tags": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": TAGS_DESCRIPTION
                },
                "favorite": {
                    "type": "boolean",
                    "description": FAVORITE_DESCRIPTION
                },
                "icon": {
                    "type": "string",
                    "description": "Optional icon ID to set (e.g. \"Star\", \"Book\", \"Code\"); an empty string removes it. Omit to preserve the existing icon."
                },
                "presentation": {
                    "type": "string",
                    "description": "Optional presentation template slug (one of the cave's presentation templates) to make the note presentable as slides; an empty string removes it. Omit to preserve the existing value."
                }
            },
            "required": ["slug"]
        })
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        let review = self.review.clone();
        let (result, written) = on_cave(&self.cave, move |cave| {
            let mut written = None;
            let result = args.update(cave, &review, &mut written);
            Ok((result, written))
        })
        .await?;
        self.index.changed(written);
        result
    }
}

impl UpdateNoteArgs {
    /// Writes the header fields to the note in `cave` and writes or stages
    /// (per `review`) its new body. `written` names the note once its file
    /// changed.
    fn update(
        self,
        cave: &mut Cave,
        review: &ReviewPolicy,
        written: &mut Option<String>,
    ) -> Result<UpdateNoteOutput, CaveError> {
        let slug = cave.resolve_slug(&self.slug)?;
        let fields = HeaderFields {
            tags: self.tags,
            favorite: self.favorite,
            icon: self.icon,
            presentation: self.presentation,
        };
        if self.content.is_none() && fields.is_empty() {
            return Err(CaveError::InvalidArguments(
                "nothing to change: pass content (the new body), tags, favorite, icon or presentation".to_string(),
            ));
        }
        fields.validate(cave)?;
        // The frontmatter changes are not reviewed: they are written now,
        // around the body on disk, before the body is written or staged. The
        // file changed, so the index reads it again (its passages come from
        // the body on disk, which a staged body does not change).
        if !fields.is_empty() {
            *written = Some(slug.clone());
        }
        fields.apply(cave, &slug)?;
        let staged = match &self.content {
            None => false,
            Some(content) if cave.stages_agent_edit(&slug, review)? => {
                cave.stage_note_body(&slug, content)?;
                cave.pending_edits().lock().contains(&slug)
            }
            Some(content) => {
                *written = Some(slug.clone());
                cave.save_note(&slug, content)?;
                false
            }
        };
        let meta = cave.read_note(&slug)?.meta;
        let header = cave.note_header(&slug)?;
        Ok(UpdateNoteOutput {
            slug: meta.slug,
            relative_path: meta.relative_path,
            staged,
            tags: header.tags,
            favorite: header.favorite,
        })
    }
}

// ── append_note ────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct AppendNoteArgs {
    /// The slug of the note to add to. If omitted, the note open in the editor.
    slug: Option<String>,
    /// The markdown to add at the end of the body.
    text: String,
}

#[derive(Debug, Serialize)]
pub struct AppendNoteOutput {
    slug: String,
    relative_path: String,
    /// The change awaits the user's review instead of being written.
    staged: bool,
}

pub(super) struct AppendNoteTool {
    pub(super) cave: SharedCave,
    /// Which extended bodies are staged for review (`agent.review_edits`,
    /// `agent.brain_folder`) instead of written.
    pub(super) review: ReviewPolicy,
    /// Told about a note this tool wrote (not a staged body).
    pub(super) index: IndexUpdates,
}

impl Tool for AppendNoteTool {
    const NAME: &'static str = "append_note";
    type Error = CaveError;
    type Args = AppendNoteArgs;
    type Output = AppendNoteOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        let mut description = "Add text at the end of a note's body, after one blank line, without reading or resending the rest. Prefer it over edit_note and update_note for adding a line, a todo, a section or a log entry to the end of a note (e.g. a daily note: open_daily_note, then append_note). Pass a slug, or omit it for the note open in the editor.".to_string();
        if self.review.reviews() {
            description.push_str(&staged_note(&self.review));
            description.push_str(" The text goes after the note's staged body when it has one.");
        }
        description
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "slug": {
                    "type": "string",
                    "description": "The slug (filename without .md) of the note to add to. Omit for the active note."
                },
                "text": {
                    "type": "string",
                    "description": "The markdown to add at the end of the body"
                }
            },
            "required": ["text"]
        })
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        let review = self.review.clone();
        let (result, written) = on_cave(&self.cave, move |cave| {
            let mut written = None;
            let result = args.append(cave, &review, &mut written);
            Ok((result, written))
        })
        .await?;
        self.index.changed(written);
        result
    }
}

impl AppendNoteArgs {
    /// Appends the text to the note in `cave`, written or staged per
    /// `review`. `written` names the note once its file changed.
    fn append(
        self,
        cave: &mut Cave,
        review: &ReviewPolicy,
        written: &mut Option<String>,
    ) -> Result<AppendNoteOutput, CaveError> {
        let slug = cave.resolve_slug_or_active(self.slug.as_deref())?;
        if self.text.trim().is_empty() {
            return Err(CaveError::InvalidArguments(
                "nothing to append: text is empty".to_string(),
            ));
        }
        if !cave.stages_agent_edit(&slug, review)? {
            let meta = cave.append_note(&slug, &self.text)?;
            *written = Some(meta.slug.clone());
            return Ok(AppendNoteOutput {
                slug: meta.slug,
                relative_path: meta.relative_path,
                staged: false,
            });
        }
        let body = cave.staged_or_disk_body(&slug)?;
        cave.stage_note_body(&slug, &append_to_body(&body, &self.text))?;
        let meta = cave.read_note(&slug)?.meta;
        Ok(AppendNoteOutput {
            staged: cave.pending_edits().lock().contains(&slug),
            slug: meta.slug,
            relative_path: meta.relative_path,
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

pub(super) struct EditNoteTool {
    pub(super) cave: SharedCave,
    /// Which edited bodies are staged for review (`agent.review_edits`,
    /// `agent.brain_folder`) instead of written.
    pub(super) review: ReviewPolicy,
    /// Told about a note this tool wrote (not a staged body).
    pub(super) index: IndexUpdates,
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
        let mut description = "Replace text in a note (find and replace on the body only, excluding frontmatter). Pass a slug to target a specific note, or omit it to edit the note currently open in the editor. Fails if the text is not found. To add to the end of a note, use append_note instead.".to_string();
        if self.review.reviews() {
            description.push_str(&staged_note(&self.review));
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
        let review = self.review.clone();
        let (result, written) = on_cave(&self.cave, move |cave| {
            let mut written = None;
            let result = args.edit(cave, &review, &mut written);
            Ok((result, written))
        })
        .await?;
        self.index.changed(written);
        result
    }
}

impl EditNoteArgs {
    /// Replaces the text in the note in `cave`, written or staged per
    /// `review`. `written` names the note once its file changed.
    fn edit(
        self,
        cave: &mut Cave,
        review: &ReviewPolicy,
        written: &mut Option<String>,
    ) -> Result<EditNoteOutput, CaveError> {
        let slug = cave.resolve_slug_or_active(self.slug.as_deref())?;
        if !cave.stages_agent_edit(&slug, review)? {
            let meta = cave.edit_note(&slug, &self.old_text, &self.new_text)?;
            *written = Some(meta.slug.clone());
            return Ok(EditNoteOutput {
                slug: meta.slug,
                relative_path: meta.relative_path,
                staged: false,
            });
        }
        let body = cave.staged_or_disk_body(&slug)?;
        if !body.contains(&self.old_text) {
            return Err(CaveError::EditNotFound);
        }
        cave.stage_note_body(&slug, &body.replacen(&self.old_text, &self.new_text, 1))?;
        let meta = cave.read_note(&slug)?.meta;
        Ok(EditNoteOutput {
            staged: cave.pending_edits().lock().contains(&slug),
            slug: meta.slug,
            relative_path: meta.relative_path,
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

pub(super) struct OpenDailyNoteTool {
    pub(super) cave: SharedCave,
    /// Told about a daily note this tool created.
    pub(super) index: IndexUpdates,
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
        let (output, created) = on_cave(&self.cave, move |cave| {
            let config = cave.load_config()?;
            let notes_before = cave.note_paths().len();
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
            let created = (cave.note_paths().len() > notes_before).then(|| note.meta.slug.clone());
            let output = OpenDailyNoteOutput {
                slug: note.meta.slug,
                relative_path: note.meta.relative_path,
                content: note.content,
            };
            Ok((output, created))
        })
        .await?;
        self.index.changed(created);
        Ok(output)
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
            index: IndexUpdates::default(),
        };

        let output = tool
            .call(
                &mut ToolContext::default(),
                CreateNoteArgs {
                    name: "weekly-sync".to_string(),
                    folder: None,
                    icon: None,
                    template: Some("meeting".to_string()),
                    ..Default::default()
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
                    ..Default::default()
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
        cave.create_presentation("default-dark").unwrap();
        cave.create_presentation("default-light").unwrap();
        let cave = shared_cave(cave);

        let create = CreateNoteTool {
            cave: cave.clone(),
            index: IndexUpdates::default(),
        };
        let output = create
            .call(
                &mut ToolContext::default(),
                CreateNoteArgs {
                    name: "talk".to_string(),
                    folder: None,
                    icon: None,
                    template: None,
                    presentation: Some("default-dark".to_string()),
                    ..Default::default()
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
                    ..Default::default()
                },
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CaveError::PresentationNotFound(_)), "{err:?}");
        assert!(!dir.path().join("other.md").exists());

        // update_note switches, validates, and clears the field.
        let update = UpdateNoteTool {
            cave: cave.clone(),
            review: ReviewPolicy::new(false, None),
            index: IndexUpdates::default(),
        };
        update
            .call(
                &mut ToolContext::default(),
                UpdateNoteArgs {
                    slug: "talk".to_string(),
                    content: Some("# Talk\n".to_string()),
                    presentation: Some("default-light".to_string()),
                    ..Default::default()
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
                    content: Some("# Talk\n".to_string()),
                    presentation: Some("corporate".to_string()),
                    ..Default::default()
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
                    presentation: Some(String::new()),
                    ..Default::default()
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
            review: ReviewPolicy::new(true, None),
            index: IndexUpdates::default(),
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
            review: ReviewPolicy::new(false, None),
            index: IndexUpdates::default(),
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
            review: ReviewPolicy::new(true, None),
            index: IndexUpdates::default(),
        };
        let output = tool
            .call(
                &mut ToolContext::default(),
                UpdateNoteArgs {
                    slug: "note".to_string(),
                    content: Some("Body\nMore".to_string()),
                    icon: Some("Star".to_string()),
                    ..Default::default()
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
        let create = CreateNoteTool {
            cave: cave.clone(),
            index: IndexUpdates::default(),
        };
        create
            .call(
                &mut ToolContext::default(),
                CreateNoteArgs {
                    name: "fresh".to_string(),
                    ..Default::default()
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
            review: ReviewPolicy::new(true, None),
            index: IndexUpdates::default(),
        };
        update
            .call(
                &mut ToolContext::default(),
                UpdateNoteArgs {
                    slug: "fresh".to_string(),
                    content: Some("# Fresh\n".to_string()),
                    ..Default::default()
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

    /// The body of `raw` (what follows the closing `---` of its frontmatter).
    fn body_of(raw: &str) -> &str {
        crate::markdown::Markdown::new(raw).body()
    }

    #[tokio::test]
    async fn update_note_sets_tags_and_favorite_without_touching_the_body() {
        for review_edits in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let body = "Body  \r\n\n\n  [[x]] end";
            let raw = format!("---\n# keep me\ncustom: \"x\"  # too\ntags: [old]\n---\n{body}");
            std::fs::write(dir.path().join("note.md"), &raw).unwrap();
            let cave = shared_cave(crate::cave::Cave::open(dir.path().to_path_buf()).unwrap());
            let tool = UpdateNoteTool {
                cave: cave.clone(),
                review: ReviewPolicy::new(review_edits, None),
                index: IndexUpdates::default(),
            };

            let output = tool
                .call(
                    &mut ToolContext::default(),
                    UpdateNoteArgs {
                        slug: "NOTE".to_string(),
                        tags: Some(vec![
                            " Work ".to_string(),
                            "work".to_string(),
                            "Ideas".to_string(),
                            "".to_string(),
                        ]),
                        favorite: Some(true),
                        ..Default::default()
                    },
                )
                .await
                .unwrap();
            assert!(!output.staged);
            assert_eq!(output.tags, ["work", "ideas"]);
            assert!(output.favorite);
            let written = std::fs::read_to_string(dir.path().join("note.md")).unwrap();
            assert!(
                written.starts_with("---\n# keep me\ncustom: \"x\"  # too\n"),
                "{written}"
            );
            assert!(written.contains("\nfavorite: true\n"), "{written}");
            assert_eq!(body_of(&written), body, "review {review_edits}");
            assert!(pending_of(&cave).lock().is_empty());
            let header = cave.lock().as_ref().unwrap().note_header("note").unwrap();
            assert_eq!(header.tags, ["work", "ideas"]);
            assert!(header.favorite);

            // An empty list removes every tag; favorite false unmarks.
            let output = tool
                .call(
                    &mut ToolContext::default(),
                    UpdateNoteArgs {
                        slug: "note".to_string(),
                        tags: Some(Vec::new()),
                        favorite: Some(false),
                        ..Default::default()
                    },
                )
                .await
                .unwrap();
            assert!(output.tags.is_empty());
            assert!(!output.favorite);
            let written = std::fs::read_to_string(dir.path().join("note.md")).unwrap();
            assert!(written.contains("custom: \"x\"  # too\n"), "{written}");
            assert_eq!(body_of(&written), body);
            let header = cave.lock().as_ref().unwrap().note_header("note").unwrap();
            assert!(header.tags.is_empty(), "{written}");
        }
    }

    #[tokio::test]
    async fn update_note_refuses_a_call_with_nothing_to_change() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "Body\n").unwrap();
        let cave = shared_cave(crate::cave::Cave::open(dir.path().to_path_buf()).unwrap());
        let tool = UpdateNoteTool {
            cave,
            review: ReviewPolicy::new(true, None),
            index: IndexUpdates::default(),
        };
        let err = tool
            .call(
                &mut ToolContext::default(),
                UpdateNoteArgs {
                    slug: "note".to_string(),
                    ..Default::default()
                },
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CaveError::InvalidArguments(_)), "{err:?}");
    }

    #[tokio::test]
    async fn a_header_change_keeps_a_staged_body_keepable() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "---\ntags: [a]\n---\nOne.\n").unwrap();
        let cave = shared_cave(crate::cave::Cave::open(dir.path().to_path_buf()).unwrap());
        let tool = UpdateNoteTool {
            cave: cave.clone(),
            review: ReviewPolicy::new(true, None),
            index: IndexUpdates::default(),
        };
        tool.call(
            &mut ToolContext::default(),
            UpdateNoteArgs {
                slug: "note".to_string(),
                content: Some("One.\nTwo.\n".to_string()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        // A tags-only call leaves the staged body as it is.
        let output = tool
            .call(
                &mut ToolContext::default(),
                UpdateNoteArgs {
                    slug: "note".to_string(),
                    tags: Some(vec!["b".to_string()]),
                    icon: Some("Star".to_string()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(!output.staged);
        let pending = pending_of(&cave);
        assert_eq!(pending.lock().base("note").as_deref(), Some("One.\n"));
        assert_eq!(
            pending.lock().staged_body("note").as_deref(),
            Some("One.\nTwo.\n")
        );
        let disk = cave
            .lock()
            .as_ref()
            .unwrap()
            .read_note("note")
            .unwrap()
            .content;
        assert_eq!(
            pending.lock().keep_all("note", &disk).unwrap(),
            "One.\nTwo.\n"
        );
    }

    #[tokio::test]
    async fn create_note_sets_tags_and_favorite() {
        let dir = tempfile::tempdir().unwrap();
        let cave = shared_cave(crate::cave::Cave::open(dir.path().to_path_buf()).unwrap());
        let tool = CreateNoteTool {
            cave: cave.clone(),
            index: IndexUpdates::default(),
        };
        let output = tool
            .call(
                &mut ToolContext::default(),
                CreateNoteArgs {
                    name: "idea".to_string(),
                    tags: Some(vec!["Car".to_string(), " car ".to_string()]),
                    favorite: Some(true),
                    icon: Some("Star".to_string()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(output.tags, ["car"]);
        assert!(output.favorite);
        let header = cave.lock().as_ref().unwrap().note_header("idea").unwrap();
        assert_eq!(header.tags, ["car"]);
        assert!(header.favorite);
        assert_eq!(header.icon.as_deref(), Some("Star"));
    }

    /// `append_note` of `text` to `slug` (`None`: the open note).
    async fn append(
        tool: &AppendNoteTool,
        slug: Option<&str>,
        text: &str,
    ) -> Result<AppendNoteOutput, CaveError> {
        tool.call(
            &mut ToolContext::default(),
            AppendNoteArgs {
                slug: slug.map(String::from),
                text: text.to_string(),
            },
        )
        .await
    }

    #[tokio::test]
    async fn append_note_writes_after_one_blank_line_with_review_off() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("empty.md"), "---\ntags: [a]\n---\n").unwrap();
        std::fs::write(dir.path().join("lf.md"), "# Log\n\n").unwrap();
        std::fs::write(
            dir.path().join("crlf.md"),
            "---\r\nx: 1\r\n---\r\n# Log\r\n",
        )
        .unwrap();
        let cave = shared_cave(crate::cave::Cave::open(dir.path().to_path_buf()).unwrap());
        let tool = AppendNoteTool {
            cave: cave.clone(),
            review: ReviewPolicy::new(false, None),
            index: IndexUpdates::default(),
        };
        let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();

        let output = append(&tool, Some("empty"), "- one").await.unwrap();
        assert!(!output.staged);
        assert!(read("empty.md").starts_with("---\ntags: [a]\n"));
        assert_eq!(body_of(&read("empty.md")), "- one\n");

        append(&tool, Some("lf"), "- one").await.unwrap();
        append(&tool, Some("LF"), "- two\n").await.unwrap();
        assert_eq!(body_of(&read("lf.md")), "# Log\n\n- one\n\n- two\n");

        append(&tool, Some("crlf"), "a\nb").await.unwrap();
        assert_eq!(
            body_of(&read("crlf.md")),
            "# Log\r\n\r\na\r\nb\r\n",
            "{}",
            read("crlf.md")
        );

        // Without a slug it adds to the open note; with none open it fails.
        let err = append(&tool, None, "x").await.unwrap_err();
        assert!(matches!(err, CaveError::NotFound(_)), "{err:?}");
        cave.lock()
            .as_mut()
            .unwrap()
            .set_active_slug(Some("empty".to_string()));
        append(&tool, None, "- two").await.unwrap();
        assert_eq!(body_of(&read("empty.md")), "- one\n\n- two\n");

        let err = append(&tool, Some("lf"), " \n").await.unwrap_err();
        assert!(matches!(err, CaveError::InvalidArguments(_)), "{err:?}");
        assert!(pending_of(&cave).lock().is_empty());
    }

    #[tokio::test]
    async fn append_note_stages_on_the_staged_body() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("empty.md"), "").unwrap();
        std::fs::write(dir.path().join("crlf.md"), "# Log\r\n").unwrap();
        let raw = "---\ntags: [a]\n---\n# Log\n";
        std::fs::write(dir.path().join("lf.md"), raw).unwrap();
        let cave = shared_cave(crate::cave::Cave::open(dir.path().to_path_buf()).unwrap());
        let tool = AppendNoteTool {
            cave: cave.clone(),
            review: ReviewPolicy::new(true, None),
            index: IndexUpdates::default(),
        };
        let pending = pending_of(&cave);

        let output = append(&tool, Some("lf"), "- one").await.unwrap();
        assert!(output.staged);
        let json = serde_json::to_value(&output).unwrap();
        assert_eq!(json["staged"], serde_json::Value::Bool(true));
        // The second append builds on the first one's staged body.
        append(&tool, Some("lf"), "- two").await.unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("lf.md")).unwrap(),
            raw
        );
        assert_eq!(pending.lock().base("lf").as_deref(), Some("# Log\n"));
        assert_eq!(
            pending.lock().staged_body("lf").as_deref(),
            Some("# Log\n\n- one\n\n- two\n")
        );

        append(&tool, Some("empty"), "- one").await.unwrap();
        assert_eq!(
            pending.lock().staged_body("empty").as_deref(),
            Some("- one\n")
        );
        append(&tool, Some("crlf"), "- one").await.unwrap();
        assert_eq!(
            pending.lock().staged_body("crlf").as_deref(),
            Some("# Log\r\n\r\n- one\r\n")
        );
    }

    /// A cave of `files` (path, body) with the brain folder `Brain`.
    fn brain_cave(files: &[&str]) -> (tempfile::TempDir, SharedCave, ReviewPolicy) {
        let dir = tempfile::tempdir().unwrap();
        for name in files {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "Body\n").unwrap();
        }
        let cave = shared_cave(crate::cave::Cave::open(dir.path().to_path_buf()).unwrap());
        (dir, cave, ReviewPolicy::new(true, Some("Brain")))
    }

    #[tokio::test]
    async fn the_body_tools_write_brain_notes_and_stage_the_others() {
        let (dir, cave, review) = brain_cave(&[
            "Brain/Volvo.md",
            "brain/teams/Platform.md",
            "Brainstorm/Ideas.md",
            "Brain.md",
            "Journal.md",
        ]);
        let edit = EditNoteTool {
            cave: cave.clone(),
            review: review.clone(),
            index: IndexUpdates::default(),
        };
        let append = AppendNoteTool {
            cave: cave.clone(),
            review: review.clone(),
            index: IndexUpdates::default(),
        };
        let update = UpdateNoteTool {
            cave: cave.clone(),
            review,
            index: IndexUpdates::default(),
        };
        let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();
        let edit_args = |slug: &str| EditNoteArgs {
            slug: Some(slug.to_string()),
            old_text: "Body".to_string(),
            new_text: "Edited".to_string(),
        };

        // In the brain (the folder's name matched case-insensitively, at
        // any depth): written at once.
        let ctx = &mut ToolContext::default();
        let output = edit.call(ctx, edit_args("volvo")).await.unwrap();
        assert!(!output.staged);
        let json = serde_json::to_value(&output).unwrap();
        assert_eq!(json["staged"], serde_json::Value::Bool(false));
        assert_eq!(read("Brain/Volvo.md"), "Edited\n");
        let output = append
            .call(
                ctx,
                AppendNoteArgs {
                    slug: Some("Platform".to_string()),
                    text: "- more".to_string(),
                },
            )
            .await
            .unwrap();
        assert!(!output.staged);
        assert_eq!(read("brain/teams/Platform.md"), "Body\n\n- more\n");
        let output = update
            .call(
                ctx,
                UpdateNoteArgs {
                    slug: "Volvo".to_string(),
                    content: Some("Rewritten\n".to_string()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(!output.staged);
        assert_eq!(read("Brain/Volvo.md"), "Rewritten\n");

        // Elsewhere in the same run, `Brainstorm/` and `Brain.md` included:
        // staged as without a brain.
        for slug in ["Journal", "Ideas", "Brain"] {
            let output = edit.call(ctx, edit_args(slug)).await.unwrap();
            assert!(output.staged, "{slug}");
        }
        let output = append
            .call(
                ctx,
                AppendNoteArgs {
                    slug: Some("Journal".to_string()),
                    text: "- more".to_string(),
                },
            )
            .await
            .unwrap();
        assert!(output.staged);
        assert_eq!(read("Journal.md"), "Body\n");
        assert_eq!(read("Brainstorm/Ideas.md"), "Body\n");
        assert_eq!(read("Brain.md"), "Body\n");
        let pending = pending_of(&cave);
        assert_eq!(
            pending.lock().staged_body("Journal").as_deref(),
            Some("Edited\n\n- more\n")
        );
        assert!(!pending.lock().contains("Volvo"));
        assert!(!pending.lock().contains("Platform"));
    }

    #[tokio::test]
    async fn a_staged_note_stays_staged_in_the_brain() {
        let (dir, cave, review) = brain_cave(&["Volvo.md"]);
        // Staged while outside the brain…
        let staging = EditNoteTool {
            cave: cave.clone(),
            review: review.clone(),
            index: IndexUpdates::default(),
        };
        staging
            .call(
                &mut ToolContext::default(),
                EditNoteArgs {
                    slug: Some("Volvo".to_string()),
                    old_text: "Body".to_string(),
                    new_text: "One".to_string(),
                },
            )
            .await
            .unwrap();
        // …then moved into it: the next edits still merge into the staged
        // body instead of writing.
        std::fs::create_dir_all(dir.path().join("Brain")).unwrap();
        cave.lock()
            .as_mut()
            .unwrap()
            .relocate_note("Volvo", None, Some(std::path::Path::new("Brain")))
            .unwrap();
        let output = staging
            .call(
                &mut ToolContext::default(),
                EditNoteArgs {
                    slug: Some("Volvo".to_string()),
                    old_text: "One".to_string(),
                    new_text: "Two".to_string(),
                },
            )
            .await
            .unwrap();
        assert!(output.staged);
        let output = UpdateNoteTool {
            cave: cave.clone(),
            review,
            index: IndexUpdates::default(),
        }
        .call(
            &mut ToolContext::default(),
            UpdateNoteArgs {
                slug: "Volvo".to_string(),
                content: Some("Three\n".to_string()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(output.staged);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("Brain/Volvo.md")).unwrap(),
            "Body\n"
        );
        let pending = pending_of(&cave);
        assert_eq!(pending.lock().base("Volvo").as_deref(), Some("Body\n"));
        assert_eq!(
            pending.lock().staged_body("Volvo").as_deref(),
            Some("Three\n")
        );
    }

    #[tokio::test]
    async fn the_descriptions_name_the_brain_folder() {
        let (_dir, cave, review) = brain_cave(&[]);
        let with_brain = [
            EditNoteTool {
                cave: cave.clone(),
                review: review.clone(),
                index: IndexUpdates::default(),
            }
            .description(),
            AppendNoteTool {
                cave: cave.clone(),
                review: review.clone(),
                index: IndexUpdates::default(),
            }
            .description(),
            UpdateNoteTool {
                cave: cave.clone(),
                review,
                index: IndexUpdates::default(),
            }
            .description(),
        ];
        for description in with_brain {
            assert!(description.contains("staged for the user's review"));
            assert!(
                description.contains("brain folder \"Brain\""),
                "{description}"
            );
        }
        let without = EditNoteTool {
            cave: cave.clone(),
            review: ReviewPolicy::new(true, None),
            index: IndexUpdates::default(),
        }
        .description();
        assert!(!without.contains("brain"), "{without}");
        // With the review off nothing is staged, so neither is said.
        let off = EditNoteTool {
            cave,
            review: ReviewPolicy::new(false, Some("Brain")),
            index: IndexUpdates::default(),
        }
        .description();
        assert!(!off.contains("staged"), "{off}");
        assert!(!off.contains("brain"), "{off}");
    }

    #[tokio::test]
    async fn open_daily_note_tool_accepts_a_date() {
        let dir = tempfile::tempdir().unwrap();
        let cave = crate::cave::Cave::open(dir.path().to_path_buf()).unwrap();
        cave.ensure_config().unwrap();
        let tool = OpenDailyNoteTool {
            cave: shared_cave(cave),
            index: IndexUpdates::default(),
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
            index: IndexUpdates::default(),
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
