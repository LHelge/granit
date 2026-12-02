//! `read_note`: a note's body, whole or a window of its lines, with what
//! the model needs beside it (tags, favorite, icon, dates, backlinks and
//! headings with their line numbers). A note with staged edits is read as
//! staged, with a notice saying so, so the agent builds on its own
//! unreviewed changes. Without a slug it reads the note open in the editor.

use rig_core::tool::{Tool, ToolContext, ToolExecutionError};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{model_error, on_cave, SharedCave};
use crate::cave::CaveError;
use crate::markdown::Markdown;

/// How many body lines `read_note` returns without a `limit`, and the most
/// it returns with one.
const READ_NOTE_LIMIT: usize = 2000;

// ── read_note ──────────────────────────────────────────────────────

#[derive(Debug, Default, Deserialize)]
pub struct ReadNoteArgs {
    /// The slug (filename without .md extension) of the note to read.
    /// If omitted, reads the note currently open in the editor.
    #[serde(default)]
    slug: Option<String>,
    /// The first body line to return, 1-based.
    #[serde(default)]
    offset: Option<usize>,
    /// How many lines to return.
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct ReadNoteOutput {
    slug: String,
    relative_path: String,
    /// Every tag of the note: the frontmatter tags, then the inline `#tags`
    /// of the whole body `content` is a window of, the staged one when
    /// staged (normalized, no duplicates).
    tags: Vec<String>,
    favorite: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    /// `created_at`, local time (`YYYY-MM-DD HH:MM:SS`).
    #[serde(skip_serializing_if = "Option::is_none")]
    created: Option<String>,
    /// `modified_at`, local time.
    #[serde(skip_serializing_if = "Option::is_none")]
    modified: Option<String>,
    backlinks: Vec<String>,
    /// Every heading of the body with its 1-based body line, to pass as
    /// `offset`.
    headings: Vec<HeadingEntry>,
    /// The body's line count (frontmatter excluded).
    total_lines: usize,
    /// `content` is not the whole body.
    truncated: bool,
    /// The requested lines of the body (all of it up to [`READ_NOTE_LIMIT`]
    /// lines by default), byte for byte.
    content: String,
    /// `content` is the agent's staged body, awaiting the user's review.
    staged: bool,
    /// Says what `staged` means and which lines were shown, when either
    /// needs saying.
    #[serde(skip_serializing_if = "Option::is_none")]
    notice: Option<String>,
}

#[derive(Debug, Serialize)]
struct HeadingEntry {
    level: u8,
    text: String,
    line: usize,
}

/// What `read_note` tells the model about a note with staged edits.
const STAGED_NOTICE: &str = "This note has unreviewed changes: content is your staged version, which the user has not kept yet; the note on disk still has the earlier text.";

/// A window of a body's lines (see [`line_window`]).
#[derive(Debug, PartialEq, Eq)]
struct LineWindow<'a> {
    text: &'a str,
    /// The 1-based line the window starts at.
    first: usize,
    /// How many lines it holds.
    shown: usize,
    /// How many lines the body has.
    total: usize,
}

impl LineWindow<'_> {
    /// The window leaves lines of the body out.
    fn truncated(&self) -> bool {
        self.shown < self.total
    }

    /// What the model is told about the window, when it is not the body.
    fn notice(&self) -> Option<String> {
        let LineWindow {
            first,
            shown,
            total,
            ..
        } = *self;
        if first > total && first > 1 {
            return Some(format!(
                "The note has {total} lines; offset {first} is past its end."
            ));
        }
        if !self.truncated() {
            return None;
        }
        if shown == 0 {
            return Some(format!(
                "No lines shown (limit 0); the note has {total} lines."
            ));
        }
        let last = first + shown - 1;
        let mut notice = format!("Showing lines {first}–{last} of {total}.");
        if last < total {
            notice.push_str(&format!(
                " To read on, call read_note with offset {}.",
                last + 1
            ));
        }
        Some(notice)
    }
}

