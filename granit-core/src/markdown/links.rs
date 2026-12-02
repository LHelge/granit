//! Where a body's wiki-links, images, code, heading anchors and inline
//! `#tags` are, as byte ranges, for an editor that marks, follows and
//! completes links and shows images in the raw text.
//!
//! One pulldown-cmark pass with the renderer's options, so the editor, the
//! backlink index ([`Markdown::wiki_link_targets`]), the anchor index
//! ([`Markdown::anchor_ids`]), the tag index ([`Markdown::all_tags`]) and
//! link renaming see the same links and tags.
//!
//! What is being typed at a caret is asked of the spans too
//! ([`LinkSpans::link_query`], [`LinkSpans::tag_query`] and, in
//! `alerts.rs`, [`LinkSpans::alert_query`]), so an editor completes nothing
//! the reader would show as code.

use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};

use super::render::{base_options, info_language};
use super::Markdown;

/// The wiki-links, code and heading anchors of one text, in document order.
/// Every range is a byte range into the body [`Markdown::link_spans`] read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkSpans {
    /// `[[target]]` and `[[target|label]]` outside code and raw HTML.
    pub links: Vec<WikiLinkSpan>,
    /// Inline images, `![alt](src)`, outside code and raw HTML.
    pub images: Vec<ImageSpan>,
    /// Where wiki-link syntax is literal text: code blocks (fences
    /// included), inline code spans (backticks included) and raw HTML
    /// blocks. Sorted and non-overlapping.
    pub code: Vec<Range<usize>>,
    /// Headings that declare a `{#id}` attribute, ATX and setext.
    pub anchors: Vec<AnchorHeading>,
    /// Inline `#tags` in the body's text (see [`TagSpan`] for the rule).
    pub tags: Vec<TagSpan>,
}

/// One inline `#tag`: a `#` not preceded by a word character (ASCII
/// alphanumeric or `_`), followed by one or more tag characters (ASCII
/// alphanumeric, `_`, `-`, `/`), the rule zorite-editor colours `#tags` by.
/// Only plain text counts: never code, raw HTML, a link (wiki-link,
/// Markdown link, autolink, image) or a bare `http(s)://` URL, and a
/// heading's `{#id}` attribute is no tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagSpan {
    /// The `#` and the name.
    pub range: Range<usize>,
    /// The name as written, without the `#` (not normalized).
    pub name: String,
}

/// An inline `#tag` being typed at a caret ([`LinkSpans::tag_query`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagQuery {
    /// Byte offset of the `#`.
    pub start: usize,
    /// Where the tag's name ends: past the caret when the caret is inside
    /// a written tag, the caret for a bare `#`.
    pub name_end: usize,
    /// The name typed between the `#` and the caret (empty for a bare `#`).
    pub typed: String,
}

/// One inline image, `![alt](src)`. A reference-style image
/// (`![alt][ref]`) is none: its source is not written where it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageSpan {
    /// The whole image, `![` to `)`.
    pub range: Range<usize>,
    /// The source as written between the parentheses, trimmed: angle
    /// brackets and a title included (`<my image.png>`, `a.png "Title"`),
    /// the form an editor hands its image provider and
    /// [`super::cave_image_path`] takes.
    pub source: String,
}

/// An unclosed `[[` before a caret: the wiki-link being typed
/// ([`LinkSpans::link_query`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkQuery {
    /// Byte offset of the first `[` of the `[[`.
    pub start: usize,
    /// What has been typed between the `[[` and the caret.
    pub typed: String,
}

/// A byte that may stand inside a `#tag` name (`zorite_markdown::syntax::is_tag_char`).
fn is_tag_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'/')
}

/// A word byte: a `#` right after one is no tag
/// (`zorite_markdown::syntax::is_word_char`).
fn is_word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Where a bare URL starting at `start` ends, at most at `end`: up to
/// whitespace or a wrapping delimiter, less trailing punctuation
/// (`zorite_markdown::syntax::url_end`).
fn url_end(bytes: &[u8], start: usize, end: usize) -> usize {
    let mut j = start;
    while j < end
        && !bytes[j].is_ascii_whitespace()
        && !matches!(bytes[j], b'<' | b'>' | b'"' | b'`')
    {
        j += 1;
    }
    while j > start
        && matches!(
            bytes[j - 1],
            b'.' | b',' | b';' | b':' | b'!' | b'?' | b')' | b']'
        )
    {
        j -= 1;
    }
    j
}

