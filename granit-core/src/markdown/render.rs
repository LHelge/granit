//! What a document says beyond its markup, and the helpers the render
//! passes share.
//!
//! On [`Markdown`]: the plain text (`strip`), the note header's
//! [`DocumentStats`], the source lines of task checkboxes, the HTML of a
//! clipboard export, the wiki-link targets and anchor ids, and the rewrite
//! of the wiki-links to a renamed note. Each is a pulldown-cmark pass over
//! the body with the options of [`Markdown::link_spans`], so code spans and
//! blocks hold no links, tags or checkboxes for any of them.
//!
//! Below those, the pieces the other passes (slides, export) share: the
//! parser options, HTML escaping and sanitizing (raw HTML becomes an
//! escaped code block), and the resolution of a relative image source to
//! a cave path ([`cave_image_path`]) and on to the URL a rendered page
//! loads it from.

use chrono::{Local, Utc};
use pulldown_cmark::{html, Event, LinkType, Options, Parser, Tag, TagEnd};
use std::ops::Range;

use super::links::link_options;
use super::Markdown;

impl Markdown<'_> {
    /// The plain text content of the body, stripped of all formatting,
    /// links, images, etc.
    pub fn strip(&self) -> String {
        let parser = Parser::new_ext(self.body(), link_options());
        let mut plain = String::new();
        for event in parser {
            if let Event::Text(text) | Event::Code(text) = event {
                plain.push_str(&text);
            }
        }
        plain
    }

    /// Count the words in the plain-text body.
    ///
    /// Inline events concatenate directly (so `[link](…)` followed by `.`
    /// stays one word), while block boundaries insert whitespace — unlike
    /// [`Markdown::strip`], which would fuse the last word of one block with
    /// the first word of the next.
    fn word_count(&self) -> usize {
        let mut plain = String::new();
        for event in Parser::new_ext(self.body(), link_options()) {
            match event {
                Event::Text(text) | Event::Code(text) => plain.push_str(&text),
                Event::SoftBreak | Event::HardBreak => plain.push(' '),
                Event::End(tag_end) => match tag_end {
                    // Inline containers: the next event continues the same word.
                    TagEnd::Emphasis
                    | TagEnd::Strong
                    | TagEnd::Strikethrough
                    | TagEnd::Superscript
                    | TagEnd::Subscript
                    | TagEnd::Link
                    | TagEnd::Image => {}
                    // Block boundaries separate words.
                    _ => plain.push(' '),
                },
                _ => {}
            }
        }
        plain.split_whitespace().count()
    }
}

/// Estimated reading time in whole minutes at ~200 words per minute,
/// rounded up; 0 for an empty body.
fn reading_minutes(word_count: usize) -> usize {
    word_count.div_ceil(200)
}

/// A frontmatter timestamp as the note header shows it: local time,
/// `YYYY-MM-DD HH:MM:SS`.
fn display_timestamp(at: chrono::DateTime<Utc>) -> String {
    at.with_timezone(&Local)
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

/// What the note header shows besides its tags: the
/// dates from its frontmatter, its word count and reading time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentStats {
    /// `created_at` in local time (`2026-03-27 14:05:00`), if present.
    pub created_display: Option<String>,
    /// `modified_at` in local time, if present.
    pub modified_display: Option<String>,
    /// Words in the plain-text body.
    pub word_count: usize,
    /// Estimated reading time in whole minutes (~200 wpm, rounded up).
    pub reading_minutes: usize,
}

impl Markdown<'_> {
    /// The dates, word count and reading time of this document.
    pub fn stats(&self) -> DocumentStats {
        let frontmatter = self.frontmatter();
        let word_count = self.word_count();
        DocumentStats {
            created_display: frontmatter
                .and_then(|f| f.created_at)
                .map(display_timestamp),
            modified_display: frontmatter
                .and_then(|f| f.modified_at)
                .map(display_timestamp),
            word_count,
            reading_minutes: reading_minutes(word_count),
        }
    }
}