/// The byte offsets where the lines of `body` start: split on `\n`, a
/// trailing newline starting no line of its own (an empty body has none).
fn line_starts(body: &str) -> Vec<usize> {
    if body.is_empty() {
        return Vec::new();
    }
    std::iter::once(0)
        .chain(
            body.match_indices('\n')
                .map(|(at, _)| at + 1)
                .filter(|start| *start < body.len()),
        )
        .collect()
}

/// The lines of `body` from the 1-based `offset` (default 1, 0 counts as
/// 1), at most `limit` of them (default and at most [`READ_NOTE_LIMIT`]).
/// The text keeps its line endings, CRLF included.
fn line_window<'a>(
    body: &'a str,
    starts: &[usize],
    offset: Option<usize>,
    limit: Option<usize>,
) -> LineWindow<'a> {
    let total = starts.len();
    let first = offset.unwrap_or(1).max(1);
    let limit = limit.unwrap_or(READ_NOTE_LIMIT).min(READ_NOTE_LIMIT);
    let start = first - 1;
    if start >= total {
        return LineWindow {
            text: "",
            first,
            shown: 0,
            total,
        };
    }
    let end = start.saturating_add(limit).min(total);
    let to = starts.get(end).copied().unwrap_or(body.len());
    LineWindow {
        text: &body[starts[start]..to],
        first,
        shown: end - start,
        total,
    }
}

