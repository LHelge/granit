//! The tools that reorganise the cave: `move_note` (rename, move or both;
//! links to the note are rewritten), `delete_note`, `create_folder`,
//! `move_folder` and `delete_folder`. All are mutating, so Ask mode has
//! none of them. The two deletes wait for the user's approval before they
//! run (`agent::approval`); the tools themselves do not ask.

use rig_core::tool::{Tool, ToolContext, ToolExecutionError};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::{model_error, on_cave, IndexUpdates, SharedCave};
use crate::cave::CaveError;

/// A folder argument as a cave path: `None` when it was not given, an empty
/// path (the cave root) for `""` or `/`, else the path without surrounding
/// `/`.
fn folder_arg(folder: Option<&str>) -> Option<PathBuf> {
    folder.map(|f| PathBuf::from(f.trim().trim_matches('/')))
}

// ── move_note ──────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct MoveNoteArgs {
    /// The slug of the note to move or rename.
    slug: String,
    /// The note's new name (becomes its slug).
    #[serde(default)]
    new_name: Option<String>,
    /// The folder it goes to; `""` is the cave root.
    #[serde(default)]
    folder: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct MoveNoteOutput {
    old_slug: String,
    slug: String,
    relative_path: String,
}

pub(super) struct MoveNoteTool {
    pub(super) cave: SharedCave,
    /// Told about a renamed note (its old and new slug) and the notes whose
    /// links to it were rewritten.
    pub(super) index: IndexUpdates,
}

impl Tool for MoveNoteTool {
    const NAME: &'static str = "move_note";
    type Error = CaveError;
    type Args = MoveNoteArgs;
    type Output = MoveNoteOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        "Rename a note, move it to another folder, or both in one call. Pass new_name to rename \
         it (links to it are updated), folder to move it (\"\" for the cave root), or both. \
         Omitted arguments keep the note's name or folder."
            .to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "slug": {
                    "type": "string",
                    "description": "The slug (filename without .md) of the note"
                },
                "new_name": {
                    "type": "string",
                    "description": "The note's new name (becomes its slug); omit to keep the name"
                },
                "folder": {
                    "type": "string",
                    "description": "Target folder path relative to the cave root (\"\" for the cave root); omit to keep the folder"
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
        let new_name = args
            .new_name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string);
        let folder = folder_arg(args.folder.as_deref());
        if new_name.is_none() && folder.is_none() {
            return Err(CaveError::InvalidArguments(
                "move_note needs new_name (to rename the note), folder (to move it; \"\" is \
                 the cave root) or both"
                    .to_string(),
            ));
        }
        let (output, rewritten) = on_cave(&self.cave, move |cave| {
            let slug = cave.resolve_slug(&args.slug)?;
            // A rename rewrites the links to the note in these notes.
            let linking = cave.backlink_slugs(&slug).unwrap_or_default();
            let meta = cave.relocate_note(&slug, new_name.as_deref(), folder.as_deref())?;
            Ok((
                MoveNoteOutput {
                    old_slug: slug,
                    slug: meta.slug,
                    relative_path: meta.relative_path,
                },
                linking,
            ))
        })
        .await?;
        // A move keeps the slug and the file, which is all the index knows
        // of a note; a rename re-keys it.
        if output.slug != output.old_slug {
            self.index.removed([output.old_slug.as_str()]);
            self.index.changed([output.slug.as_str()]);
            self.index.changed(rewritten);
        }
        Ok(output)
    }
}

// ── delete_note ────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct DeleteNoteArgs {
    /// The slug of the note to delete.
    slug: String,
}

#[derive(Serialize)]
pub struct DeleteNoteOutput {
    deleted: String,
}

pub(super) struct DeleteNoteTool {
    pub(super) cave: SharedCave,
    /// Told about the deleted note.
    pub(super) index: IndexUpdates,
}

impl Tool for DeleteNoteTool {
    const NAME: &'static str = "delete_note";
    type Error = CaveError;
    type Args = DeleteNoteArgs;
    type Output = DeleteNoteOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        "Delete a note from the cave by its slug".to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "slug": {
                    "type": "string",
                    "description": "The slug (filename without .md) of the note to delete"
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
        let output = on_cave(&self.cave, move |cave| {
            let slug = cave.resolve_slug(&args.slug)?;
            cave.delete_note(&slug)?;
            Ok(DeleteNoteOutput { deleted: slug })
        })
        .await?;
        self.index.removed([output.deleted.as_str()]);
        Ok(output)
    }
}

