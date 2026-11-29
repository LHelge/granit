use rig_core::tool::{Tool, ToolContext, ToolExecutionError};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{model_error, with_shared_cave, SharedCave};
use crate::cave::{CaveError, NoteFilter, NoteSort};

/// How many notes `list_notes` returns without a `limit`.
pub const LIST_NOTES_LIMIT: usize = 200;
/// How many matching notes `search_content` returns without a `limit`.
pub const SEARCH_CONTENT_LIMIT: usize = 50;
/// The largest `limit` either tool accepts; a larger one is lowered to it.
pub const MAX_LIMIT: usize = 1000;

/// A requested `limit`, or `default`, kept within 1 ..= [`MAX_LIMIT`].
fn bounded(limit: Option<usize>, default: usize) -> usize {
    limit.unwrap_or(default).clamp(1, MAX_LIMIT)
}

// ── list_notes ─────────────────────────────────────────────────────

/// The order of `list_notes`.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ListNotesSort {
    #[default]
    Name,
    Modified,
}

#[derive(Debug, Default, Deserialize)]
pub struct ListNotesArgs {
    /// A case-insensitive substring of the slug.
    #[serde(default)]
    query: Option<String>,
    /// Only notes in this folder or below it.
    #[serde(default)]
    folder: Option<String>,
    /// Only notes carrying this tag.
    #[serde(default)]
    tag: Option<String>,
    #[serde(default)]
    sort: ListNotesSort,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct ListNotesOutput {
    notes: Vec<NoteEntry>,
    /// How many notes matched, of which `notes` are the first.
    total: usize,
    /// More notes matched than are listed: narrow the call or raise `limit`.
    truncated: bool,
}

#[derive(Debug, Serialize)]
struct NoteEntry {
    slug: String,
    relative_path: String,
    /// The day the note was last modified (local time, `YYYY-MM-DD`).
    #[serde(skip_serializing_if = "Option::is_none")]
    modified: Option<String>,
    tags: Vec<String>,
}

pub struct ListNotesTool {
    pub cave: SharedCave,
}

impl Tool for ListNotesTool {
    const NAME: &'static str = "list_notes";
    type Error = CaveError;
    type Args = ListNotesArgs;
    type Output = ListNotesOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        format!(
            "List the notes of the cave with their slug, path, last-modified date and tags \
             (frontmatter tags and #tags in the text, lowercase). \
             Without arguments it lists every note by name; narrow it with query (part of the \
             note's name), folder (that folder and its subfolders) and tag, which combine. \
             sort \"modified\" lists the most recently changed notes first (e.g. what was worked \
             on this week). At most limit notes are listed (default {LIST_NOTES_LIMIT}); total \
             says how many matched and truncated whether some were left out. To search inside \
             note text use search_content."
        )
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "Only notes whose name (slug) contains this text, case-insensitive"
                },
                "folder": {
                    "type": "string",
                    "description": "Only notes in this folder (relative path from the cave root) or its subfolders"
                },
                "tag": {
                    "type": "string",
                    "description": "Only notes carrying this tag, in their frontmatter or as a #tag in their text"
                },
                "sort": {
                    "type": "string",
                    "enum": ["name", "modified"],
                    "description": "\"name\" (default) or \"modified\" (newest first)"
                },
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_LIMIT,
                    "description": format!("The most notes to list (default {LIST_NOTES_LIMIT})")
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
        let filter = NoteFilter {
            query: args.query.as_deref(),
            folder: args.folder.as_deref(),
            tag: args.tag.as_deref(),
        };
        let sort = match args.sort {
            ListNotesSort::Name => NoteSort::Name,
            ListNotesSort::Modified => NoteSort::Modified,
        };
        let limit = bounded(args.limit, LIST_NOTES_LIMIT);
        with_shared_cave(&self.cave, |cave| {
            let listing = cave.find_notes(filter, sort, limit)?;
            let truncated = listing.truncated();
            Ok(ListNotesOutput {
                total: listing.total,
                truncated,
                notes: listing
                    .notes
                    .into_iter()
                    .map(|n| NoteEntry {
                        slug: n.slug,
                        relative_path: n.relative_path,
                        modified: n.modified.map(|at| {
                            at.with_timezone(&chrono::Local)
                                .format("%Y-%m-%d")
                                .to_string()
                        }),
                        tags: n.tags,
                    })
                    .collect(),
            })
        })
    }
}

// ── list_folders ───────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct ListFoldersArgs {}

#[derive(Serialize)]
pub struct ListFoldersOutput {
    folders: Vec<String>,
}

pub struct ListFoldersTool {
    pub cave: SharedCave,
}