impl Markdown<'_> {
    /// Source line numbers (1-based, counted in the full raw document
    /// including frontmatter) of each task-list checkbox, in document order.
    ///
    /// The Nth entry is the line of the Nth checkbox pulldown-cmark parses,
    /// so a checkbox index maps to its line through this. Counting raw
    /// `- [ ]` lines instead also counts text inside fenced code blocks (and
    /// misses ordered-list and blockquote checkboxes), giving the wrong line.
    pub fn checkbox_source_lines(&self) -> Vec<usize> {
        let body = self.body();
        // `body` is a tail slice of the raw document.
        let body_offset = self.raw.len() - body.len();
        Parser::new_ext(body, link_options())
            .into_offset_iter()
            .filter_map(|(event, range)| {
                matches!(event, Event::TaskListMarker(_))
                    .then(|| self.raw[..body_offset + range.start].matches('\n').count() + 1)
            })
            .collect()
    }
}

impl Markdown<'_> {
    /// Render markdown to standalone HTML for use outside the app (clipboard
    /// export). Wiki-links flatten to their label text — in-app hrefs are
    /// meaningless elsewhere — task checkboxes become text symbols (rich-text
    /// targets drop `<input>` elements), and raw HTML is sanitized. Regular
    /// markdown links are kept.
    pub fn render_for_export(&self) -> String {
        let parser = Parser::new_ext(self.body(), link_options());

        let mut in_wiki_link = false;
        let events = parser.flat_map(|event| match event {
            // Drop the link tags; the label text between them flows through.
            Event::Start(Tag::Link {
                link_type: LinkType::WikiLink { .. },
                ..
            }) => {
                in_wiki_link = true;
                vec![]
            }
            Event::End(TagEnd::Link) if in_wiki_link => {
                in_wiki_link = false;
                vec![]
            }
            Event::TaskListMarker(checked) => {
                vec![Event::Text(if checked { "☑ " } else { "☐ " }.into())]
            }
            Event::Html(raw) | Event::InlineHtml(raw) => sanitize_html_event_vec(raw),
            other => vec![other],
        });

        let mut html = String::new();
        html::push_html(&mut html, events);
        html
    }

    /// Collect the raw wiki-link targets in the body, unresolved and in
    /// document order (`[[target]]` / `[[target|label]]` both yield `target`).
    ///
    /// Wiki-links inside code spans/blocks are not links and are not returned.
    /// The same links the editor marks ([`Markdown::link_spans`]).
    pub fn wiki_link_targets(&self) -> Vec<String> {
        self.link_spans()
            .links
            .into_iter()
            .map(|link| link.target)
            .collect()
    }

    /// Collect the anchor ids declared by `{#id}` heading attributes in the body.
    ///
    /// These are the headings that act as wiki-link targets. Plain headings
    /// without an attribute carry no id and are not returned.
    pub fn anchor_ids(&self) -> Vec<String> {
        self.link_spans()
            .anchors
            .into_iter()
            .map(|anchor| anchor.id)
            .collect()
    }
}