pub(super) struct ReadNoteTool {
    pub(super) cave: SharedCave,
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
        format!(
            "Read a note: its body (markdown without frontmatter), its tags (the frontmatter \
             tags and the #tags written in its text), favorite flag, icon, \
             created and modified dates, the slugs of notes linking to it, and its headings with \
             their line numbers. Pass a slug (filename without .md), or omit it to read the note \
             open in the editor. The body is returned up to {READ_NOTE_LIMIT} lines; total_lines \
             is its length and truncated says lines were left out. Read a part of a long note with \
             offset (the first line, 1-based, e.g. a heading's line) and limit (how many lines). \
             edit_note works on text, so a partial read is enough to edit a part."
        )
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "slug": {
                    "type": "string",
                    "description": "The slug (filename without .md) of the note to read. Omit to read the active note."
                },
                "offset": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "The first body line to return, 1-based (default 1)"
                },
                "limit": {
                    "type": "integer",
                    "minimum": 0,
                    "maximum": READ_NOTE_LIMIT,
                    "description": format!("How many lines to return (default and at most {READ_NOTE_LIMIT})")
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
            let slug = cave.resolve_slug_or_active(args.slug.as_deref())?;
            let note = cave.read_note(&slug)?;
            let header = cave.note_header(&slug)?;
            let staged = cave.pending_edits().lock().staged_body(&slug);
            let is_staged = staged.is_some();
            let body = staged.unwrap_or(note.content);

            let starts = line_starts(&body);
            let markdown = Markdown::body_only(&body);
            let headings = markdown
                .headings()
                .into_iter()
                .map(|heading| HeadingEntry {
                    level: heading.level,
                    text: heading.text,
                    line: starts.partition_point(|start| *start <= heading.range.start),
                })
                .collect();
            let window = line_window(&body, &starts, args.offset, args.limit);
            let notice = [
                is_staged.then(|| STAGED_NOTICE.to_string()),
                window.notice(),
            ]
            .into_iter()
            .flatten()
            .reduce(|a, b| format!("{a} {b}"));

            Ok(ReadNoteOutput {
                slug: note.meta.slug,
                relative_path: note.meta.relative_path,
                tags: markdown.merge_tags(&header.tags),
                favorite: header.favorite,
                icon: header.icon,
                created: header.stats.created_display,
                modified: header.stats.modified_display,
                backlinks: header.backlinks.into_iter().map(|meta| meta.slug).collect(),
                headings,
                total_lines: window.total,
                truncated: window.truncated(),
                content: window.text.to_string(),
                staged: is_staged,
                notice,
            })
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::with_shared_cave;
    use parking_lot::Mutex;
    use std::sync::Arc;

    fn shared_cave(cave: crate::cave::Cave) -> SharedCave {
        Arc::new(Mutex::new(Some(cave)))
    }

    fn cave_with(files: &[(&str, &str)]) -> (tempfile::TempDir, SharedCave) {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        let cave = crate::cave::Cave::open(dir.path().to_path_buf()).unwrap();
        (dir, shared_cave(cave))
    }

    async fn read(cave: &SharedCave, args: serde_json::Value) -> serde_json::Value {
        let tool = ReadNoteTool { cave: cave.clone() };
        let args = serde_json::from_value(args).unwrap();
        let output = tool.call(&mut ToolContext::default(), args).await.unwrap();
        serde_json::to_value(output).unwrap()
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
                    ..Default::default()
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
            .call(&mut ToolContext::default(), ReadNoteArgs::default())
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
                    ..Default::default()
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

    #[tokio::test]
    async fn offset_and_limit_apply_to_the_staged_body() {
        let (_dir, cave) = cave_with(&[("n.md", "one\ntwo\n")]);
        with_shared_cave(&cave, |cave| {
            cave.stage_note_body("n", "one\ntwo\n## New\nthree\nfour\n")
        })
        .unwrap();
        let output = read(&cave, json!({ "slug": "n", "offset": 3, "limit": 2 })).await;
        assert_eq!(output["content"], "## New\nthree\n");
        assert_eq!(output["total_lines"], 5);
        assert_eq!(output["truncated"], true);
        assert_eq!(output["staged"], true);
        assert_eq!(
            output["headings"],
            json!([{ "level": 2, "text": "New", "line": 3 }])
        );
        let notice = output["notice"].as_str().unwrap();
        assert!(notice.starts_with(STAGED_NOTICE), "{notice}");
        assert!(notice.contains("Showing lines 3–4 of 5."), "{notice}");
        assert!(notice.contains("offset 5"), "{notice}");
    }

    #[tokio::test]
    async fn a_long_note_is_cut_at_the_default_limit() {
        let body: String = (1..=2500).map(|i| format!("line {i}\n")).collect();
        let (_dir, cave) = cave_with(&[("long.md", &body)]);
        let output = read(&cave, json!({ "slug": "long" })).await;
        assert_eq!(output["total_lines"], 2500);
        assert_eq!(output["truncated"], true);
        let content = output["content"].as_str().unwrap();
        assert_eq!(content.lines().count(), READ_NOTE_LIMIT);
        assert!(content.ends_with("line 2000\n"));
        let notice = output["notice"].as_str().unwrap();
        assert!(notice.contains("offset 2001"), "{notice}");

        // The rest, and a larger limit is lowered to the cap.
        let output = read(
            &cave,
            json!({ "slug": "long", "offset": 2001, "limit": 9999 }),
        )
        .await;
        let content = output["content"].as_str().unwrap();
        assert!(content.starts_with("line 2001\n"));
        assert!(content.ends_with("line 2500\n"));
        assert_eq!(output["truncated"], true, "lines before the window");
        assert!(!output["notice"].as_str().unwrap().contains("read on"));
    }

    #[tokio::test]
    async fn line_windows_at_the_edges() {
        let (_dir, cave) = cave_with(&[("n.md", "a\nb\nc"), ("empty.md", "")]);

        // The whole short note: no notice.
        let output = read(&cave, json!({ "slug": "n" })).await;
        assert_eq!(output["content"], "a\nb\nc");
        assert_eq!(output["total_lines"], 3);
        assert_eq!(output["truncated"], false);
        assert!(output.get("notice").is_none());

        // The last line, without a trailing newline.
        let output = read(&cave, json!({ "slug": "n", "offset": 3, "limit": 10 })).await;
        assert_eq!(output["content"], "c");

        // Past the end: nothing, and the model is told the length.
        let output = read(&cave, json!({ "slug": "n", "offset": 4 })).await;
        assert_eq!(output["content"], "");
        assert_eq!(output["truncated"], true);
        assert_eq!(
            output["notice"],
            "The note has 3 lines; offset 4 is past its end."
        );

        // Limit 0: only the metadata.
        let output = read(&cave, json!({ "slug": "n", "limit": 0 })).await;
        assert_eq!(output["content"], "");
        assert_eq!(output["total_lines"], 3);
        assert!(output["notice"].as_str().unwrap().contains("limit 0"));

        // Offset 0 counts as 1.
        let output = read(&cave, json!({ "slug": "n", "offset": 0, "limit": 1 })).await;
        assert_eq!(output["content"], "a\n");

        // An empty note has no lines.
        let output = read(&cave, json!({ "slug": "empty" })).await;
        assert_eq!(output["total_lines"], 0);
        assert_eq!(output["truncated"], false);
        assert!(output.get("notice").is_none());
        let output = read(&cave, json!({ "slug": "empty", "offset": 2 })).await;
        assert_eq!(output["truncated"], false);
        assert!(output["notice"].as_str().unwrap().contains("past its end"));
    }

    #[tokio::test]
    async fn a_crlf_note_keeps_its_line_endings_in_a_window() {
        let (_dir, cave) = cave_with(&[(
            "crlf.md",
            "---\r\ntags: [a]\r\n---\r\n# One\r\nfirst\r\n# Two\r\nsecond\r\n",
        )]);
        let output = read(&cave, json!({ "slug": "crlf", "offset": 3, "limit": 2 })).await;
        assert_eq!(output["content"], "# Two\r\nsecond\r\n");
        assert_eq!(output["total_lines"], 4);
        assert_eq!(
            output["headings"],
            json!([
                { "level": 1, "text": "One", "line": 1 },
                { "level": 1, "text": "Two", "line": 3 },
            ])
        );
        assert_eq!(output["tags"], json!(["a"]));
    }

    #[tokio::test]
    async fn read_note_shows_the_frontmatter_fields() {
        let (_dir, cave) = cave_with(&[
            (
                "full.md",
                "---\ntags: [car, old]\nicon: Star\nfavorite: true\n\
                 created_at: 2026-01-02T03:04:05Z\nmodified_at: 2026-11-20T12:00:00Z\n---\nBody\n",
            ),
            ("bare.md", "Body\n"),
        ]);
        let output = read(&cave, json!({ "slug": "full" })).await;
        assert_eq!(output["tags"], json!(["car", "old"]));
        assert_eq!(output["favorite"], true);
        assert_eq!(output["icon"], "Star");
        let local = |at: &str| {
            at.parse::<chrono::DateTime<chrono::Utc>>()
                .unwrap()
                .with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        };
        assert_eq!(output["created"], local("2026-01-02T03:04:05Z").as_str());
        assert_eq!(output["modified"], local("2026-11-20T12:00:00Z").as_str());
        assert_eq!(output["content"], "Body\n");

        // No frontmatter: empty tags and no dates, not an error.
        let output = read(&cave, json!({ "slug": "bare" })).await;
        assert_eq!(output["tags"], json!([]));
        assert_eq!(output["favorite"], false);
        assert!(output.get("icon").is_none());
        assert!(output.get("created").is_none());
        assert!(output.get("modified").is_none());
    }

    #[tokio::test]
    async fn read_note_tags_include_the_inline_ones() {
        let (_dir, cave) = cave_with(&[(
            "mixed.md",
            "---\ntags: [Car]\n---\nA #car and a #Trip, not `#code`.\n",
        )]);
        let output = read(&cave, json!({ "slug": "mixed", "limit": 0 })).await;
        assert_eq!(output["tags"], json!(["car", "trip"]));
    }

    #[tokio::test]
    async fn headings_in_code_blocks_are_not_listed() {
        let (_dir, cave) = cave_with(&[(
            "n.md",
            "---\ntags: [x]\n---\n# Title {#title}\n\n```\n# not a heading\n```\n\nSub\n---\n\n    # indented code\n",
        )]);
        let output = read(&cave, json!({ "slug": "n" })).await;
        assert_eq!(
            output["headings"],
            json!([
                { "level": 1, "text": "Title", "line": 1 },
                { "level": 2, "text": "Sub", "line": 7 },
            ])
        );
    }

    #[test]
    fn line_starts_ignore_a_trailing_newline() {
        assert_eq!(line_starts(""), Vec::<usize>::new());
        assert_eq!(line_starts("a"), [0]);
        assert_eq!(line_starts("a\n"), [0]);
        assert_eq!(line_starts("a\n\nb"), [0, 2, 3]);
        assert_eq!(line_starts("\n"), [0]);
    }
}