/// The `#tags` of `run`, a stretch of `text` that is plain text as written.
fn push_tags(text: &str, run: Range<usize>, tags: &mut Vec<TagSpan>) {
    let bytes = text.as_bytes();
    let mut i = run.start;
    while i < run.end {
        let boundary = i == 0 || !is_word_byte(bytes[i - 1]);
        if boundary && bytes[i] == b'#' {
            let mut j = i + 1;
            while j < run.end && is_tag_byte(bytes[j]) {
                j += 1;
            }
            if j > i + 1 {
                tags.push(TagSpan {
                    range: i..j,
                    name: text[i + 1..j].to_string(),
                });
                i = j;
                continue;
            }
        }
        let rest = &bytes[i..run.end];
        if boundary && (rest.starts_with(b"http://") || rest.starts_with(b"https://")) {
            let j = url_end(bytes, i, run.end);
            if j > i + 8 {
                i = j;
                continue;
            }
        }
        i += 1;
    }
}

/// One wiki-link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WikiLinkSpan {
    /// The whole link, brackets included.
    pub range: Range<usize>,
    /// The target as the renderer resolves it: the part before an optional
    /// `|label`.
    pub target: String,
    /// The text after the `|`, if there is one.
    pub label: Option<String>,
}

/// A heading that declares `{#id}`, a wiki-link target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnchorHeading {
    pub id: String,
    /// The whole heading; a setext heading's starts at its text line.
    pub range: Range<usize>,
}

/// A heading of a body, ATX or setext, with or without an anchor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// 1 to 6.
    pub level: u8,
    /// The heading's text without its markers or `{#id}` attribute.
    pub text: String,
    /// The whole heading; a setext heading's starts at its text line.
    pub range: Range<usize>,
}

impl LinkSpans {
    /// The wiki-link covering byte `offset`, if any.
    pub fn link_at(&self, offset: usize) -> Option<&WikiLinkSpan> {
        let ix = self.links.partition_point(|link| link.range.end <= offset);
        self.links
            .get(ix)
            .filter(|link| link.range.contains(&offset))
    }

    /// The inline `#tag` covering byte `offset`, if any.
    pub fn tag_at(&self, offset: usize) -> Option<&TagSpan> {
        let ix = self.tags.partition_point(|tag| tag.range.end <= offset);
        self.tags.get(ix).filter(|tag| tag.range.contains(&offset))
    }

    /// Whether byte `offset` lies in code or raw HTML (see [`Self::code`]).
    pub fn in_code(&self, offset: usize) -> bool {
        let ix = self.code.partition_point(|range| range.end <= offset);
        self.code
            .get(ix)
            .is_some_and(|range| range.contains(&offset))
    }

    /// The start of the heading that declares `id`, compared
    /// case-insensitively like [`crate::cave::Cave::resolve_link`].
    pub fn anchor_offset(&self, id: &str) -> Option<usize> {
        let want = id.to_lowercase();
        self.anchors
            .iter()
            .find(|anchor| anchor.id.to_lowercase() == want)
            .map(|anchor| anchor.range.start)
    }

    /// The wiki-link being typed at `cursor` in `text`, the text these spans
    /// were found in: the last `[[` on the caret's line before the caret,
    /// with no `]` or `|` between it and the caret, and not in code or raw
    /// HTML. A caret inside a character counts from that character's start.
    /// `None` when no link is being typed.
    pub fn link_query(&self, text: &str, cursor: usize) -> Option<LinkQuery> {
        let cursor = floor_char_boundary(text, cursor);
        let line_start = text[..cursor].rfind('\n').map_or(0, |at| at + 1);
        let before = &text[line_start..cursor];
        let open = before.rfind("[[")?;
        let typed = &before[open + 2..];
        if typed.contains([']', '|']) {
            return None;
        }
        let start = line_start + open;
        if self.in_code(start) {
            return None;
        }
        Some(LinkQuery {
            start,
            typed: typed.to_string(),
        })
    }

