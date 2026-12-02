use chrono::{Local, Utc};
use granit_types::RenderedDocument;
use pulldown_cmark::{
    html, BlockQuoteKind, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd,
};
use std::ops::Range;

use super::links::link_options;
use super::Markdown;

impl Markdown<'_> {
    /// Parse a markdown string and return only the plain text content,
    /// stripping all formatting, links, images, etc.
    pub fn strip(md: &str) -> String {
        let parser = Parser::new_ext(md, link_options());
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
    pub fn word_count(&self) -> usize {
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

/// A frontmatter timestamp as the reader shows it: local time,
/// `YYYY-MM-DD HH:MM:SS`.
fn display_timestamp(at: chrono::DateTime<Utc>) -> String {
    at.with_timezone(&Local)
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

/// What the reader shows under a document's title besides its tags: the
/// dates from its frontmatter, its word count and reading time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentStats {
    /// `created_at` in local time (`2026-03-27 14:05:00`), if present.
    pub created_display: Option<String>,
    /// `modified_at` in local time, if present.
    pub modified_display: Option<String>,
    /// Words in the plain-text body ([`Markdown::word_count`]).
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
    /// including frontmatter) of each rendered task-list checkbox, in
    /// render order.
    ///
    /// The Nth entry is the line of the checkbox the renderer tagged
    /// `data-index="N"`, because both walk the same pulldown-cmark event
    /// stream. The reader's toggle-by-index path must map indexes to lines
    /// through this — counting raw `- [ ]` lines instead also counts text
    /// inside fenced code blocks (and misses ordered-list and blockquote
    /// checkboxes), silently toggling the wrong line.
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

impl<'a> Markdown<'a> {
    /// Render this markdown document to a [`RenderedDocument`].
    ///
    /// `title` is the note's slug (filename without `.md`).
    /// `lookup` resolves wiki-link targets to canonical slugs.
    ///
    /// Pipeline:
    /// 1. Strip and parse YAML frontmatter (between `---` fences)
    /// 2. Render body through pulldown-cmark with `ENABLE_WIKILINKS`, resolving
    ///    wiki-links during event processing against `lookup`
    pub fn render(
        &self,
        title: &str,
        resolve: impl Fn(&str) -> Option<String>,
    ) -> RenderedDocument {
        let frontmatter = self.frontmatter().cloned();
        let (html, outgoing_links) =
            render_core(self.body(), Some(&resolve), true, self.image_base(), true);
        let stats = self.stats();
        RenderedDocument {
            title: title.to_string(),
            html,
            frontmatter,
            outgoing_links,
            backlinks: Vec::new(),
            created_display: stats.created_display,
            modified_display: stats.modified_display,
            word_count: stats.word_count,
            reading_minutes: stats.reading_minutes,
        }
    }

    /// Render markdown to standalone HTML (no wiki-link resolution).
    pub fn render_html(&self) -> String {
        render_core(self.body(), None, false, self.image_base(), false).0
    }

    /// Render markdown to HTML with wiki-link resolution.
    ///
    /// Used for agent chat messages where wiki-links should be clickable
    /// but checkboxes are non-interactive.
    pub fn render_with_links(&self, resolve: impl Fn(&str) -> Option<String>) -> String {
        render_core(self.body(), Some(&resolve), false, self.image_base(), false).0
    }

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
        Markdown::link_spans(self.body())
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
        Markdown::link_spans(self.body())
            .anchors
            .into_iter()
            .map(|anchor| anchor.id)
            .collect()
    }
}

impl Markdown<'_> {
    /// Rewrite every wiki-link whose target resolves (case-insensitively) to
    /// `old_slug` so it points to `new_slug`, preserving any `|label`. Returns
    /// `Some(rewritten)` if at least one link changed, else `None`.
    ///
    /// Operates on raw bytes via pulldown-cmark offsets, so links inside code
    /// spans/blocks (which are not real wiki-links) are left untouched. The
    /// caller passes the full file content; frontmatter is irrelevant since it
    /// never contains wiki-links, and splicing raw bytes preserves it verbatim.
    pub fn rename_wiki_links(text: &str, old_slug: &str, new_slug: &str) -> Option<String> {
        // Unicode-lowercase, matching `Cave::lookup_slug_in_notes`: a link like
        // `[[övningar]]` resolves to the note `Övningar`, so renaming that note
        // must rewrite it too — ASCII-only case folding would skip it and leave
        // a permanently broken link on disk.
        let old_lower = old_slug.to_lowercase();

        let edits: Vec<(Range<usize>, String)> = Markdown::link_spans(text)
            .links
            .into_iter()
            .filter(|link| link.target.trim().to_lowercase() == old_lower)
            .map(|link| {
                let replacement = match link.label {
                    Some(label) => format!("[[{new_slug}|{label}]]"),
                    None => format!("[[{new_slug}]]"),
                };
                (link.range, replacement)
            })
            .collect();

        if edits.is_empty() {
            return None;
        }

        let mut out = text.to_string();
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

/// The HTML of a task checkbox that cannot be toggled (agent replies,
/// slides).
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
    // Parse pandoc-style `# Heading {#id}` attributes. The `{#id}` both renders
    // as `<h1 id="id">` (the scroll anchor) and marks the heading as a wiki-link
    // target; plain headings without an attribute are not link targets.
    options.insert(Options::ENABLE_HEADING_ATTRIBUTES);
    options
}

/// Lookup function that resolves a wiki-link target name to an owned slug.
type Lookup<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Core render pipeline used by all three public methods.
///
/// - `lookup`: when `Some`, enables `ENABLE_WIKILINKS` and resolves links via
///   the closure. When `None`, wiki-link syntax is left as-is (literal text).
/// - `interactive_checkboxes`: if `true`, emits checkboxes without `disabled`.
/// - `image_base`: when `Some`, relative image sources are resolved against
///   its cave-relative directory and rewritten to its route
///   ([`rewrite_image_src`]).
/// - `mermaid`: if `true`, fenced `mermaid` blocks become diagram containers
///   (see [`mermaid_blocks`]); only the note reader runs the mermaid script,
///   so agent chat keeps them as plain code blocks.
///
/// Returns `(html, outgoing_links)`.
fn render_core(
    markdown: &str,
    lookup: Option<Lookup>,
    interactive_checkboxes: bool,
    image_base: Option<ImageBase>,
    mermaid: bool,
) -> (String, Vec<String>) {
    let mut options = base_options();
    if lookup.is_some() {
        options.insert(Options::ENABLE_WIKILINKS);
    }

    let parser = Parser::new_ext(markdown, options);
    let mut outgoing_links = Vec::new();
    let mut in_broken_link = false;
    let mut alert_kind: Option<BlockQuoteKind> = None;
    // Stable per-checkbox index emitted as `data-index` so the frontend can
    // identify the toggled todo without relying on DOM-order counting
    // (which breaks when the renderer emits disabled or nested checkboxes).
    let mut checkbox_index: usize = 0;

    let events = parser.flat_map(|event| match event {
        // ── Blockquote alerts ────────────────────────────────────────
        Event::Start(Tag::BlockQuote(Some(kind))) => {
            alert_kind = Some(kind);
            vec![Event::InlineHtml(alert_open_html(kind).into())]
        }
        Event::End(TagEnd::BlockQuote(_)) if alert_kind.is_some() => {
            alert_kind = None;
            vec![Event::InlineHtml("</div>".into())]
        }
        // Resolve wiki-links against the cave
        Event::Start(Tag::Link {
            link_type: link_type @ LinkType::WikiLink { .. },
            dest_url,
            title,
            id,
        }) => {
            // Wiki-links are parsed only with a lookup, so this passes
            // nothing through in practice.
            let Some(lookup) = lookup else {
                return vec![Event::Start(Tag::Link {
                    link_type,
                    dest_url,
                    title,
                    id,
                })];
            };
            if let Some(href) = lookup(&dest_url) {
                // The href may carry a `#anchor` fragment; the backlink graph is
                // note-level, so record only the note slug.
                let note_slug = href.split_once('#').map_or(href.as_str(), |(n, _)| n);
                outgoing_links.push(note_slug.to_string());
                vec![Event::Start(Tag::Link {
                    link_type: LinkType::Inline,
                    dest_url: href.clone().into(),
                    title: "".into(),
                    id,
                })]
            } else {
                in_broken_link = true;
                let escaped = dest_url.replace('&', "&amp;").replace('"', "&quot;");
                vec![Event::InlineHtml(
                    format!(r#"<a href="{escaped}" class="broken-link">"#).into(),
                )]
            }
        }
        // Close the manually-opened broken-link <a> tag.
        Event::End(TagEnd::Link) if in_broken_link => {
            in_broken_link = false;
            vec![Event::InlineHtml("</a>".into())]
        }
        // Emit styled checkboxes; interactive in the note reader, disabled in
        // agent responses where toggling todos is not supported.
        Event::TaskListMarker(checked) => {
            let idx = checkbox_index;
            checkbox_index += 1;
            vec![Event::InlineHtml(match (interactive_checkboxes, checked) {
                (true, true) => format!(
                    r#"<input type="checkbox" class="checkbox checkbox-sm" data-index="{idx}" checked>"#
                )
                .into(),
                (true, false) => format!(
                    r#"<input type="checkbox" class="checkbox checkbox-sm" data-index="{idx}">"#
                )
                .into(),
                (false, checked) => disabled_checkbox_html(checked).into(),
            })]
        }
        // Point relative image sources at the cave file route.
        Event::Start(image @ Tag::Image { .. }) => {
            vec![Event::Start(rewrite_image_tag(image, image_base))]
        }
        // Sanitize raw HTML
        Event::Html(raw) | Event::InlineHtml(raw) => sanitize_html_event_vec(raw),
        other => vec![other],
    });
    // After sanitizing: the diagram container is trusted HTML of our own.
    let events = mermaid_blocks(events, mermaid);

    let mut html_output = String::new();
    html::push_html(&mut html_output, events);
    (html_output, outgoing_links)
}

/// Turn fenced ```mermaid blocks into `<div class="mermaid">` elements
/// holding the escaped diagram source, which the bundled mermaid script
/// renders into an inline SVG in the webview. A `<div>`, not a `<pre>`, so
/// no code-block styling (reader typography, presentation templates) paints
/// a background behind the diagram. Any other word after the language
/// (```mermaid title) is ignored. With `enabled` false the events pass
/// through unchanged and the block stays a regular code block.
///
/// Must run after raw-HTML sanitizing: the emitted event is HTML.
pub(super) fn mermaid_blocks<'a>(
    events: impl Iterator<Item = Event<'a>>,
    enabled: bool,
) -> impl Iterator<Item = Event<'a>> {
    let mut source: Option<String> = None;
    events.flat_map(move |event| match event {
        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info)))
            if enabled && info_language(&info) == "mermaid" =>
        {
            source = Some(String::new());
            vec![]
        }
        Event::Text(text) if source.is_some() => {
            if let Some(source) = source.as_mut() {
                source.push_str(&text);
            }
            vec![]
        }
        Event::End(TagEnd::CodeBlock) if source.is_some() => {
            let source = source.take().unwrap_or_default();
            vec![Event::Html(
                format!("<div class=\"mermaid\">{}</div>\n", escape_html(&source)).into(),
            )]
        }
        other => vec![other],
    })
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
pub(super) fn rewrite_image_src(base: ImageBase, src: &str) -> Option<String> {
    cave_image_path(base.dir, src).map(|path| match base.url_prefix {
        Some(prefix) => format!("{prefix}{}", crate::urls::encode_path(&path)),
        None => crate::urls::cave_file_url(&path),
    })
}

