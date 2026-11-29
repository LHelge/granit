//! Where a body's wiki-links, code and heading anchors are, as byte ranges,
//! for an editor that marks, follows and completes links in the raw text.
//!
//! One pulldown-cmark pass with the renderer's options, so the editor, the
//! backlink index ([`Markdown::wiki_link_targets`]), the anchor index
//! ([`Markdown::anchor_ids`]) and link renaming see the same links.

use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};

use super::render::base_options;
use super::Markdown;

/// The wiki-links, code and heading anchors of one text, in document order.
/// Every range is a byte range into the text passed to
/// [`Markdown::link_spans`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkSpans {
    /// `[[target]]` and `[[target|label]]` outside code and raw HTML.
    pub links: Vec<WikiLinkSpan>,
    /// Where wiki-link syntax is literal text: code blocks (fences
    /// included), inline code spans (backticks included) and raw HTML
    /// blocks. Sorted and non-overlapping.
    pub code: Vec<Range<usize>>,
    /// Headings that declare a `{#id}` attribute, ATX and setext.
    pub anchors: Vec<AnchorHeading>,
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
}

/// The options every wiki-link aware pass parses with: the renderer's.
pub(super) fn link_options() -> Options {
    let mut options = base_options();
    options.insert(Options::ENABLE_WIKILINKS);
    options
}