    /// The inline `#tag` being typed at `cursor` in `text`, the text these
    /// spans were found in (it is passed again because the spans do not
    /// keep it): the caret stands right after a `#` and tag characters, and
    /// that `#` starts a tag by [`TagSpan`]'s rule, so never in code, raw
    /// HTML, a link or a URL, nor glued to a word. A bare `#` (nothing typed
    /// yet, nothing after it) counts when a name typed there would make it a
    /// tag; a heading's `# ` does not, since the space ends the query.
    /// `None` when no tag is being typed.
    pub fn tag_query(&self, text: &str, cursor: usize) -> Option<TagQuery> {
        if cursor > text.len() || !text.is_char_boundary(cursor) {
            return None;
        }
        let bytes = text.as_bytes();
        let mut name_start = cursor;
        while name_start > 0 && is_tag_byte(bytes[name_start - 1]) {
            name_start -= 1;
        }
        if name_start == 0 || bytes[name_start - 1] != b'#' {
            return None;
        }
        let start = name_start - 1;
        let typed = text[name_start..cursor].to_string();
        if let Some(tag) = self
            .tags
            .iter()
            .find(|tag| tag.range.start == start && tag.range.end >= cursor)
        {
            return Some(TagQuery {
                start,
                name_end: tag.range.end,
                typed,
            });
        }
        // A written name that is no tag, or a `#` followed by one, is not
        // being typed as a tag.
        if !typed.is_empty() || bytes.get(cursor).copied().is_some_and(is_tag_byte) {
            return None;
        }
        // A bare `#`: would it be a tag with a name? (A lone `#` line is an
        // empty heading to the parser, but `#a` is a paragraph.)
        let mut probe = String::with_capacity(text.len() + 1);
        probe.push_str(&text[..cursor]);
        probe.push('a');
        probe.push_str(&text[cursor..]);
        Markdown::body_only(&probe)
            .link_spans()
            .tag_at(start)
            .filter(|tag| tag.range.start == start)
            .map(|_| TagQuery {
                start,
                name_end: cursor,
                typed,
            })
    }
}

/// `offset` clamped to `text` and moved down to a character boundary.
fn floor_char_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// The source of the inline image `![alt](src)` ending at `end`, whose alt
/// text ends at or before `alt_end`: what stands between the `](` and the
/// closing `)`, trimmed.
fn image_source(text: &str, alt_end: usize, end: usize) -> Option<String> {
    let rest = text.get(alt_end..end)?;
    let open = rest.find("](")?;
    let inner = rest[open + 2..].strip_suffix(')')?;
    Some(inner.trim().to_string())
}

/// The options every wiki-link aware pass parses with: the renderer's.
pub(super) fn link_options() -> Options {
    let mut options = base_options();
    options.insert(Options::ENABLE_WIKILINKS);
    options
}