impl Markdown<'_> {
    /// Rewrite every wiki-link of the body whose target resolves
    /// (case-insensitively) to `old_slug` so it points to `new_slug`,
    /// preserving any `|label`. Returns the whole document, frontmatter
    /// included, as `Some(rewritten)` if at least one link changed, else
    /// `None`.
    ///
    /// Operates on raw bytes via pulldown-cmark offsets, so links inside code
    /// spans/blocks (which are not real wiki-links) are left untouched, and
    /// every other byte is kept verbatim.
    pub fn rename_wiki_links(&self, old_slug: &str, new_slug: &str) -> Option<String> {
        // Unicode-lowercase, matching `Cave::lookup_slug_in_notes`: a link like
        // `[[övningar]]` resolves to the note `Övningar`, so renaming that note
        // must rewrite it too — ASCII-only case folding would skip it and leave
        // a permanently broken link on disk.
        let old_lower = old_slug.to_lowercase();

        // The body is a tail slice of the raw document.
        let body_offset = self.raw.len() - self.body().len();
        let edits: Vec<(Range<usize>, String)> = self
            .link_spans()
            .links
            .into_iter()
            .filter(|link| link.target.trim().to_lowercase() == old_lower)
            .map(|link| {
                let replacement = match link.label {
                    Some(label) => format!("[[{new_slug}|{label}]]"),
                    None => format!("[[{new_slug}]]"),
                };
                let range = link.range.start + body_offset..link.range.end + body_offset;
                (range, replacement)
            })
            .collect();

        if edits.is_empty() {
            return None;
        }

        let mut out = self.raw.to_string();
        // Apply right-to-left so earlier byte ranges stay valid.
        for (range, replacement) in edits.into_iter().rev() {
            out.replace_range(range, &replacement);
        }
        Some(out)
    }
}

// ── Shared helpers ───────────────────────────────────────────────────────────

/// The language of a fenced code block's info string: its first
/// whitespace-separated word (```` ```mermaid title ```` and
/// ```` ```mermaid<TAB>title ```` are both `mermaid`), `""` for none. Every
/// pass that picks a fenced block by its language reads it here.
pub(super) fn info_language(info: &str) -> &str {
    info.split_whitespace().next().unwrap_or_default()
}

/// The HTML of a task checkbox that cannot be toggled (slides).
pub(super) fn disabled_checkbox_html(checked: bool) -> &'static str {
    if checked {
        r#"<input type="checkbox" class="checkbox checkbox-sm" checked disabled>"#
    } else {
        r#"<input type="checkbox" class="checkbox checkbox-sm" disabled>"#
    }
}

/// `tag` with a relative image source pointed at the cave file route of
/// `image_base` ([`rewrite_image_src`]); any other tag, or any image without
/// a base or with a source outside the cave, is returned unchanged.
pub(super) fn rewrite_image_tag<'a>(tag: Tag<'a>, image_base: Option<ImageBase>) -> Tag<'a> {
    match tag {
        Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        } => {
            let dest_url = image_base
                .and_then(|base| rewrite_image_src(base, &dest_url))
                .map_or(dest_url, Into::into);
            Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }
        }
        other => other,
    }
}

/// Base pulldown-cmark options shared by all render paths. A pass that
/// sees wiki-links parses with [`link_options`].
pub(super) fn base_options() -> Options {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_GFM);
    // Parse pandoc-style `# Heading {#id}` attributes. The `{#id}` marks the
    // heading as a wiki-link target (and `{.class}` gives a slide its layout
    // classes); plain headings without an attribute are not link targets.
    options.insert(Options::ENABLE_HEADING_ATTRIBUTES);
    options
}

/// Escape text for use in HTML content or a double-quoted attribute.
pub(super) fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// Where a document's relative image sources resolve and which route they
/// are rewritten to (see [`Markdown::with_image_base`] and
/// [`Markdown::with_image_url_prefix`]).
#[derive(Debug, Clone, Copy)]
pub(super) struct ImageBase<'a> {
    /// Cave-relative directory of the document (forward slashes).
    pub dir: &'a str,
    /// URL prefix of the cave file route, `None` for the `granit://` one.
    pub url_prefix: Option<&'a str>,
}

/// Rewrite a relative image source to its cave file URL, following
/// [`cave_image_path`]: the `granit://` cave route, or `url_prefix` followed
/// by the percent-encoded cave-relative path.
fn rewrite_image_src(base: ImageBase, src: &str) -> Option<String> {
    cave_path(base.dir, src).map(|path| match base.url_prefix {
        Some(prefix) => format!("{prefix}{}", crate::urls::encode_path(&path)),
        None => crate::urls::cave_file_url(&path),
    })
}