/// The cave-relative path (forward slashes) a note's image source points at.
///
/// `base` is the cave-relative directory of the document (forward slashes,
/// `""` for the root). A source with a scheme (`https:`, `data:`, …), a
/// protocol-relative `//host` or a bare `#fragment` is not a cave file and
/// yields `None`. Percent-encoding (`my%20img.png`) is decoded. A leading
/// `/` resolves from the cave root; anything else from `base`. `.` and `..`
/// segments are folded lexically; a path that would climb above the cave
/// root yields `None`.
pub fn cave_image_path(base: &str, src: &str) -> Option<String> {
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

/// Emit the opening HTML for a GitHub-style blockquote alert.
pub(super) fn alert_open_html(kind: BlockQuoteKind) -> String {
    let (class, label, icon) = alert_meta(kind);
    format!(
        r#"<div class="markdown-alert {class}"><p class="markdown-alert-title">{icon} {label}</p>"#,
    )
}

/// Return (CSS class, display label, inline SVG icon) for each alert type.
fn alert_meta(kind: BlockQuoteKind) -> (&'static str, &'static str, &'static str) {
    match kind {
        BlockQuoteKind::Note => (
            "markdown-alert-note",
            "Note",
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><line x1="12" y1="16" x2="12" y2="12"/><line x1="12" y1="8" x2="12.01" y2="8"/></svg>"#,
        ),
        BlockQuoteKind::Tip => (
            "markdown-alert-tip",
            "Tip",
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 14c.2-1 .7-1.7 1.5-2.5 1-.9 1.5-2.2 1.5-3.5A6 6 0 0 0 6 8c0 1 .2 2.2 1.5 3.5.7.7 1.3 1.5 1.5 2.5"/><path d="M9 18h6"/><path d="M10 22h4"/></svg>"#,
        ),
        BlockQuoteKind::Important => (
            "markdown-alert-important",
            "Important",
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/></svg>"#,
        ),
        BlockQuoteKind::Warning => (
            "markdown-alert-warning",
            "Warning",
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/></svg>"#,
        ),
        BlockQuoteKind::Caution => (
            "markdown-alert-caution",
            "Caution",
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="7.86 2 16.14 2 22 7.86 22 16.14 16.14 22 7.86 22 2 16.14 2 7.86 7.86 2"/><line x1="15" y1="9" x2="9" y2="15"/><line x1="9" y1="9" x2="15" y2="15"/></svg>"#,
        ),
    }
}

#[cfg(test)]
mod tests {
    use crate::markdown::Markdown;

    // ── render_html (core markdown rendering) ────────────────────────────────

    #[test]
    fn test_heading() {
        let html = Markdown::new("# Hello").render_html();
        assert!(html.contains("<h1>Hello</h1>"), "got: {html}");
    }

    // ── Heading anchors ───────────────────────────────────────────────

    #[test]
    fn test_marked_heading_renders_id() {
        let html = Markdown::new("# Volvo {#volvo}").render_html();
        assert!(html.contains(r#"<h1 id="volvo">Volvo</h1>"#), "got: {html}");
    }

    #[test]
    fn test_plain_heading_has_no_id_and_no_anchor() {
        let md = Markdown::new("# Volvo");
        let html = md.render_html();
        assert!(html.contains("<h1>Volvo</h1>"), "got: {html}");
        assert!(md.anchor_ids().is_empty());
    }

    #[test]
    fn test_anchor_ids_collects_marked_headings_only() {
        let md = Markdown::new("# Volvo {#volvo}\n\nbody\n\n## SAAB\n\n### Ford {#ford}");
        assert_eq!(
            md.anchor_ids(),
            vec!["volvo".to_string(), "ford".to_string()]
        );
    }

    #[test]
    fn test_wiki_link_to_anchor_resolves_with_fragment() {
        // A resolver that maps the anchor name to a `note#anchor` href.
        let note = Markdown::new("See [[Volvo]].").render("t", |s| {
            (s.eq_ignore_ascii_case("volvo")).then(|| "car-brands#volvo".to_string())
        });
        assert!(
            note.html
                .contains(r#"<a href="car-brands#volvo">Volvo</a>"#),
            "got: {}",
            note.html
        );
        // The backlink graph stays note-level: the fragment is stripped.
        assert_eq!(note.outgoing_links, ["car-brands"]);
    }

    #[test]
    fn test_bold_italic() {
        let html = Markdown::new("**bold** and *italic*").render_html();
        assert!(html.contains("<strong>bold</strong>"));
        assert!(html.contains("<em>italic</em>"));
    }

    #[test]
    fn test_unordered_list() {
        let html = Markdown::new("- one\n- two\n- three").render_html();
        assert!(html.contains("<ul>") || html.contains("<li>"));
    }

    #[test]
    fn test_ordered_list() {
        let html = Markdown::new("1. first\n2. second").render_html();
        assert!(html.contains("<ol>") || html.contains("<li>"));
    }

    #[test]
    fn test_code_block() {
        let html = Markdown::new("```rust\nfn main() {}\n```").render_html();
        assert!(html.contains("<code"));
        assert!(html.contains("fn main()"));
    }

    #[test]
    fn test_inline_code() {
        let html = Markdown::new("use `foo` here").render_html();
        assert!(html.contains("<code>foo</code>"));
    }

    #[test]
    fn test_mermaid_block_renders_diagram_container_in_reader() {
        let md = "Before\n\n```mermaid\ngraph TD\n  A --> B\n```\n\nAfter";
        let html = Markdown::new(md).render("note", |_| None).html;
        assert!(
            html.contains("<div class=\"mermaid\">graph TD\n  A --&gt; B\n</div>"),
            "got: {html}"
        );
        assert!(!html.contains("language-mermaid"), "got: {html}");
        assert!(html.contains("<p>Before</p>") && html.contains("<p>After</p>"));
    }

    #[test]
    fn test_mermaid_info_string_extra_words_and_escaping() {
        let md = "```mermaid title=\"x\"\nflowchart LR\n  a[\"<b>&\"] --> b\n```";
        let html = Markdown::new(md).render("note", |_| None).html;
        assert!(
            html.contains("<div class=\"mermaid\">flowchart LR\n  a[&quot;&lt;b&gt;&amp;&quot;] --&gt; b\n</div>"),
            "got: {html}"
        );
    }

    #[test]
    fn test_mermaid_block_stays_code_outside_reader() {
        let md = "```mermaid\ngraph TD\n  A --> B\n```";
        for html in [
            Markdown::new(md).render_html(),
            Markdown::new(md).render_with_links(|_| None),
            Markdown::new(md).render_for_export(),
        ] {
            assert!(
                html.contains(r#"<pre><code class="language-mermaid">"#),
                "got: {html}"
            );
            assert!(!html.contains(r#"class="mermaid""#), "got: {html}");
        }
        // Other languages are untouched in the reader too.
        let html = Markdown::new("```mermaidish\nx\n```")
            .render("note", |_| None)
            .html;
        assert!(
            html.contains(r#"<code class="language-mermaidish">"#),
            "got: {html}"
        );
    }

    #[test]
    fn test_link() {
        let html = Markdown::new("[Granit](https://example.com)").render_html();
        assert!(html.contains(r#"href="https://example.com""#));
        assert!(html.contains("Granit"));
    }

    #[test]
    fn test_table() {
        let html = Markdown::new("| A | B |\n|---|---|\n| 1 | 2 |").render_html();
        assert!(html.contains("<table>"));
        assert!(html.contains("<th>"));
    }

    #[test]
    fn test_strikethrough() {
        let html = Markdown::new("~~gone~~").render_html();
        assert!(html.contains("<del>gone</del>"));
    }

    #[test]
    fn test_task_list() {
        let note = Markdown::new("- [x] done\n- [ ] todo").render("test", |_| None);
        assert!(!note.html.contains("disabled"), "got: {}", note.html);
        assert!(
            note.html.contains(r#"class="checkbox checkbox-sm""#),
            "got: {}",
            note.html
        );
        assert!(note.html.contains("checked"), "got: {}", note.html);
    }

    #[test]
    fn test_empty_string() {
        let html = Markdown::new("").render_html();
        assert!(html.is_empty());
    }

    // ── word_count / reading_minutes ─────────────────────────────────

    #[test]
    fn test_word_count_ignores_markdown_syntax() {
        let md = Markdown::new("# Heading\n\nSome **bold** text with [a link](https://x.se).");
        // Heading, Some, bold, text, with, a, link
        assert_eq!(md.word_count(), 7);
    }

    #[test]
    fn test_word_count_does_not_fuse_adjacent_blocks() {
        // Regression guard: counting over `strip()` output would fuse
        // "Heading" and "World" into one word.
        let md = Markdown::new("# Heading\n\nWorld");
        assert_eq!(md.word_count(), 2);
    }

    #[test]
    fn test_word_count_excludes_frontmatter() {
        let md = Markdown::new("---\ntags:\n  - one\n  - two\n---\nJust three words");
        assert_eq!(md.word_count(), 3);
    }

    #[test]
    fn test_word_count_counts_code_and_wiki_links() {
        let md = Markdown::new("Run `cargo test` then see [[other-note|the docs]]");
        // Run, cargo, test, then, see, the, docs
        assert_eq!(md.word_count(), 7);
    }

    #[test]
    fn test_word_count_empty_body_is_zero() {
        assert_eq!(Markdown::new("").word_count(), 0);
        assert_eq!(Markdown::new("---\ntags: []\n---\n").word_count(), 0);
    }

    #[test]
    fn test_reading_minutes_rounds_up() {
        use super::reading_minutes;
        assert_eq!(reading_minutes(0), 0);
        assert_eq!(reading_minutes(1), 1);
        assert_eq!(reading_minutes(200), 1);
        assert_eq!(reading_minutes(201), 2);
        assert_eq!(reading_minutes(1000), 5);
    }

    #[test]
    fn test_render_populates_word_count() {
        let result = Markdown::new("five words in this note").render("t", |_| None);
        assert_eq!(result.word_count, 5);
        assert_eq!(result.reading_minutes, 1);
    }

    // ── wiki_link_targets ────────────────────────────────────────────

    #[test]
    fn test_wiki_link_targets_collects_raw_targets() {
        let targets = Markdown::new("[[Target]] and [[Other|label]]").wiki_link_targets();
        assert_eq!(targets, vec!["Target".to_string(), "Other".to_string()]);
    }

    #[test]
    fn test_wiki_link_targets_ignores_code_spans() {
        let targets =
            Markdown::new("[[Target]] and [[Other|label]] but not `[[code]]`").wiki_link_targets();
        assert_eq!(targets, vec!["Target".to_string(), "Other".to_string()]);
    }

    // ── Image sources ────────────────────────────────────────────────

    #[test]
    fn test_relative_image_resolves_against_note_directory() {
        let html = Markdown::new("![logo](img/logo.png)")
            .with_image_base("projects/alpha")
            .render_html();
        let expected = crate::urls::cave_file_url("projects/alpha/img/logo.png");
        assert!(
            html.contains(&format!(r#"src="{expected}""#)),
            "got: {html}"
        );
        assert!(html.contains(r#"alt="logo""#), "got: {html}");
    }

    #[test]
    fn test_image_at_cave_root_and_leading_slash() {
        let root = Markdown::new("![](logo.png)")
            .with_image_base("")
            .render_html();
        assert!(
            root.contains(&crate::urls::cave_file_url("logo.png")),
            "got: {root}"
        );

        let absolute = Markdown::new("![](/assets/logo.png)")
            .with_image_base("deep/folder")
            .render_html();
        assert!(
            absolute.contains(&crate::urls::cave_file_url("assets/logo.png")),
            "got: {absolute}"
        );
    }

    #[test]
    fn test_image_parent_segments_fold_and_cannot_escape_root() {
        let html = Markdown::new("![](../shared/a.png)")
            .with_image_base("sub")
            .render_html();
        assert!(
            html.contains(&crate::urls::cave_file_url("shared/a.png")),
            "got: {html}"
        );

        // Climbing above the root is left as-is (and later 404s) rather
        // than mapped onto some unrelated cave file.
        let escaped = Markdown::new("![](../../etc/passwd)")
            .with_image_base("sub")
            .render_html();
        assert!(
            escaped.contains(r#"src="../../etc/passwd""#),
            "got: {escaped}"
        );
    }

    #[test]
    fn test_image_with_encoded_name_is_encoded_once() {
        let html = Markdown::new("![](my%20img.png) ![](<my img.png>)")
            .with_image_base("")
            .render_html();
        let expected = crate::urls::cave_file_url("my img.png");
        assert_eq!(html.matches(&expected).count(), 2, "got: {html}");
        assert!(!html.contains("%2520"), "got: {html}");
    }

    #[test]
    fn test_absolute_and_data_image_sources_untouched() {
        let md = "![](https://example.com/a.png) ![](http://x/b.png) ![](data:image/png;base64,AAAA) ![](//cdn/c.png)";
        let html = Markdown::new(md).with_image_base("sub").render_html();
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
    fn test_cave_image_path_resolves_against_the_note_dir() {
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
    fn test_images_untouched_without_image_base() {
        let html = Markdown::new("![](img.png)").render_html();
        assert!(html.contains(r#"src="img.png""#), "got: {html}");
    }

    #[test]
    fn test_has_url_scheme() {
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
    fn test_render_for_export_flattens_wiki_links_to_text() {
        let html = Markdown::new("See [[Other Note]] and [[note|the label]].").render_for_export();
        assert!(
            html.contains("See Other Note and the label."),
            "got: {html}"
        );
        assert!(!html.contains("[["), "got: {html}");
        assert!(!html.contains("<a "), "got: {html}");
    }

    #[test]
    fn test_render_for_export_keeps_regular_links() {
        let html = Markdown::new("[ext](https://example.com)").render_for_export();
        assert!(
            html.contains(r#"<a href="https://example.com">ext</a>"#),
            "got: {html}"
        );
    }

    #[test]
    fn test_render_for_export_renders_checkboxes_as_text() {
        let html = Markdown::new("- [ ] open\n- [x] done\n").render_for_export();
        assert!(html.contains("☐ open"), "got: {html}");
        assert!(html.contains("☑ done"), "got: {html}");
        assert!(!html.contains("<input"), "got: {html}");
    }

    // ── wiki-link resolution ──────────────────────────────────────────

    #[test]
    fn test_wiki_link_no_links() {
        let note = Markdown::new("Just plain text.").render("t", |_| None);
        assert!(note.html.contains("Just plain text."), "got: {}", note.html);
        assert!(note.outgoing_links.is_empty());
    }

    #[test]
    fn test_wiki_link_resolved() {
        let note = Markdown::new("See [[my-note]] for details.").render("t", |s| {
            ["my-note"]
                .iter()
                .copied()
                .find(|&k| k.eq_ignore_ascii_case(s))
                .map(String::from)
        });
        assert!(
            note.html.contains("<a href=\"my-note\">my-note</a>"),
            "got: {}",
            note.html
        );
        assert_eq!(note.outgoing_links, ["my-note"]);
    }

    #[test]
    fn test_wiki_link_resolved_case_insensitive() {
        let note = Markdown::new("See [[My-Note]] for details.").render("t", |s| {
            ["my-note"]
                .iter()
                .copied()
                .find(|&k| k.eq_ignore_ascii_case(s))
                .map(String::from)
        });
        assert!(note.html.contains("href=\"my-note\""), "got: {}", note.html);
        assert!(note.html.contains("My-Note"), "got: {}", note.html);
        assert_eq!(note.outgoing_links, ["my-note"]);
    }

    #[test]
    fn test_wiki_link_unresolved() {
        let note = Markdown::new("See [[ghost]] here.").render("t", |s| {
            ["real-note"]
                .iter()
                .copied()
                .find(|&k| k.eq_ignore_ascii_case(s))
                .map(String::from)
        });
        assert!(note.html.contains("broken-link"), "got: {}", note.html);
        assert!(note.html.contains("ghost"), "got: {}", note.html);
        assert!(note.outgoing_links.is_empty());
    }

    #[test]
    fn test_wiki_link_multiple() {
        let notes = ["alpha", "gamma"];
        let note = Markdown::new("[[alpha]] and [[beta]] and [[gamma]].").render("t", |s| {
            notes
                .iter()
                .copied()
                .find(|&k| k.eq_ignore_ascii_case(s))
                .map(String::from)
        });
        assert!(
            note.html.contains("<a href=\"alpha\">alpha</a>"),
            "got: {}",
            note.html
        );
        assert!(
            note.html.contains("broken-link") && note.html.contains("beta"),
            "got: {}",
            note.html
        );
        assert!(
            note.html.contains("<a href=\"gamma\">gamma</a>"),
            "got: {}",
            note.html
        );
        assert_eq!(note.outgoing_links, ["alpha", "gamma"]);
    }

    #[test]
    fn test_wiki_link_in_render_populates_outgoing() {
        let notes = ["other-note"];
        let result = Markdown::new("Check [[other-note]] out.").render("my-note", |s| {
            notes
                .iter()
                .copied()
                .find(|&k| k.eq_ignore_ascii_case(s))
                .map(String::from)
        });
        assert_eq!(result.outgoing_links, ["other-note"]);
        assert!(result.html.contains("<a href=\"other-note\">"));
    }

    #[test]
    fn test_wiki_link_empty_brackets_passthrough() {
        let note = Markdown::new("[[]] is not a link.").render("t", |_| None);
        assert!(note.html.contains("[[]]"), "got: {}", note.html);
        assert!(note.outgoing_links.is_empty());
    }

    #[test]
    fn test_wiki_link_in_fenced_code_block() {
        let input = "before\n```\n[[not-a-link]]\n```\nafter [[real]]";
        let note = Markdown::new(input).render("t", |s| {
            ["not-a-link", "real"]
                .iter()
                .copied()
                .find(|&k| k.eq_ignore_ascii_case(s))
                .map(String::from)
        });
        assert!(
            !note.html.contains("<a href=\"not-a-link\">"),
            "got: {}",
            note.html
        );
        assert!(
            note.html.contains("<a href=\"real\">"),
            "got: {}",
            note.html
        );
        assert_eq!(note.outgoing_links, ["real"]);
    }

    #[test]
    fn test_wiki_link_in_tilde_code_block() {
        let input = "~~~\n[[not-a-link]]\n~~~\n[[yes]]";
        let note = Markdown::new(input).render("t", |s| {
            ["not-a-link", "yes"]
                .iter()
                .copied()
                .find(|&k| k.eq_ignore_ascii_case(s))
                .map(String::from)
        });
        assert!(
            !note.html.contains("<a href=\"not-a-link\">"),
            "got: {}",
            note.html
        );
        assert!(note.html.contains("<a href=\"yes\">"), "got: {}", note.html);
        assert_eq!(note.outgoing_links, ["yes"]);
    }

    #[test]
    fn test_wiki_link_in_inline_code() {
        let input = "See `[[not-a-link]]` and [[real]]";
        let note = Markdown::new(input).render("t", |s| {
            ["not-a-link", "real"]
                .iter()
                .copied()
                .find(|&k| k.eq_ignore_ascii_case(s))
                .map(String::from)
        });
        assert!(
            !note.html.contains("<a href=\"not-a-link\">"),
            "got: {}",
            note.html
        );
        assert!(
            note.html.contains("<a href=\"real\">"),
            "got: {}",
            note.html
        );
        assert_eq!(note.outgoing_links, ["real"]);
    }

    #[test]
    fn test_wiki_link_in_double_backtick_inline_code() {
        let input = "See ``[[not-a-link]]`` here";
        let note = Markdown::new(input).render("t", |_| Some("not-a-link".to_string()));
        assert!(
            !note.html.contains("<a href=\"not-a-link\">"),
            "got: {}",
            note.html
        );
        assert!(note.outgoing_links.is_empty());
    }

    #[test]
    fn test_wiki_link_piped() {
        let note = Markdown::new("See [[target|display text]] here.").render("t", |s| {
            ["target"]
                .iter()
                .copied()
                .find(|&k| k.eq_ignore_ascii_case(s))
                .map(String::from)
        });
        assert!(note.html.contains("href=\"target\""), "got: {}", note.html);
        assert!(note.html.contains("display text"), "got: {}", note.html);
        assert_eq!(note.outgoing_links, ["target"]);
    }

    #[test]
    fn test_wiki_link_in_fenced_code_full_pipeline() {
        let input = "```\n[[skip-me]]\n```\n\n[[resolve-me]]";
        let result = Markdown::new(input).render("test", |s| {
            ["resolve-me"]
                .iter()
                .copied()
                .find(|&k| k.eq_ignore_ascii_case(s))
                .map(String::from)
        });
        assert!(
            !result.html.contains("<a href=\"skip-me\">"),
            "got: {}",
            result.html
        );
        assert!(
            result.html.contains("<a href=\"resolve-me\">"),
            "got: {}",
            result.html
        );
        assert_eq!(result.outgoing_links, ["resolve-me"]);
    }

    // ── rename_wiki_links ─────────────────────────────────────────────

    #[test]
    fn test_rename_wiki_links_bare() {
        let out = Markdown::rename_wiki_links("See [[old]] here.", "old", "new").unwrap();
        assert_eq!(out, "See [[new]] here.");
    }

    #[test]
    fn test_rename_wiki_links_preserves_label() {
        let out = Markdown::rename_wiki_links("See [[old|My Label]].", "old", "new").unwrap();
        assert_eq!(out, "See [[new|My Label]].");
    }

    #[test]
    fn test_rename_wiki_links_case_insensitive_target() {
        let out = Markdown::rename_wiki_links("See [[Old]] here.", "old", "new").unwrap();
        assert_eq!(out, "See [[new]] here.");
    }

    #[test]
    fn test_rename_wiki_links_multiple_in_one_note() {
        let out =
            Markdown::rename_wiki_links("[[old]] and [[old|again]] and [[old]]", "old", "new")
                .unwrap();
        assert_eq!(out, "[[new]] and [[new|again]] and [[new]]");
    }

    #[test]
    fn test_rename_wiki_links_only_matched_target() {
        let out = Markdown::rename_wiki_links("[[old]] and [[other]]", "old", "new").unwrap();
        assert_eq!(out, "[[new]] and [[other]]");
    }

    #[test]
    fn test_rename_wiki_links_skips_code_block() {
        let input = "```\n[[old]]\n```\nthen [[old]]";
        let out = Markdown::rename_wiki_links(input, "old", "new").unwrap();
        assert_eq!(out, "```\n[[old]]\n```\nthen [[new]]");
    }

    #[test]
    fn test_rename_wiki_links_skips_inline_code() {
        let input = "`[[old]]` and [[old]]";
        let out = Markdown::rename_wiki_links(input, "old", "new").unwrap();
        assert_eq!(out, "`[[old]]` and [[new]]");
    }

    #[test]
    fn test_rename_wiki_links_case_insensitive_non_ascii_target() {
        // Resolution is Unicode-case-insensitive ([[övningar]] resolves to
        // note "Övningar"), so the rename rewrite must match the same way.
        let out =
            Markdown::rename_wiki_links("See [[övningar]] here.", "Övningar", "Träning").unwrap();
        assert_eq!(out, "See [[Träning]] here.");
    }

    #[test]
    fn test_rename_wiki_links_no_match_returns_none() {
        assert!(Markdown::rename_wiki_links("See [[other]] here.", "old", "new").is_none());
        assert!(Markdown::rename_wiki_links("No links at all.", "old", "new").is_none());
    }

    #[test]
    fn test_rename_wiki_links_preserves_frontmatter_and_body() {
        let input = "---\ntags:\n- a\nmodified_at: \"2026-01-01T00:00:00Z\"\n---\nLink to [[old]].";
        let out = Markdown::rename_wiki_links(input, "old", "new").unwrap();
        assert_eq!(
            out,
            "---\ntags:\n- a\nmodified_at: \"2026-01-01T00:00:00Z\"\n---\nLink to [[new]]."
        );
    }

    // ── HTML sanitization ─────────────────────────────────────────────────────

    #[test]
    fn test_raw_html_script_is_escaped() {
        let html = Markdown::new("<script>alert('xss')</script>").render_html();
        assert!(
            !html.contains("<script>"),
            "raw <script> must not pass through: {html}"
        );
    }

    #[test]
    fn test_inline_html_is_escaped() {
        let html = Markdown::new("Hello <b>bold</b> world").render_html();
        assert!(
            !html.contains("<b>bold</b>"),
            "inline HTML tags must not pass through: {html}"
        );
    }

    #[test]
    fn test_img_onerror_is_escaped() {
        let html = Markdown::new("<img src=x onerror=alert(1)>").render_html();
        assert!(
            !html.contains("<img"),
            "raw <img> tags must not pass through: {html}"
        );
    }

    #[test]
    fn test_raw_html_content_is_visible() {
        let html = Markdown::new("<div>some content</div>").render_html();
        assert!(
            html.contains("some content"),
            "text inside raw HTML should still be visible: {html}"
        );
    }

    #[test]
    fn test_markdown_formatting_still_works() {
        let html = Markdown::new("**bold** and `code`").render_html();
        assert!(html.contains("<strong>bold</strong>"), "got: {html}");
        assert!(html.contains("<code>code</code>"), "got: {html}");
    }

    #[test]
    fn test_broken_wiki_link_renders_without_raw_html() {
        let result = Markdown::new("See [[nonexistent]].").render("test", |_| None);
        assert!(
            result.html.contains("nonexistent"),
            "broken link text should be visible: {}",
            result.html
        );
        assert!(
            result.html.contains("broken-link"),
            "broken-link title should be in the rendered link: {}",
            result.html
        );
    }

    // ── render with frontmatter ───────────────────────────────────────────────

    #[test]
    fn test_render_with_frontmatter() {
        let raw = "---\ntags:\n  - rust\ncreated_at: \"2026-01-01T00:00:00Z\"\n---\n# Hello";
        let result = Markdown::new(raw).render("my-note", |_| None);
        assert_eq!(result.title, "my-note");
        let fm = result
            .frontmatter
            .as_ref()
            .expect("frontmatter should parse");
        assert_eq!(fm.tags, ["rust"]);
        assert!(fm.created_at.is_some());
        assert!(result.html.contains("<h1>"));
        assert!(
            !result.html.contains("tags:"),
            "frontmatter must not appear in HTML"
        );
    }

    #[test]
    fn test_render_without_frontmatter() {
        let raw = "# Plain note";
        let result = Markdown::new(raw).render("plain-note", |_| None);
        assert_eq!(result.title, "plain-note");
        assert!(result.frontmatter.is_none());
        assert!(result.html.contains("<h1>"));
    }

    // ── Blockquote alerts ─────────────────────────────────────────────────────

    #[test]
    fn test_alert_note() {
        let html = Markdown::new("> [!NOTE]\n> Some useful info.").render_html();
        assert!(
            html.contains("markdown-alert-note"),
            "should have note class: {html}"
        );
        assert!(html.contains("Note"), "should have Note label: {html}");
        assert!(
            html.contains("Some useful info."),
            "should have content: {html}"
        );
    }

    #[test]
    fn test_alert_tip() {
        let html = Markdown::new("> [!TIP]\n> A helpful tip.").render_html();
        assert!(
            html.contains("markdown-alert-tip"),
            "should have tip class: {html}"
        );
        assert!(html.contains("Tip"), "should have Tip label: {html}");
    }

    #[test]
    fn test_alert_important() {
        let html = Markdown::new("> [!IMPORTANT]\n> Critical info.").render_html();
        assert!(
            html.contains("markdown-alert-important"),
            "should have important class: {html}"
        );
        assert!(
            html.contains("Important"),
            "should have Important label: {html}"
        );
    }

    #[test]
    fn test_alert_warning() {
        let html = Markdown::new("> [!WARNING]\n> Be careful.").render_html();
        assert!(
            html.contains("markdown-alert-warning"),
            "should have warning class: {html}"
        );
        assert!(
            html.contains("Warning"),
            "should have Warning label: {html}"
        );
    }

    #[test]
    fn test_alert_caution() {
        let html = Markdown::new("> [!CAUTION]\n> Dangerous action.").render_html();
        assert!(
            html.contains("markdown-alert-caution"),
            "should have caution class: {html}"
        );
        assert!(
            html.contains("Caution"),
            "should have Caution label: {html}"
        );
    }

    #[test]
    fn test_regular_blockquote_unchanged() {
        let html = Markdown::new("> Just a regular quote.").render_html();
        assert!(
            html.contains("<blockquote>"),
            "regular blockquote should use <blockquote>: {html}"
        );
        assert!(
            !html.contains("markdown-alert"),
            "regular blockquote should not have alert class: {html}"
        );
    }

    #[test]
    fn test_alert_with_nested_content() {
        let input = "> [!NOTE]\n> Some text with **bold** and `code`.\n>\n> - item 1\n> - item 2";
        let html = Markdown::new(input).render_html();
        assert!(
            html.contains("markdown-alert-note"),
            "should have note class: {html}"
        );
        assert!(
            html.contains("<strong>bold</strong>"),
            "should render bold inside alert: {html}"
        );
        assert!(
            html.contains("<code>code</code>"),
            "should render code inside alert: {html}"
        );
    }
}