impl Tool for ListFoldersTool {
    const NAME: &'static str = "list_folders";
    type Error = CaveError;
    type Args = ListFoldersArgs;
    type Output = ListFoldersOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        "List all folders in the cave (relative paths from cave root)".to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {},
            "required": []
        })
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        _args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        with_shared_cave(&self.cave, |cave| {
            let folders = cave.list_folders()?;
            Ok(ListFoldersOutput { folders })
        })
    }
}

// ── search_content ─────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct SearchContentArgs {
    /// Search query to match against note body text (case-insensitive substring match).
    query: String,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct SearchContentOutput {
    matches: Vec<ContentHit>,
    /// How many notes matched, of which `matches` are the first by name.
    total: usize,
    /// More notes matched than are listed.
    truncated: bool,
}

#[derive(Debug, Serialize)]
struct ContentHit {
    slug: String,
    snippets: Vec<String>,
}

pub struct SearchContentTool {
    pub cave: SharedCave,
}

impl Tool for SearchContentTool {
    const NAME: &'static str = "search_content";
    type Error = CaveError;
    type Args = SearchContentArgs;
    type Output = SearchContentOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        format!(
            "Search for text inside note bodies (case-insensitive full-text search). Returns the \
             matching notes by name, each with its matching lines, at most limit notes (default \
             {SEARCH_CONTENT_LIMIT}); total says how many notes matched and truncated whether \
             some were left out. To find notes by name, folder or tag use list_notes."
        )
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "Text to search for inside note bodies"
                },
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_LIMIT,
                    "description": format!("The most notes to return (default {SEARCH_CONTENT_LIMIT})")
                }
            },
            "required": ["query"]
        })
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        let limit = bounded(args.limit, SEARCH_CONTENT_LIMIT);
        with_shared_cave(&self.cave, |cave| {
            let search = cave.search_content_bounded(&args.query, limit)?;
            let truncated = search.truncated();
            Ok(SearchContentOutput {
                total: search.total,
                truncated,
                matches: search
                    .matches
                    .into_iter()
                    .map(|h| ContentHit {
                        slug: h.slug,
                        snippets: h.snippets,
                    })
                    .collect(),
            })
        })
    }
}

// ── list_tags ──────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct ListTagsArgs {}

#[derive(Debug, Serialize)]
pub struct ListTagsOutput {
    /// Tag name → the number of notes carrying it.
    tags: std::collections::BTreeMap<String, usize>,
}

pub struct ListTagsTool {
    pub cave: SharedCave,
}

impl Tool for ListTagsTool {
    const NAME: &'static str = "list_tags";
    type Error = CaveError;
    type Args = ListTagsArgs;
    type Output = ListTagsOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        "List all tags used in the cave, frontmatter tags and #tags written in note text alike, with the number of notes carrying each tag (tags are compared and listed in lowercase; a note with a tag in both places counts once). Use this to reuse existing tags instead of inventing new ones; list a tag's notes with list_notes and its tag argument."
            .to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {},
            "required": []
        })
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        _args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        with_shared_cave(&self.cave, |cave| {
            Ok(ListTagsOutput {
                tags: cave.tag_counts()?,
            })
        })
    }
}

// ── list_broken_links ──────────────────────────────────────────────

#[derive(Debug, Default, Deserialize)]
pub struct ListBrokenLinksArgs {
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct ListBrokenLinksOutput {
    links: Vec<BrokenLinkEntry>,
    /// How many broken targets there are, of which `links` are the first.
    total: usize,
    /// More broken targets exist than are listed.
    truncated: bool,
}

#[derive(Debug, Serialize)]
struct BrokenLinkEntry {
    /// The `[[target]]` that resolves to no note or heading anchor.
    target: String,
    /// The notes containing it.
    notes: Vec<String>,
}

pub struct ListBrokenLinksTool {
    pub cave: SharedCave,
}

impl Tool for ListBrokenLinksTool {
    const NAME: &'static str = "list_broken_links";
    type Error = CaveError;
    type Args = ListBrokenLinksArgs;
    type Output = ListBrokenLinksOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        format!(
            "List the wiki-link targets ([[target]]) that resolve to no note and no heading \
             anchor, by target, each with the slugs of the notes containing it. Targets differing \
             only in case count as one. At most limit targets are listed (default \
             {LIST_NOTES_LIMIT}); total says how many there are and truncated whether some were \
             left out. Fix one by creating the missing note or editing the links."
        )
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_LIMIT,
                    "description": format!("The most targets to list (default {LIST_NOTES_LIMIT})")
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
        let limit = bounded(args.limit, LIST_NOTES_LIMIT);
        with_shared_cave(&self.cave, |cave| {
            let broken = cave.broken_links();
            Ok(ListBrokenLinksOutput {
                total: broken.len(),
                truncated: broken.len() > limit,
                links: broken
                    .iter()
                    .take(limit)
                    .map(|link| BrokenLinkEntry {
                        target: link.target.clone(),
                        notes: link.sources.clone(),
                    })
                    .collect(),
            })
        })
    }
}