// ── create_folder ──────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct CreateFolderArgs {
    /// Relative path of the folder to create (e.g. "projects" or "notes/2026").
    path: String,
}

#[derive(Serialize)]
pub struct CreateFolderOutput {
    created: String,
}

pub(super) struct CreateFolderTool {
    pub(super) cave: SharedCave,
}

impl Tool for CreateFolderTool {
    const NAME: &'static str = "create_folder";
    type Error = CaveError;
    type Args = CreateFolderArgs;
    type Output = CreateFolderOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        "Create a new folder (subdirectory) in the cave".to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Relative path of the folder to create (e.g. \"projects\" or \"notes/2026\")"
                }
            },
            "required": ["path"]
        })
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        on_cave(&self.cave, move |cave| {
            cave.create_folder(Path::new(&args.path))?;
            Ok(CreateFolderOutput { created: args.path })
        })
        .await
    }
}

// ── move_folder ────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct MoveFolderArgs {
    /// Relative path of the folder to move or rename.
    path: String,
    /// The folder's new name (just the name, not a path).
    #[serde(default)]
    new_name: Option<String>,
    /// The folder it goes into; `""` is the cave root.
    #[serde(default)]
    parent: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct MoveFolderOutput {
    old_path: String,
    new_path: String,
}

pub(super) struct MoveFolderTool {
    pub(super) cave: SharedCave,
}

impl Tool for MoveFolderTool {
    const NAME: &'static str = "move_folder";
    type Error = CaveError;
    type Args = MoveFolderArgs;
    type Output = MoveFolderOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        "Rename a folder, move it under another parent folder, or both in one call. Pass \
         new_name to rename it, parent to move it (\"\" for the cave root), or both. The notes \
         inside move with it."
            .to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Relative path of the folder"
                },
                "new_name": {
                    "type": "string",
                    "description": "The folder's new name (just the name, not a path); omit to keep the name"
                },
                "parent": {
                    "type": "string",
                    "description": "The parent folder to move it into (relative path, \"\" for the cave root); omit to keep the parent"
                }
            },
            "required": ["path"]
        })
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        let new_name = args
            .new_name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string);
        let parent = folder_arg(args.parent.as_deref());
        if new_name.is_none() && parent.is_none() {
            return Err(CaveError::InvalidArguments(
                "move_folder needs new_name (to rename the folder), parent (to move it; \"\" \
                 is the cave root) or both"
                    .to_string(),
            ));
        }
        let old_path = args.path.trim().trim_matches('/').to_string();
        on_cave(&self.cave, move |cave| {
            let new_path =
                cave.relocate_folder(Path::new(&old_path), new_name.as_deref(), parent.as_deref())?;
            Ok(MoveFolderOutput { old_path, new_path })
        })
        .await
    }
}

// ── delete_folder ──────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct DeleteFolderArgs {
    /// Relative path of the folder to delete.
    path: String,
}

#[derive(Serialize)]
pub struct DeleteFolderOutput {
    deleted: String,
}

pub(super) struct DeleteFolderTool {
    pub(super) cave: SharedCave,
    /// Told about the notes deleted with the folder.
    pub(super) index: IndexUpdates,
}