impl Markdown<'_> {
    /// Find the wiki-links, inline images, code, heading anchors and inline
    /// `#tags` of the body. Offsets are into [`Self::body`].
    pub fn link_spans(&self) -> LinkSpans {
        let text = self.body();
        let mut spans = LinkSpans::default();
        // A code block or HTML block covers everything up to its end, so
        // events inside it are skipped.
        let mut covered_until = 0;
        // Inside a link or image (its text and destination hold no tags).
        let mut link_depth = 0usize;
        // The images open around the current event: whether each is inline,
        // and where the last event of its alt text ended so far.
        let mut images: Vec<(bool, usize)> = Vec::new();
        // The plain text outside links, as runs of adjacent text events
        // whose source is their text (an entity or escape is not).
        let mut runs: Vec<Range<usize>> = Vec::new();
        for (event, range) in Parser::new_ext(text, link_options()).into_offset_iter() {
            if range.start < covered_until {
                continue;
            }
            if let Some((_, alt_end)) = images.last_mut() {
                if !matches!(event, Event::End(TagEnd::Image)) {
                    *alt_end = (*alt_end).max(range.end);
                }
            }
            match &event {
                Event::Start(Tag::Image { link_type, .. }) => {
                    images.push((*link_type == LinkType::Inline, range.start + 2));
                }
                Event::End(TagEnd::Image) => {
                    if let Some((true, alt_end)) = images.pop() {
                        if let Some(source) = image_source(text, alt_end, range.end) {
                            spans.images.push(ImageSpan {
                                range: range.clone(),
                                source,
                            });
                        }
                    }
                }
                _ => {}
            }
            match &event {
                Event::Start(Tag::Link { .. } | Tag::Image { .. }) => link_depth += 1,
                Event::End(TagEnd::Link | TagEnd::Image) => {
                    link_depth = link_depth.saturating_sub(1)
                }
                Event::Text(part) if link_depth == 0 && text[range.clone()] == **part => {
                    match runs.last_mut() {
                        Some(run) if run.end == range.start => run.end = range.end,
                        _ => runs.push(range.clone()),
                    }
                }
                _ => {}
            }
            match event {
                Event::Start(Tag::Link {
                    link_type: LinkType::WikiLink { has_pothole },
                    dest_url,
                    ..
                }) => {
                    let label = has_pothole
                        .then(|| text[range.clone()].strip_suffix("]]"))
                        .flatten()
                        .and_then(|inner| inner.split_once('|'))
                        .map(|(_, label)| label.to_string());
                    spans.links.push(WikiLinkSpan {
                        range,
                        target: dest_url.to_string(),
                        label,
                    });
                }
                Event::Start(Tag::Heading { id: Some(id), .. }) => {
                    spans.anchors.push(AnchorHeading {
                        id: id.to_string(),
                        range,
                    });
                }
                Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock) => {
                    covered_until = range.end;
                    spans.code.push(range);
                }
                Event::Code(_) => spans.code.push(range),
                _ => {}
            }
        }
        for run in runs {
            push_tags(text, run, &mut spans.tags);
        }
        spans
    }

    /// Whether `name` can be written as an inline `#tag` whole: one or more
    /// tag characters (see [`TagSpan`]). A frontmatter tag such as `möte`
    /// or `work log` cannot (`#möte` reads as the tag `m`). Associated, not
    /// a method: it judges a tag name, not a document.
    pub fn is_tag_name(name: &str) -> bool {
        !name.is_empty() && name.bytes().all(is_tag_byte)
    }

    /// The headings of the body in document order, from the same parse as
    /// [`Markdown::link_spans`]: a `#` line inside a code block or raw HTML
    /// is no heading. Offsets are into [`Self::body`].
    pub fn headings(&self) -> Vec<Heading> {
        let text = self.body();
        let mut headings = Vec::new();
        let mut open: Option<Heading> = None;
        for (event, range) in Parser::new_ext(text, link_options()).into_offset_iter() {
            match event {
                Event::Start(Tag::Heading { level, .. }) => {
                    open = Some(Heading {
                        level: level as u8,
                        text: String::new(),
                        range,
                    });
                }
                Event::End(TagEnd::Heading(_)) => {
                    if let Some(mut heading) = open.take() {
                        heading.text = heading.text.trim().to_string();
                        headings.push(heading);
                    }
                }
                Event::Text(part) | Event::Code(part) => {
                    if let Some(heading) = open.as_mut() {
                        heading.text.push_str(&part);
                    }
                }
                Event::SoftBreak | Event::HardBreak => {
                    if let Some(heading) = open.as_mut() {
                        heading.text.push(' ');
                    }
                }
                _ => {}
            }
        }
        headings
    }

    /// Which lines of the body (0-based, split on `\n`) belong to a code
    /// block (fenced, with its fences, or indented) or to a table: the lines
    /// a plain-text view of the source draws in the monospace font, so their
    /// columns line up.
    pub fn preformatted_lines(&self) -> Vec<bool> {
        let text = self.body();
        let starts: Vec<usize> = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(at, _)| at + 1))
            .collect();
        let mut lines = vec![false; starts.len()];
        for (event, range) in Parser::new_ext(text, link_options()).into_offset_iter() {
            if !matches!(event, Event::Start(Tag::CodeBlock(_) | Tag::Table(_))) {
                continue;
            }
            let first = starts.partition_point(|start| *start <= range.start) - 1;
            for (line, start) in starts.iter().enumerate().skip(first) {
                if *start >= range.end {
                    break;
                }
                lines[line] = true;
            }
        }
        lines
    }

    /// The start of every fenced code block of the body whose info string's
    /// first word is `lang`, in document order. A block inside a blockquote
    /// or list starts at its fence.
    pub fn fenced_block_starts(&self, lang: &str) -> Vec<usize> {
        Parser::new_ext(self.body(), link_options())
            .into_offset_iter()
            .filter_map(|(event, range)| match event {
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info)))
                    if info_language(&info) == lang =>
                {
                    Some(range.start)
                }
                _ => None,
            })
            .collect()
    }

    /// The destinations of the links of the body that start with `scheme`,
    /// without it, in document order: a link in code is no link.
    pub fn link_destinations(&self, scheme: &str) -> Vec<String> {
        Parser::new_ext(self.body(), link_options())
            .filter_map(|event| match event {
                Event::Start(Tag::Link { dest_url, .. }) => {
                    dest_url.strip_prefix(scheme).map(str::to_string)
                }
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fenced_blocks_are_found_by_their_language() {
        let text = "> [!user]\n> Hi\n\n```granit-thought 4\nHm.\n```\n\nSo\n\n````granit-thought 2\n```\n````\n\n```rust\nx\n```\n";
        let starts = Markdown::body_only(text).fenced_block_starts("granit-thought");
        let found: Vec<&str> = starts.iter().map(|&at| &text[at..at + 5]).collect();
        assert_eq!(found, ["```gr", "````g"]);
        assert_eq!(starts[0], text.find("```granit-thought 4").unwrap());
        assert!(Markdown::body_only(text)
            .fenced_block_starts("granit")
            .is_empty());
    }

    #[test]
    fn a_fence_language_ends_at_any_whitespace() {
        let text =
            "```mermaid\ttitle\na\n```\n\n```mermaid title more\nb\n```\n\n```mermaidish\nc\n```\n";
        let starts = Markdown::body_only(text).fenced_block_starts("mermaid");
        assert_eq!(
            starts,
            [
                text.find("```mermaid\t").unwrap(),
                text.find("```mermaid ").unwrap()
            ]
        );
    }

    #[test]
    fn link_destinations_of_a_scheme_leave_out_code_and_others() {
        let text = "[a](<wiki:a>) and [the car](<wiki:Volvo>) `[x](<wiki:x>)` [w](https://x.y)\n\n> [!user]\n> [b](<wiki:b c>)\n";
        assert_eq!(
            Markdown::body_only(text).link_destinations("wiki:"),
            ["a", "Volvo", "b c"]
        );
    }

    #[test]
    fn preformatted_lines_are_code_blocks_and_tables() {
        let text = "Intro\n\n```rust\nlet a = 1;\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nOutro `code`\n";
        let lines = Markdown::body_only(text).preformatted_lines();
        let marked: Vec<usize> = (0..lines.len()).filter(|line| lines[*line]).collect();
        assert_eq!(marked, vec![2, 3, 4, 6, 7, 8]);
        assert_eq!(lines.len(), text.split('\n').count());
        assert_eq!(Markdown::body_only("").preformatted_lines(), vec![false]);
    }

    fn link_spans(text: &str) -> LinkSpans {
        Markdown::body_only(text).link_spans()
    }

    #[test]
    fn spans_of_a_whole_file_are_offsets_into_its_body() {
        let raw = "---\ntags: [x]\n---\nSee [[a]] #b\n";
        let md = Markdown::new(raw);
        let spans = md.link_spans();
        assert_eq!(&md.body()[spans.links[0].range.clone()], "[[a]]");
        let names: Vec<&str> = spans.tags.iter().map(|tag| tag.name.as_str()).collect();
        assert_eq!(names, ["b"], "the frontmatter's YAML holds no tags");
    }

    fn targets(text: &str) -> Vec<String> {
        link_spans(text)
            .links
            .into_iter()
            .map(|link| link.target)
            .collect()
    }

    fn code(text: &str) -> Vec<&str> {
        link_spans(text)
            .code
            .into_iter()
            .map(|range| &text[range])
            .collect()
    }

    #[test]
    fn links_carry_target_label_and_byte_range() {
        let text = "Åäö [[Räksmörgås och kaffe|fika]] and [[Test note]].";
        let spans = link_spans(text);
        assert_eq!(spans.links.len(), 2);
        let fika = &spans.links[0];
        assert_eq!(&text[fika.range.clone()], "[[Räksmörgås och kaffe|fika]]");
        assert_eq!(fika.target, "Räksmörgås och kaffe");
        assert_eq!(fika.label.as_deref(), Some("fika"));
        assert_eq!(spans.links[1].label, None);
        assert_eq!(
            spans.link_at(fika.range.start).unwrap().target,
            "Räksmörgås och kaffe"
        );
        assert_eq!(spans.link_at(fika.range.end), None);
        assert_eq!(spans.link_at(0), None);
        assert_eq!(
            spans.link_at(text.len() - 3).unwrap().target,
            "Test note",
            "inside the second link"
        );
    }

    #[test]
    fn links_are_what_the_renderer_links() {
        // Empty targets are text, embeds are images, and the target is not
        // trimmed (the resolver sees it as written).
        assert_eq!(
            targets("[[ spaced | label ]] [[]] [[|x]] ![[embed]] [[[a]]"),
            [" spaced ", "a"]
        );
        let md = "[[a]] `[[b]]` [[c|d]]\n\n```\n[[e]]\n```\n";
        assert_eq!(targets(md), Markdown::new(md).wiki_link_targets());
    }

    #[test]
    fn code_covers_fences_indented_blocks_and_spans() {
        let text = "a `b` c\n```rust\nx\n```\nd ``e ` f`` g `h\n~~~~\ny\n~~~\nz\n";
        assert_eq!(
            code(text),
            ["`b`", "```rust\nx\n```", "``e ` f``", "~~~~\ny\n~~~\nz\n"]
        );
        let text = "Para\n\n    [[a]] code\n\tmore\n\nAfter [[b]]\n";
        // An indented block starts after the first line's indentation.
        assert_eq!(code(text), ["[[a]] code\n\tmore\n"]);
        assert_eq!(targets(text), ["b"]);
        // Indentation that continues a paragraph or a list item is not code.
        assert!(code("Para\n    [[a]]\n").is_empty());
        assert!(code("- item\n\n    [[a]]\n").is_empty());
        // A code span may wrap within its paragraph, not across blocks.
        let text = "One `[[a]]\nstill code` and [[b]].\n\nNew `para\n\nnot` [[c]]\n";
        assert_eq!(code(text), ["`[[a]]\nstill code`"]);
        assert_eq!(targets(text), ["b", "c"]);
    }

    #[test]
    fn html_blocks_hold_no_links() {
        let text = "<div>\n[[x]]\n</div>\n\n[[y]]";
        assert_eq!(targets(text), ["y"]);
        let spans = link_spans(text);
        assert!(spans.in_code(text.find("[[x").unwrap()));
        assert!(!spans.in_code(text.find("[[y").unwrap()));
    }

    #[test]
    fn blockquotes_hold_links_and_indented_code() {
        let text = "> See [[a]]\n>\n>     [[b]]\n";
        assert_eq!(targets(text), ["a"]);
        let spans = link_spans(text);
        assert!(spans.in_code(text.find("[[b").unwrap()));
        assert!(!spans.in_code(text.find("[[a").unwrap()));
    }

    #[test]
    fn anchors_are_atx_and_setext_headings_with_an_id() {
        let text = "Intro\n\n## Volvo {#volvo}\n\nSaab {#Saab-anchor .cls}\n----\n\n\
                    # Plain\n\n```\n# Code {#code}\n```\n\n> # Quoted {#quoted}\n";
        let spans = link_spans(text);
        let ids: Vec<&str> = spans.anchors.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["volvo", "Saab-anchor", "quoted"]);
        assert_eq!(ids, Markdown::new(text).anchor_ids());
        let at = spans.anchor_offset("VOLVO").unwrap();
        assert!(text[at..].starts_with("## Volvo"));
        let at = spans.anchor_offset("saab-anchor").unwrap();
        assert!(
            text[at..].starts_with("Saab {#"),
            "setext starts at its text"
        );
        let at = spans.anchor_offset("quoted").unwrap();
        assert!(text[at..].starts_with("# Quoted"));
        assert_eq!(spans.anchor_offset("code"), None);
        assert_eq!(spans.anchor_offset("plain"), None);
        assert_eq!(link_spans("#A {#a}\n").anchor_offset("a"), None);
        assert_eq!(link_spans("x\n\n# Ö {#ö}\n").anchor_offset("Ö"), Some(3));
    }

    #[test]
    fn headings_are_atx_and_setext_outside_code() {
        let text = "Intro\n\n## Volvo {#volvo}\n\nSaab `V8` [[cars|bilar]]\n----\n\n\
                    ```\n# Code\n```\n\n<div>\n# Html\n</div>\n\n> # Quoted\n\n    # indented\n";
        let headings = Markdown::body_only(text).headings();
        let found: Vec<(u8, &str, &str)> = headings
            .iter()
            .map(|h| {
                let line = text[h.range.start..].lines().next().unwrap();
                (h.level, h.text.as_str(), line)
            })
            .collect();
        assert_eq!(
            found,
            [
                (2, "Volvo", "## Volvo {#volvo}"),
                (2, "Saab V8 bilar", "Saab `V8` [[cars|bilar]]"),
                (1, "Quoted", "# Quoted"),
            ]
        );
        assert!(Markdown::body_only("").headings().is_empty());
    }

    fn tag_names(text: &str) -> Vec<String> {
        link_spans(text)
            .tags
            .into_iter()
            .map(|tag| tag.name)
            .collect()
    }

    #[test]
    fn tags_carry_their_name_and_range() {
        let text = "Ett #Arbete och #a/b-c_d.\n#start of a line\n";
        let spans = link_spans(text);
        let found: Vec<(&str, &str)> = spans
            .tags
            .iter()
            .map(|tag| (&text[tag.range.clone()], tag.name.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("#Arbete", "Arbete"),
                ("#a/b-c_d", "a/b-c_d"),
                ("#start", "start")
            ]
        );
        let at = text.find("#a/b").unwrap();
        assert_eq!(spans.tag_at(at + 3).unwrap().name, "a/b-c_d");
        assert_eq!(spans.tag_at(at - 1), None);
        assert_eq!(spans.tag_at(text.find(".\n").unwrap()), None);
    }

    #[test]
    fn a_tag_follows_the_editors_rule() {
        // Glued to a word, no name, a non-ASCII start: no tag. A non-ASCII
        // character ends the name, a digit-only name is one (as coloured).
        assert!(tag_names("a#b x_#y # z #").is_empty());
        assert!(tag_names("#åker").is_empty());
        assert_eq!(
            tag_names("#kaffeö (#123) å#x *#em* #a.b"),
            ["kaffe", "123", "x", "em", "a"]
        );
        // A heading's `#` is followed by a space; its text may hold tags.
        assert_eq!(tag_names("# Heading\n\n## Two #in-it ##\n"), ["in-it"]);
        assert!(tag_names("## Volvo {#volvo}\n").is_empty());
        assert_eq!(
            tag_names("> #quoted\n\n- [ ] #task\n\n| #cell |\n|---|\n"),
            ["quoted", "task", "cell"]
        );
    }

    #[test]
    fn no_tag_in_code_html_links_or_urls() {
        let text = "`#code` and\n\n```\n#fenced\n```\n\n    #indented\n\n<div>\n#html\n</div>\n\n\
                    <span style=\"color: #e03e3e\">#inline</span>\n\n\
                    [[a#b]] [[x|#y]] [text #t](https://x.se/#dest) <https://x.se/#auto>\n\
                    ![#alt](i.png) https://x.se/#frag http://y.se/p#q, then #after\n";
        assert_eq!(tag_names(text), ["inline", "after"]);
        assert_eq!(tag_names("see (https://x.se). #next"), ["next"]);
    }

    #[test]
    fn all_tags_are_frontmatter_then_inline_normalized_once() {
        let md = Markdown::new("---\ntags: [Work, plan]\n---\n#plan and #Home, #work, #home\n");
        assert_eq!(md.all_tags(), ["work", "plan", "home"]);
        assert_eq!(md.tags(), ["Work", "plan"], "tags() stays the frontmatter");
        assert_eq!(
            Markdown::new("No tags here.").all_tags(),
            Vec::<String>::new()
        );
        assert_eq!(
            Markdown::body_only("#a #b").merge_tags(&["B".to_string()]),
            ["b", "a"]
        );
    }

    fn tag_query(text: &str, cursor: usize) -> Option<TagQuery> {
        link_spans(text).tag_query(text, cursor)
    }

    #[test]
    fn a_tag_being_typed_is_found_by_the_tag_rule() {
        assert_eq!(
            tag_query("Plan #wo", 8),
            Some(TagQuery {
                start: 5,
                name_end: 8,
                typed: "wo".into()
            })
        );
        // A caret inside a written tag: the name runs on past it.
        let mid = tag_query("x #work y", 5).unwrap();
        assert_eq!((mid.start, mid.name_end, mid.typed.as_str()), (2, 7, "wo"));
        // A bare `#`, at a line start (an empty heading to the parser) too.
        assert_eq!(tag_query("x #", 3).unwrap().typed, "");
        assert_eq!(tag_query("#", 1).unwrap().start, 0);
        assert_eq!(tag_query("a\n#\nb", 3).unwrap().start, 2);
        for (text, cursor) in [
            ("word#", 5),
            ("word#wo", 7),
            ("# ", 2),
            ("# Heading", 9),
            ("`#wo`", 4),
            ("`#`", 2),
            ("```\n#wo\n```", 7),
            ("[x](https://x.se/#wo)", 20),
            ("https://x.se/#", 14),
            ("plain", 5),
            ("#å", 3),
            ("#", 0),
        ] {
            assert_eq!(tag_query(text, cursor), None, "{text:?} at {cursor}");
        }
    }

    fn link_query(text: &str, cursor: usize) -> Option<LinkQuery> {
        link_spans(text).link_query(text, cursor)
    }

    #[test]
    fn link_query_finds_the_unclosed_link_before_the_caret() {
        let text = "See [[Räk";
        assert_eq!(
            link_query(text, text.len()),
            Some(LinkQuery {
                start: 4,
                typed: "Räk".into()
            })
        );
        assert_eq!(link_query("x [[", 4).unwrap().typed, "");
        assert_eq!(
            link_query("[[Long note f", 13).unwrap().typed,
            "Long note f"
        );
        assert_eq!(link_query("[[ab]]", 4).unwrap().typed, "ab");
        // A mid-character caret snaps down instead of panicking.
        assert_eq!(link_query("[[å", 3).unwrap().typed, "");
    }

    #[test]
    fn link_query_ends_at_a_bracket_a_pipe_or_a_line_break() {
        assert_eq!(link_query("[[a]] b", 7), None);
        assert_eq!(link_query("[[a|b", 5), None);
        assert_eq!(link_query("[[a\nb", 5), None);
        assert_eq!(link_query("plain", 5), None);
    }

    #[test]
    fn link_query_is_off_inside_code() {
        assert_eq!(link_query("`[[a` b`", 4), None);
        assert_eq!(link_query("```\n[[a", 7), None);
        let fenced = "```\nx\n```\n[[a";
        assert!(link_query(fenced, fenced.len()).is_some());
        // An unclosed backtick is not code.
        assert!(link_query("`[[a", 4).is_some());
        // Indented code and a code span wrapping onto the caret's line.
        let indented = "Para\n\n    [[a";
        assert_eq!(link_query(indented, indented.len()), None);
        assert_eq!(link_query("`x\n[[a` y", 6), None);
        // Nor in raw HTML, where the renderer links nothing either.
        assert_eq!(link_query("<div>\n[[a\n</div>\n", 9), None);
    }

    fn image_sources(text: &str) -> Vec<String> {
        link_spans(text)
            .images
            .into_iter()
            .map(|image| image.source)
            .collect()
    }

    #[test]
    fn images_carry_their_source_as_written() {
        let text = "![a](one.png)\nText ![b](two.png \"t\") and ![](three.svg){width=40}\n\
                    ![c](<my image.png>) [![d](linked.png)](https://x.se) ![*e* `f`](six.png)\n\
                    ![no close](x\n[not](image.png)\n";
        assert_eq!(
            image_sources(text),
            [
                "one.png",
                "two.png \"t\"",
                "three.svg",
                "<my image.png>",
                "linked.png",
                "six.png"
            ]
        );
        let spans = link_spans(text);
        assert_eq!(&text[spans.images[0].range.clone()], "![a](one.png)");
    }

    #[test]
    fn no_image_in_code_html_or_by_reference() {
        let text = "`![code](a.png)`\n\n```\n![fenced](b.png)\n```\n\n    ![indented](c.png)\n\n\
                    <div>\n![html](d.png)\n</div>\n\n![ref][r]\n\n[r]: e.png\n\nThen ![ok](f.png)\n";
        assert_eq!(image_sources(text), ["f.png"]);
    }

    #[test]
    fn a_tag_name_is_tag_characters_only() {
        for name in ["work", "area/sub-topic", "a_1", "123"] {
            assert!(Markdown::is_tag_name(name), "{name:?}");
        }
        for name in ["", "möte", "work log", "#work", "a.b"] {
            assert!(!Markdown::is_tag_name(name), "{name:?}");
        }
        // As the text reads it: the whole name is one tag.
        assert_eq!(tag_names("#area/sub-topic"), ["area/sub-topic"]);
    }

    #[test]
    fn in_code_handles_unclosed_constructs() {
        // An unclosed fence runs to the end; an unmatched backtick is text.
        let text = "```\n[[a";
        assert!(link_spans(text).in_code(4));
        assert!(!link_spans("`[[a").in_code(1));
        assert!(link_spans("`[[a` b`").in_code(1));
    }

    /// A body the size of the largest note in daily use (6,907 lines,
    /// ~226 KB): mixed paragraphs, links, headings, lists and code.
    fn large_body() -> String {
        let mut body = String::new();
        let mut lines = 0;
        let mut n = 0;
        while lines < 6907 {
            n += 1;
            let section = format!(
                "## Section {n} {{#section-{n}}}\n\n\
                 Paragraph {n} links [[Note {n}]] and [[Other|label {n}]] with `code {n}`\n\
                 and continues with some **bold** text, *emphasis* and a [link](https://x.se),\n\
                 then rambles on for a while so that the line is about as long as prose is.\n\n\
                 - item [[List {n}]] with a little more text after the link itself\n\
                 - [ ] task {n} that also has a description long enough to wrap once\n\n\
                 ```rust\nfn f{n}() {{ \"[[not a link]]\" }}\n```\n\n\
                 > Quote with [[Quoted {n}]], attributed to nobody in particular.\n\n"
            );
            lines += section.matches('\n').count();
            body.push_str(&section);
        }
        body
    }

    #[test]
    fn a_large_body_finds_every_link_code_span_and_anchor() {
        let body = large_body();
        let spans = link_spans(&body);
        let sections = spans.anchors.len();
        assert_eq!(spans.links.len(), sections * 4);
        assert_eq!(spans.code.len(), sections * 2);
        assert!(spans
            .anchor_offset(&format!("section-{sections}"))
            .is_some());
    }
}