/// The cave-relative path (forward slashes) a note's image source points at.
///
/// `src` is the source as written between the parentheses of
/// `![alt](src)` (what [`super::ImageSpan::source`] holds and an editor
/// hands its image provider): `<my image.png>` stands for the path inside
/// the angle brackets, and a `"title"` after the path is left out.
///
/// `base` is the cave-relative directory of the document (forward slashes,
/// `""` for the root). A source with a scheme (`https:`, `data:`, …), a
/// protocol-relative `//host` or a bare `#fragment` is not a cave file and
/// yields `None`. Percent-encoding (`my%20img.png`) is decoded. A leading
/// `/` resolves from the cave root; anything else from `base`. `.` and `..`
/// segments are folded lexically; a path that would climb above the cave
/// root yields `None`.
///
/// Free rather than a [`Markdown`] method: it resolves one source where no
/// document is parsed (the editor's image loader, given a span's source).
pub fn cave_image_path(base: &str, src: &str) -> Option<String> {
    cave_path(base, link_destination(src))
}

/// The destination of a raw `(src)`: `<a b.png>` without the angle
/// brackets, or the part before an optional title.
fn link_destination(src: &str) -> &str {
    let src = src.trim();
    if let Some(inner) = src.strip_prefix('<') {
        return inner.split_once('>').map_or(inner, |(dest, _)| dest);
    }
    src.split_once([' ', '\t', '\n'])
        .map_or(src, |(dest, _)| dest)
}

/// [`cave_image_path`] of a destination the parser has read already (no
/// angle brackets, no title), as the renderer has it.
fn cave_path(base: &str, src: &str) -> Option<String> {
    if src.is_empty() || src.starts_with('#') || src.starts_with("//") || has_url_scheme(src) {
        return None;
    }
    // Markdown authors may already percent-encode (`my%20img.png`); decode
    // so the URL builder encodes each segment exactly once.
    let decoded = percent_encoding::percent_decode_str(src)
        .decode_utf8()
        .ok()?;
    let (start, path) = match decoded.strip_prefix('/') {
        Some(rest) => (Vec::new(), rest),
        None => (
            base.split('/').filter(|s| !s.is_empty()).collect(),
            decoded.as_ref(),
        ),
    };
    let mut segments: Vec<&str> = start;
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            other => segments.push(other),
        }
    }
    if segments.is_empty() {
        return None;
    }
    Some(segments.join("/"))
}