impl Markdown<'_> {
    /// Find the wiki-links, code and heading anchors of `text` (a note body,
    /// or a whole file: frontmatter holds none of them). Offsets are into
    /// `text`.
    pub fn link_spans(text: &str) -> LinkSpans {
        let mut spans = LinkSpans::default();
        // A code block or HTML block covers everything up to its end, so
        // events inside it are skipped.
        let mut covered_until = 0;
        for (event, range) in Parser::new_ext(text, link_options()).into_offset_iter() {
            if range.start < covered_until {
                continue;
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
        spans
    }

    /// The headings of `text` in document order, from the same parse as
    /// [`Markdown::link_spans`]: a `#` line inside a code block or raw HTML
    /// is no heading. Offsets are into `text`.
    pub fn headings(text: &str) -> Vec<Heading> {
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

    /// Which lines of `text` (0-based, split on `\n`) belong to a code block
    /// (fenced, with its fences, or indented) or to a table: the lines a
    /// plain-text view of the source draws in the monospace font, so their
    /// columns line up.
    pub fn preformatted_lines(text: &str) -> Vec<bool> {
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

    /// The start of every fenced code block of `text` whose info string's
    /// first word is `lang`, in document order. A block inside a blockquote
    /// or list starts at its fence.
    pub fn fenced_block_starts(text: &str, lang: &str) -> Vec<usize> {
        Parser::new_ext(text, link_options())
            .into_offset_iter()
            .filter_map(|(event, range)| match event {
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info)))
                    if info.split_whitespace().next() == Some(lang) =>
                {
                    Some(range.start)
                }
                _ => None,
            })
            .collect()
    }

    /// The destinations of the links of `text` that start with `scheme`,
    /// without it, in document order: a link in code is no link.
    pub fn link_destinations(text: &str, scheme: &str) -> Vec<String> {
        Parser::new_ext(text, link_options())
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
        let starts = Markdown::fenced_block_starts(text, "granit-thought");
        let found: Vec<&str> = starts.iter().map(|&at| &text[at..at + 5]).collect();
        assert_eq!(found, ["```gr", "````g"]);
        assert_eq!(starts[0], text.find("```granit-thought 4").unwrap());
        assert!(Markdown::fenced_block_starts(text, "granit").is_empty());
    }

    #[test]
    fn link_destinations_of_a_scheme_leave_out_code_and_others() {
        let text = "[a](<wiki:a>) and [the car](<wiki:Volvo>) `[x](<wiki:x>)` [w](https://x.y)\n\n> [!user]\n> [b](<wiki:b c>)\n";
        assert_eq!(
            Markdown::link_destinations(text, "wiki:"),
            ["a", "Volvo", "b c"]
        );
    }

    #[test]
    fn preformatted_lines_are_code_blocks_and_tables() {
        let text = "Intro\n\n```rust\nlet a = 1;\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nOutro `code`\n";
        let lines = Markdown::preformatted_lines(text);
        let marked: Vec<usize> = (0..lines.len()).filter(|line| lines[*line]).collect();
        assert_eq!(marked, vec![2, 3, 4, 6, 7, 8]);
        assert_eq!(lines.len(), text.split('\n').count());
        assert_eq!(Markdown::preformatted_lines(""), vec![false]);
    }

    fn targets(text: &str) -> Vec<String> {
        Markdown::link_spans(text)
            .links
            .into_iter()
            .map(|link| link.target)
            .collect()
    }

    fn code(text: &str) -> Vec<&str> {
        Markdown::link_spans(text)
            .code
            .into_iter()
            .map(|range| &text[range])
            .collect()
    }

    #[test]
    fn links_carry_target_label_and_byte_range() {
        let text = "Åäö [[Räksmörgås och kaffe|fika]] and [[Test note]].";
        let spans = Markdown::link_spans(text);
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
        let spans = Markdown::link_spans(text);
        assert!(spans.in_code(text.find("[[x").unwrap()));
        assert!(!spans.in_code(text.find("[[y").unwrap()));
    }

    #[test]
    fn blockquotes_hold_links_and_indented_code() {
        let text = "> See [[a]]\n>\n>     [[b]]\n";
        assert_eq!(targets(text), ["a"]);
        let spans = Markdown::link_spans(text);
        assert!(spans.in_code(text.find("[[b").unwrap()));
        assert!(!spans.in_code(text.find("[[a").unwrap()));
    }

    #[test]
    fn anchors_are_atx_and_setext_headings_with_an_id() {
        let text = "Intro\n\n## Volvo {#volvo}\n\nSaab {#Saab-anchor .cls}\n----\n\n\
                    # Plain\n\n```\n# Code {#code}\n```\n\n> # Quoted {#quoted}\n";
        let spans = Markdown::link_spans(text);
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
        assert_eq!(Markdown::link_spans("#A {#a}\n").anchor_offset("a"), None);
        assert_eq!(
            Markdown::link_spans("x\n\n# Ö {#ö}\n").anchor_offset("Ö"),
            Some(3)
        );
    }

    #[test]
    fn headings_are_atx_and_setext_outside_code() {
        let text = "Intro\n\n## Volvo {#volvo}\n\nSaab `V8` [[cars|bilar]]\n----\n\n\
                    ```\n# Code\n```\n\n<div>\n# Html\n</div>\n\n> # Quoted\n\n    # indented\n";
        let headings = Markdown::headings(text);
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
        assert!(Markdown::headings("").is_empty());
    }

    #[test]
    fn in_code_handles_unclosed_constructs() {
        // An unclosed fence runs to the end; an unmatched backtick is text.
        let text = "```\n[[a";
        assert!(Markdown::link_spans(text).in_code(4));
        assert!(!Markdown::link_spans("`[[a").in_code(1));
        assert!(Markdown::link_spans("`[[a` b`").in_code(1));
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
    fn a_large_body_is_scanned_per_edit_fast() {
        let body = large_body();
        let start = std::time::Instant::now();
        let spans = Markdown::link_spans(&body);
        let elapsed = start.elapsed();
        eprintln!(
            "link_spans: {} lines, {} bytes in {elapsed:?}",
            body.lines().count(),
            body.len()
        );
        let sections = spans.anchors.len();
        assert_eq!(spans.links.len(), sections * 4);
        assert_eq!(spans.code.len(), sections * 2);
        assert!(spans
            .anchor_offset(&format!("section-{sections}"))
            .is_some());
    }
}