impl Tool for DeleteFolderTool {
    const NAME: &'static str = "delete_folder";
    type Error = CaveError;
    type Args = DeleteFolderArgs;
    type Output = DeleteFolderOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        "Delete a folder and all notes within it from the cave".to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Relative path of the folder to delete"
                }
            },
            "required": ["path"]
        })
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        let (output, removed) = on_cave(&self.cave, move |cave| {
            let before: HashSet<String> = cave.note_paths().keys().cloned().collect();
            cave.delete_folder(Path::new(&args.path))?;
            let removed: Vec<String> = before
                .into_iter()
                .filter(|slug| !cave.note_paths().contains_key(slug))
                .collect();
            Ok((DeleteFolderOutput { deleted: args.path }, removed))
        })
        .await?;
        self.index.removed(removed);
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::with_shared_cave;
    use parking_lot::Mutex;
    use std::sync::Arc;

    fn cave_with(files: &[(&str, &str)], folders: &[&str]) -> (tempfile::TempDir, SharedCave) {
        let dir = tempfile::tempdir().unwrap();
        for folder in folders {
            std::fs::create_dir_all(dir.path().join(folder)).unwrap();
        }
        for (name, text) in files {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let cave = crate::cave::Cave::open(dir.path().to_path_buf()).unwrap();
        (dir, Arc::new(Mutex::new(Some(cave))))
    }

    async fn move_note(
        cave: &SharedCave,
        args: serde_json::Value,
    ) -> Result<MoveNoteOutput, CaveError> {
        let tool = MoveNoteTool {
            cave: cave.clone(),
            index: IndexUpdates::default(),
        };
        let args = serde_json::from_value(args).unwrap();
        tool.call(&mut ToolContext::default(), args).await
    }

    async fn move_folder(
        cave: &SharedCave,
        args: serde_json::Value,
    ) -> Result<MoveFolderOutput, CaveError> {
        let tool = MoveFolderTool { cave: cave.clone() };
        let args = serde_json::from_value(args).unwrap();
        tool.call(&mut ToolContext::default(), args).await
    }

    #[tokio::test]
    async fn move_note_renames_and_rewrites_links() {
        let (dir, cave) = cave_with(&[("old.md", "x"), ("links.md", "See [[old]].\n")], &[]);
        let output = move_note(&cave, json!({ "slug": "OLD", "new_name": "new" }))
            .await
            .unwrap();
        assert_eq!(output.old_slug, "old");
        assert_eq!(output.slug, "new");
        assert_eq!(output.relative_path, "new.md");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("links.md")).unwrap(),
            "See [[new]].\n"
        );
    }

    #[tokio::test]
    async fn move_note_moves_to_a_folder_and_back_to_the_root() {
        let (dir, cave) = cave_with(&[("note.md", "x")], &["projects"]);
        let output = move_note(&cave, json!({ "slug": "note", "folder": "projects" }))
            .await
            .unwrap();
        assert_eq!(output.relative_path, "projects/note.md");
        let output = move_note(&cave, json!({ "slug": "note", "folder": "" }))
            .await
            .unwrap();
        assert_eq!(output.relative_path, "note.md");
        assert!(dir.path().join("note.md").exists());
    }

    #[tokio::test]
    async fn move_note_renames_and_moves_at_once_keeping_staged_edits() {
        let (dir, cave) = cave_with(&[("draft.md", "Body\n")], &["done"]);
        with_shared_cave(&cave, |cave| cave.stage_note_body("draft", "Body\nMore\n")).unwrap();
        let output = move_note(
            &cave,
            json!({ "slug": "draft", "new_name": "final", "folder": "done" }),
        )
        .await
        .unwrap();
        assert_eq!(output.relative_path, "done/final.md");
        assert!(dir.path().join("done/final.md").exists());
        let staged = with_shared_cave(&cave, |cave| cave.staged_or_disk_body("final")).unwrap();
        assert_eq!(staged, "Body\nMore\n");
    }

    #[tokio::test]
    async fn move_note_without_a_change_says_what_to_pass() {
        let (_dir, cave) = cave_with(&[("note.md", "x")], &[]);
        let error = move_note(&cave, json!({ "slug": "note" }))
            .await
            .unwrap_err();
        let message = error.to_string();
        assert!(matches!(error, CaveError::InvalidArguments(_)));
        assert!(
            message.contains("new_name") && message.contains("folder"),
            "{message}"
        );
        let error = move_note(&cave, json!({ "slug": "note", "new_name": " " }))
            .await
            .unwrap_err();
        assert!(matches!(error, CaveError::InvalidArguments(_)));
    }

    #[tokio::test]
    async fn move_folder_renames_moves_or_both() {
        let (dir, cave) = cave_with(&[("a/inner/note.md", "x")], &["b"]);
        let output = move_folder(&cave, json!({ "path": "a/inner", "new_name": "renamed" }))
            .await
            .unwrap();
        assert_eq!(output.old_path, "a/inner");
        assert_eq!(output.new_path, "a/renamed");
        let output = move_folder(&cave, json!({ "path": "a/renamed", "parent": "b" }))
            .await
            .unwrap();
        assert_eq!(output.new_path, "b/renamed");
        let output = move_folder(
            &cave,
            json!({ "path": "b/renamed", "new_name": "top", "parent": "" }),
        )
        .await
        .unwrap();
        assert_eq!(output.new_path, "top");
        assert!(dir.path().join("top/note.md").exists());
        let note_dir = with_shared_cave(&cave, |cave| cave.note_dir("note")).unwrap();
        assert_eq!(note_dir, "top");
    }

    #[tokio::test]
    async fn move_folder_without_a_change_says_what_to_pass() {
        let (_dir, cave) = cave_with(&[], &["a"]);
        let error = move_folder(&cave, json!({ "path": "a" }))
            .await
            .unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains("new_name") && message.contains("parent"),
            "{message}"
        );
    }
}