/// Whether `src` starts with a URL scheme (`scheme:` per RFC 3986).
fn has_url_scheme(src: &str) -> bool {
    let Some(colon) = src.find(':') else {
        return false;
    };
    let scheme = &src[..colon];
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Convert raw HTML into escaped code block events so untrusted content
/// cannot inject scripts or arbitrary markup.
pub(super) fn sanitize_html_event_vec(raw: pulldown_cmark::CowStr) -> Vec<Event> {
    vec![
        Event::Start(Tag::CodeBlock(pulldown_cmark::CodeBlockKind::Indented)),
        Event::Text(raw),
        Event::End(TagEnd::CodeBlock),
    ]
}

#[cfg(test)]
mod tests {
    use crate::markdown::Markdown;

    // ── Heading anchors ───────────────────────────────────────────────

    #[test]
    fn a_plain_heading_has_no_anchor() {
        assert!(Markdown::new("# Volvo").anchor_ids().is_empty());
    }

    #[test]
    fn anchor_ids_holds_only_the_marked_headings() {
        let md = Markdown::new("# Volvo {#volvo}\n\nbody\n\n## SAAB\n\n### Ford {#ford}");
        assert_eq!(
            md.anchor_ids(),
            vec!["volvo".to_string(), "ford".to_string()]
        );
    }

    #[test]
    fn a_mermaid_block_stays_a_code_block_in_the_export() {
        let html = Markdown::new("```mermaid\ngraph TD\n  A --> B\n```").render_for_export();
        assert!(
            html.contains(r#"<pre><code class="language-mermaid">"#),
            "got: {html}"
        );
        assert!(!html.contains(r#"class="mermaid""#), "got: {html}");
    }

    // ── word_count / reading_minutes ─────────────────────────────────

    #[test]
    fn the_word_count_leaves_out_markdown_syntax() {
        let md = Markdown::new("# Heading\n\nSome **bold** text with [a link](https://x.se).");
        // Heading, Some, bold, text, with, a, link
        assert_eq!(md.word_count(), 7);
    }

    #[test]
    fn the_word_count_keeps_adjacent_blocks_apart() {
        // Regression guard: counting over `strip()` output would fuse
        // "Heading" and "World" into one word.
        let md = Markdown::new("# Heading\n\nWorld");
        assert_eq!(md.word_count(), 2);
    }

    #[test]
    fn the_word_count_leaves_out_the_frontmatter() {
        let md = Markdown::new("---\ntags:\n  - one\n  - two\n---\nJust three words");
        assert_eq!(md.word_count(), 3);
    }

    #[test]
    fn the_word_count_includes_code_and_wiki_link_labels() {
        let md = Markdown::new("Run `cargo test` then see [[other-note|the docs]]");
        // Run, cargo, test, then, see, the, docs
        assert_eq!(md.word_count(), 7);
    }

    #[test]
    fn an_empty_body_counts_zero_words() {
        assert_eq!(Markdown::new("").word_count(), 0);
        assert_eq!(Markdown::new("---\ntags: []\n---\n").word_count(), 0);
    }

    #[test]
    fn reading_minutes_round_up_to_the_next_minute() {
        use super::reading_minutes;
        assert_eq!(reading_minutes(0), 0);
        assert_eq!(reading_minutes(1), 1);
        assert_eq!(reading_minutes(200), 1);
        assert_eq!(reading_minutes(201), 2);
        assert_eq!(reading_minutes(1000), 5);
    }

    #[test]
    fn stats_carry_the_word_count_and_reading_time() {
        let stats = Markdown::new("five words in this note").stats();
        assert_eq!(stats.word_count, 5);
        assert_eq!(stats.reading_minutes, 1);
    }

    // ── wiki_link_targets ────────────────────────────────────────────

    #[test]
    fn wiki_link_targets_are_the_raw_targets_without_labels() {
        let targets = Markdown::new("[[Target]] and [[Other|label]]").wiki_link_targets();
        assert_eq!(targets, vec!["Target".to_string(), "Other".to_string()]);
    }

    #[test]
    fn a_wiki_link_in_a_code_span_is_no_target() {
        let targets =
            Markdown::new("[[Target]] and [[Other|label]] but not `[[code]]`").wiki_link_targets();
        assert_eq!(targets, vec!["Target".to_string(), "Other".to_string()]);
    }

    #[test]
    fn a_wiki_link_in_a_fenced_or_tilde_block_is_no_target() {
        let md = "```\n[[fenced]]\n```\n\n~~~\n[[tilde]]\n~~~\n\nafter [[real]]";
        assert_eq!(Markdown::new(md).wiki_link_targets(), ["real"]);
    }

    #[test]
    fn a_wiki_link_in_double_backtick_code_is_no_target() {
        let md = "See ``[[not-a-link]]`` here";
        assert!(Markdown::new(md).wiki_link_targets().is_empty());
    }

    #[test]
    fn empty_wiki_link_brackets_are_no_link() {
        assert!(Markdown::new("[[]] is not a link.")
            .wiki_link_targets()
            .is_empty());
        let html = Markdown::new("[[]] is not a link.").render_for_export();
        assert!(html.contains("[[]]"), "got: {html}");
    }

    // ── Image sources (through the slides, the one HTML path with a base) ──

    #[test]
    fn a_relative_image_resolves_against_the_note_directory() {
        let html = Markdown::new("![logo](img/logo.png)")
            .with_image_base("projects/alpha")
            .render_deck("t", None)
            .slides
            .remove(0)
            .html;
        let expected = crate::urls::cave_file_url("projects/alpha/img/logo.png");
        assert!(
            html.contains(&format!(r#"src="{expected}""#)),
            "got: {html}"
        );
        assert!(html.contains(r#"alt="logo""#), "got: {html}");
    }

    #[test]
    fn a_root_note_image_and_a_leading_slash_resolve_from_the_cave_root() {
        let root = Markdown::new("![](logo.png)")
            .with_image_base("")
            .render_deck("t", None)
            .slides
            .remove(0)
            .html;
        assert!(
            root.contains(&crate::urls::cave_file_url("logo.png")),
            "got: {root}"
        );

        let absolute = Markdown::new("![](/assets/logo.png)")
            .with_image_base("deep/folder")
            .render_deck("t", None)
            .slides
            .remove(0)
            .html;
        assert!(
            absolute.contains(&crate::urls::cave_file_url("assets/logo.png")),
            "got: {absolute}"
        );
    }

    #[test]
    fn image_parent_segments_fold_but_never_climb_above_the_cave() {
        let html = Markdown::new("![](../shared/a.png)")
            .with_image_base("sub")
            .render_deck("t", None)
            .slides
            .remove(0)
            .html;
        assert!(
            html.contains(&crate::urls::cave_file_url("shared/a.png")),
            "got: {html}"
        );

        // Climbing above the root is left as-is (and later 404s) rather
        // than mapped onto some unrelated cave file.
        let escaped = Markdown::new("![](../../etc/passwd)")
            .with_image_base("sub")
            .render_deck("t", None)
            .slides
            .remove(0)
            .html;
        assert!(
            escaped.contains(r#"src="../../etc/passwd""#),
            "got: {escaped}"
        );
    }

    #[test]
    fn an_image_with_an_encoded_name_is_encoded_once() {
        let html = Markdown::new("![](my%20img.png) ![](<my img.png>)")
            .with_image_base("")
            .render_deck("t", None)
            .slides
            .remove(0)
            .html;
        let expected = crate::urls::cave_file_url("my img.png");
        assert_eq!(html.matches(&expected).count(), 2, "got: {html}");
        assert!(!html.contains("%2520"), "got: {html}");
    }

    #[test]
    fn absolute_and_data_image_sources_stay_as_written() {
        let md = "![](https://example.com/a.png) ![](http://x/b.png) ![](data:image/png;base64,AAAA) ![](//cdn/c.png)";
        let html = Markdown::new(md)
            .with_image_base("sub")
            .render_deck("t", None)
            .slides
            .remove(0)
            .html;
        assert!(
            html.contains(r#"src="https://example.com/a.png""#),
            "got: {html}"
        );
        assert!(html.contains(r#"src="http://x/b.png""#), "got: {html}");
        assert!(
            html.contains(r#"src="data:image/png;base64,AAAA""#),
            "got: {html}"
        );
        assert!(html.contains(r#"src="//cdn/c.png""#), "got: {html}");
        assert!(!html.contains("granit"), "got: {html}");
    }

    #[test]
    fn cave_image_path_resolves_against_the_note_dir() {
        use super::cave_image_path;
        assert_eq!(
            cave_image_path("sub/deep", "img/a%20b.png").as_deref(),
            Some("sub/deep/img/a b.png")
        );
        assert_eq!(cave_image_path("sub", "../x.png").as_deref(), Some("x.png"));
        assert_eq!(
            cave_image_path("sub", "/root.png").as_deref(),
            Some("root.png")
        );
        assert_eq!(cave_image_path("", "../x.png"), None);
        assert_eq!(cave_image_path("sub", "https://x/y.png"), None);
        assert_eq!(cave_image_path("sub", ""), None);
    }

    #[test]
    fn cave_image_path_reads_brackets_titles_and_encoding() {
        use super::cave_image_path;
        assert_eq!(
            cave_image_path("sub", "<my image.png>").as_deref(),
            Some("sub/my image.png")
        );
        assert_eq!(
            cave_image_path("sub", "<my image.png> \"Title\"").as_deref(),
            Some("sub/my image.png")
        );
        assert_eq!(
            cave_image_path("sub", "my%20image.png \"Title\"").as_deref(),
            Some("sub/my image.png")
        );
        assert_eq!(
            cave_image_path("sub", " a.png 'Title' ").as_deref(),
            Some("sub/a.png")
        );
        assert_eq!(cave_image_path("sub", "<https://x/y.png>"), None);
    }

    #[test]
    fn a_bracketed_image_source_with_spaces_renders_whole() {
        let html = Markdown::new("![a](<my image.png>)")
            .with_image_base("")
            .render_deck("t", None)
            .slides
            .remove(0)
            .html;
        let expected = crate::urls::cave_file_url("my image.png");
        assert!(html.contains(&expected), "got: {html}");
    }

    #[test]
    fn images_stay_as_written_without_an_image_base() {
        let html = Markdown::new("![](img.png)")
            .render_deck("t", None)
            .slides
            .remove(0)
            .html;
        assert!(html.contains(r#"src="img.png""#), "got: {html}");
    }

    #[test]
    fn has_url_scheme_tells_urls_from_cave_paths() {
        use super::has_url_scheme;
        assert!(has_url_scheme("https://x"));
        assert!(has_url_scheme("data:image/png;base64,AA"));
        assert!(has_url_scheme("granit://localhost/cave/a.png"));
        assert!(!has_url_scheme("img.png"));
        assert!(!has_url_scheme("folder/img:1.png"));
        assert!(!has_url_scheme("1abc:x"));
    }

    // ── render_for_export ────────────────────────────────────────────

    #[test]
    fn the_export_flattens_wiki_links_to_text() {
        let html = Markdown::new("See [[Other Note]] and [[note|the label]].").render_for_export();
        assert!(
            html.contains("See Other Note and the label."),
            "got: {html}"
        );
        assert!(!html.contains("[["), "got: {html}");
        assert!(!html.contains("<a "), "got: {html}");
    }

    #[test]
    fn the_export_keeps_regular_links() {
        let html = Markdown::new("[ext](https://example.com)").render_for_export();
        assert!(
            html.contains(r#"<a href="https://example.com">ext</a>"#),
            "got: {html}"
        );
    }

    #[test]
    fn the_export_renders_checkboxes_as_text() {
        let html = Markdown::new("- [ ] open\n- [x] done\n").render_for_export();
        assert!(html.contains("☐ open"), "got: {html}");
        assert!(html.contains("☑ done"), "got: {html}");
        assert!(!html.contains("<input"), "got: {html}");
    }

    // ── rename_wiki_links ─────────────────────────────────────────────

    fn rename_wiki_links(text: &str, old_slug: &str, new_slug: &str) -> Option<String> {
        Markdown::body_only(text).rename_wiki_links(old_slug, new_slug)
    }

    #[test]
    fn renaming_rewrites_a_bare_wiki_link() {
        let out = rename_wiki_links("See [[old]] here.", "old", "new").unwrap();
        assert_eq!(out, "See [[new]] here.");
    }

    #[test]
    fn renaming_keeps_a_wiki_link_label() {
        let out = rename_wiki_links("See [[old|My Label]].", "old", "new").unwrap();
        assert_eq!(out, "See [[new|My Label]].");
    }

    #[test]
    fn renaming_matches_the_target_case_insensitively() {
        let out = rename_wiki_links("See [[Old]] here.", "old", "new").unwrap();
        assert_eq!(out, "See [[new]] here.");
    }

    #[test]
    fn renaming_rewrites_every_link_in_a_note() {
        let out = rename_wiki_links("[[old]] and [[old|again]] and [[old]]", "old", "new").unwrap();
        assert_eq!(out, "[[new]] and [[new|again]] and [[new]]");
    }

    #[test]
    fn renaming_leaves_links_to_other_notes_alone() {
        let out = rename_wiki_links("[[old]] and [[other]]", "old", "new").unwrap();
        assert_eq!(out, "[[new]] and [[other]]");
    }

    #[test]
    fn renaming_leaves_a_link_in_a_code_block_alone() {
        let input = "```\n[[old]]\n```\nthen [[old]]";
        let out = rename_wiki_links(input, "old", "new").unwrap();
        assert_eq!(out, "```\n[[old]]\n```\nthen [[new]]");
    }

    #[test]
    fn renaming_leaves_a_link_in_inline_code_alone() {
        let input = "`[[old]]` and [[old]]";
        let out = rename_wiki_links(input, "old", "new").unwrap();
        assert_eq!(out, "`[[old]]` and [[new]]");
    }

    #[test]
    fn renaming_matches_a_non_ascii_target_case_insensitively() {
        // Resolution is Unicode-case-insensitive ([[övningar]] resolves to
        // note "Övningar"), so the rename rewrite must match the same way.
        let out = rename_wiki_links("See [[övningar]] here.", "Övningar", "Träning").unwrap();
        assert_eq!(out, "See [[Träning]] here.");
    }

    #[test]
    fn renaming_without_a_matching_link_changes_nothing() {
        assert!(rename_wiki_links("See [[other]] here.", "old", "new").is_none());
        assert!(rename_wiki_links("No links at all.", "old", "new").is_none());
    }

    #[test]
    fn renaming_keeps_the_frontmatter_byte_for_byte() {
        let input = "---\ntags:\n- a\nmodified_at: \"2026-01-01T00:00:00Z\"\n---\nLink to [[old]].";
        let out = Markdown::new(input)
            .rename_wiki_links("old", "new")
            .unwrap();
        assert_eq!(
            out,
            "---\ntags:\n- a\nmodified_at: \"2026-01-01T00:00:00Z\"\n---\nLink to [[new]]."
        );
    }

    // ── HTML sanitization (export; the slides have their own tests) ──────────

    #[test]
    fn a_raw_script_tag_is_escaped_in_the_export() {
        let html = Markdown::new("<script>alert('xss')</script>").render_for_export();
        assert!(
            !html.contains("<script>"),
            "raw <script> must not pass through: {html}"
        );
        assert!(html.contains("&lt;script&gt;"), "got: {html}");
    }

    #[test]
    fn inline_html_is_escaped_in_the_export() {
        let html = Markdown::new("Hello <b>bold</b> world").render_for_export();
        assert!(
            !html.contains("<b>bold</b>"),
            "inline HTML tags must not pass through: {html}"
        );
    }

    #[test]
    fn a_raw_img_tag_with_onerror_is_escaped_in_the_export() {
        let html = Markdown::new("<img src=x onerror=alert(1)>").render_for_export();
        assert!(
            !html.contains("<img"),
            "raw <img> tags must not pass through: {html}"
        );
    }

    #[test]
    fn text_inside_raw_html_stays_visible() {
        let html = Markdown::new("<div>some content</div>").render_for_export();
        assert!(
            html.contains("some content"),
            "text inside raw HTML should still be visible: {html}"
        );
    }

    #[test]
    fn the_export_leaves_out_the_frontmatter() {
        let raw = "---\ntags:\n  - rust\n---\n# Hello";
        let html = Markdown::new(raw).render_for_export();
        assert!(html.contains("<h1>Hello</h1>"), "got: {html}");
        assert!(!html.contains("tags:"), "got: {html}");
    }
}