// ── list_templates ─────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct ListTemplatesArgs {}

#[derive(Debug, Serialize)]
pub struct ListTemplatesOutput {
    templates: Vec<String>,
}

pub struct ListTemplatesTool {
    pub cave: SharedCave,
}

impl Tool for ListTemplatesTool {
    const NAME: &'static str = "list_templates";
    type Error = CaveError;
    type Args = ListTemplatesArgs;
    type Output = ListTemplatesOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        "List the note templates available in the cave. Pass one of these slugs as the template argument of create_note to seed a new note from it."
            .to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {},
            "required": []
        })
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        _args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        with_shared_cave(&self.cave, |cave| {
            Ok(ListTemplatesOutput {
                templates: cave.list_templates()?.into_iter().map(|t| t.slug).collect(),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;
    use std::sync::Arc;

    fn cave_with(files: &[(&str, &str)]) -> (tempfile::TempDir, SharedCave) {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let cave = crate::cave::Cave::open(dir.path().to_path_buf()).unwrap();
        (dir, Arc::new(Mutex::new(Some(cave))))
    }

    async fn list(cave: &SharedCave, args: serde_json::Value) -> serde_json::Value {
        let tool = ListNotesTool { cave: cave.clone() };
        let args = serde_json::from_value(args).unwrap();
        let output = tool.call(&mut ToolContext::default(), args).await.unwrap();
        serde_json::to_value(output).unwrap()
    }

    fn slugs(output: &serde_json::Value) -> Vec<&str> {
        output["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["slug"].as_str().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn list_tags_tool_counts_the_notes_of_each_tag() {
        let (_dir, cave) = cave_with(&[
            ("a.md", "---\ntags: [projekt, viktigt]\n---\nA"),
            ("b.md", "---\ntags: [projekt]\n---\nB #projekt"),
            ("c.md", "Only in the text: #Viktigt"),
        ]);
        let tool = ListTagsTool { cave: cave.clone() };

        let output = tool
            .call(&mut ToolContext::default(), ListTagsArgs {})
            .await
            .unwrap();
        assert_eq!(
            serde_json::to_value(output).unwrap(),
            json!({ "tags": { "projekt": 2, "viktigt": 2 } })
        );
        let output = list(&cave, json!({ "tag": "viktigt" })).await;
        assert_eq!(slugs(&output), ["a", "c"]);
        assert_eq!(output["notes"][1]["tags"], json!(["viktigt"]));
    }

    #[tokio::test]
    async fn list_notes_without_arguments_lists_every_note_with_its_details() {
        let (_dir, cave) = cave_with(&[
            (
                "work/plan.md",
                "---\ntags: [work]\nmodified_at: 2026-11-20T12:00:00Z\n---\nPlan",
            ),
            ("Alpha.md", "No frontmatter"),
        ]);
        let output = list(&cave, json!({})).await;
        assert_eq!(slugs(&output), ["Alpha", "plan"]);
        assert_eq!(output["total"], 2);
        assert_eq!(output["truncated"], false);
        let plan = &output["notes"][1];
        assert_eq!(plan["relative_path"], "work/plan.md");
        assert_eq!(plan["tags"], json!(["work"]));
        let day = "2026-11-20T12:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap()
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d")
            .to_string();
        assert_eq!(plan["modified"], day.as_str());
        assert!(output["notes"][0]["modified"].is_string());
    }

    #[tokio::test]
    async fn list_notes_filters_by_query_folder_and_tag() {
        let (_dir, cave) = cave_with(&[
            ("work/Volvo.md", "---\ntags: [car]\n---\n"),
            ("work/deep/volvo-v70.md", "---\ntags: [car, old]\n---\n"),
            ("home/saab.md", "---\ntags: [car]\n---\n"),
            ("volvo-notes.md", ""),
        ]);
        assert_eq!(
            slugs(&list(&cave, json!({ "query": "VOLVO" })).await),
            ["Volvo", "volvo-notes", "volvo-v70"]
        );
        assert_eq!(
            slugs(&list(&cave, json!({ "folder": "work" })).await),
            ["Volvo", "volvo-v70"]
        );
        assert_eq!(
            slugs(&list(&cave, json!({ "tag": "car" })).await),
            ["saab", "Volvo", "volvo-v70"]
        );
        assert_eq!(
            slugs(
                &list(
                    &cave,
                    json!({ "query": "volvo", "folder": "work", "tag": "old" })
                )
                .await
            ),
            ["volvo-v70"]
        );
    }

    #[tokio::test]
    async fn list_notes_tells_the_model_about_a_missing_folder() {
        let (_dir, cave) = cave_with(&[("a.md", "")]);
        let tool = ListNotesTool { cave };
        let args = serde_json::from_value(json!({ "folder": "nope" })).unwrap();
        let error = tool
            .call(&mut ToolContext::default(), args)
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "Folder not found: nope");
    }

    #[tokio::test]
    async fn list_notes_sorts_by_modified_newest_first() {
        let (_dir, cave) = cave_with(&[
            ("old.md", "---\nmodified_at: 2025-01-01T12:00:00Z\n---\n"),
            ("new.md", "---\nmodified_at: 2026-11-28T12:00:00Z\n---\n"),
            ("mid.md", "---\nmodified_at: 2026-03-01T12:00:00Z\n---\n"),
        ]);
        assert_eq!(
            slugs(&list(&cave, json!({ "sort": "modified" })).await),
            ["new", "mid", "old"]
        );
        assert_eq!(
            slugs(&list(&cave, json!({ "sort": "name" })).await),
            ["mid", "new", "old"]
        );
        assert!(serde_json::from_value::<ListNotesArgs>(json!({ "sort": "size" })).is_err());
    }

    #[tokio::test]
    async fn list_notes_returns_the_first_200_by_name_of_a_large_cave() {
        let names: Vec<String> = (0..250).map(|i| format!("note-{i:03}.md")).collect();
        let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "")).collect();
        let (_dir, cave) = cave_with(&files);

        let output = list(&cave, json!({})).await;
        assert_eq!(output["notes"].as_array().unwrap().len(), LIST_NOTES_LIMIT);
        assert_eq!(output["total"], 250);
        assert_eq!(output["truncated"], true);
        assert_eq!(slugs(&output)[0], "note-000");
        assert_eq!(slugs(&output)[199], "note-199");

        let output = list(&cave, json!({ "limit": 5 })).await;
        assert_eq!(
            slugs(&output),
            ["note-000", "note-001", "note-002", "note-003", "note-004"]
        );
        assert_eq!(output["truncated"], true);
        let output = list(&cave, json!({ "limit": 0 })).await;
        assert_eq!(output["notes"].as_array().unwrap().len(), 1, "at least one");
        let output = list(&cave, json!({ "limit": 5000 })).await;
        assert_eq!(output["notes"].as_array().unwrap().len(), 250);
        assert_eq!(output["truncated"], false);
    }

    #[tokio::test]
    async fn list_broken_links_names_the_notes_using_each_target() {
        let (_dir, cave) = cave_with(&[
            ("a.md", "[[Gone]] [[b]] `[[in code]]`\n"),
            ("b.md", "[[gone|label]] [[Nowhere]] [[Nowhere]]\n"),
            ("c.md", "```\n[[fenced]]\n```\n"),
        ]);
        let tool = ListBrokenLinksTool { cave };
        let call = |args: serde_json::Value| {
            let args = serde_json::from_value(args).unwrap();
            let tool = &tool;
            async move {
                let output = tool.call(&mut ToolContext::default(), args).await;
                serde_json::to_value(output.unwrap()).unwrap()
            }
        };

        assert_eq!(
            call(json!({})).await,
            json!({
                "links": [
                    { "target": "Gone", "notes": ["a", "b"] },
                    { "target": "Nowhere", "notes": ["b"] },
                ],
                "total": 2,
                "truncated": false,
            })
        );
        let output = call(json!({ "limit": 1 })).await;
        assert_eq!(output["links"].as_array().unwrap().len(), 1);
        assert_eq!(output["total"], 2);
        assert_eq!(output["truncated"], true);
    }

    #[tokio::test]
    async fn search_content_is_bounded_by_its_limit() {
        let names: Vec<String> = (0..60).map(|i| format!("n-{i:02}.md")).collect();
        let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "needle\n")).collect();
        let (_dir, cave) = cave_with(&files);
        let tool = SearchContentTool { cave };
        async fn run(tool: &SearchContentTool, args: serde_json::Value) -> serde_json::Value {
            let args = serde_json::from_value(args).unwrap();
            let output = tool.call(&mut ToolContext::default(), args).await;
            serde_json::to_value(output.unwrap()).unwrap()
        }
        let search = |args| run(&tool, args);

        let output = search(json!({ "query": "needle" })).await;
        assert_eq!(
            output["matches"].as_array().unwrap().len(),
            SEARCH_CONTENT_LIMIT
        );
        assert_eq!(output["matches"][0]["slug"], "n-00");
        assert_eq!(output["matches"][0]["snippets"], json!(["needle"]));
        assert_eq!(output["total"], 60);
        assert_eq!(output["truncated"], true);

        let output = search(json!({ "query": "needle", "limit": 100 })).await;
        assert_eq!(output["matches"].as_array().unwrap().len(), 60);
        assert_eq!(output["truncated"], false);
    }
}
