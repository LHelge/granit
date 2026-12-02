//! Splitting a note body into passages, the pieces the semantic index embeds
//! one vector each.
//!
//! The split follows the body's structure: a body that fits in
//! [`PASSAGE_WORDS`] is one passage; a longer one is cut along its headings
//! first (a section that fits, subsections included, is one passage, and
//! sibling sections are never packed together), then the text of a section
//! that does not fit along its blocks (paragraphs, lists, tables, code
//! blocks; neighbouring ones packed while they fit). A code block is never cut unless
//! it alone is too long; a block that is too long is cut on line boundaries,
//! and a single line that is too long on word boundaries. Headings and blocks
//! come from the same pulldown-cmark pass as [`Markdown::headings`], so a `#`
//! line in a code block is no heading.

use std::ops::Range;

use pulldown_cmark::{Event, Parser, Tag};

use super::links::link_options;
use super::Markdown;

/// The most words a passage holds. The default embedding model
/// (all-MiniLM-L6-v2) reads at most 512 tokens and was trained on far
/// shorter texts; 200 words of prose are about 260 of its tokens, which
/// leaves room for the title and heading prefix the index adds.
pub const PASSAGE_WORDS: usize = 200;

/// One passage of a body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passage {
    /// The headings the passage lies under, outermost first; empty for text
    /// before the first heading (and for a body whose passage spans several
    /// top-level sections).
    pub heading_path: Vec<String>,
    /// The body lines it covers: 0-based, split on `\n`, end exclusive.
    pub lines: Range<usize>,
    /// Its text: its slice of the body, trimmed, CRLF as LF.
    pub text: String,
}

/// The smallest piece the splitter packs: a block, or a part of one that was
/// too long.
#[derive(Clone, Debug)]
struct Unit {
    bytes: Range<usize>,
    words: usize,
    /// The headings it lies under; a heading's own unit includes itself.
    path: Vec<String>,
    heading: bool,
}

/// A heading's section: its heading and the blocks up to its first
/// subheading (`units`), then its subsections.
#[derive(Debug, Default)]
struct Section {
    level: u8,
    path: Vec<String>,
    units: Vec<Unit>,
    children: Vec<Section>,
}

impl Section {
    fn words(&self) -> usize {
        self.units.iter().map(|unit| unit.words).sum::<usize>()
            + self.children.iter().map(Section::words).sum::<usize>()
    }

    fn all_units(&self, out: &mut Vec<Unit>) {
        out.extend(self.units.iter().cloned());
        for child in &self.children {
            child.all_units(out);
        }
    }
}

impl Markdown<'_> {
    /// Split the body into passages of at most [`PASSAGE_WORDS`] words, in
    /// document order (see the module docs); their lines count in the body.
    /// A body without text has none.
    pub fn passages(&self) -> Vec<Passage> {
        Splitter::new(self.body()).run()
    }
}

struct Splitter<'a> {
    body: &'a str,
    /// Byte offsets where the lines start.
    starts: Vec<usize>,
}

impl<'a> Splitter<'a> {
    fn new(body: &'a str) -> Self {
        let starts = std::iter::once(0)
            .chain(body.match_indices('\n').map(|(at, _)| at + 1))
            .collect();
        Self { body, starts }
    }

    /// The 0-based line holding byte `offset`.
    fn line_of(&self, offset: usize) -> usize {
        self.starts.partition_point(|start| *start <= offset) - 1
    }

    fn run(&self) -> Vec<Passage> {
        let root = self.sections();
        let mut groups = Vec::new();
        if root.words() <= PASSAGE_WORDS {
            let mut units = Vec::new();
            root.all_units(&mut units);
            if !units.is_empty() {
                groups.push(units);
            }
        } else {
            pack(&root, &mut groups);
        }
        groups
            .into_iter()
            .map(|units| self.passage(&units))
            .filter(|passage| !passage.text.is_empty())
            .collect()
    }

    /// The section tree of the body's top-level blocks.
    fn sections(&self) -> Section {
        let headings = Markdown::body_only(self.body).headings();
        // The sections under headings still open, innermost last; text
        // before the first heading belongs to `root`.
        let mut root = Section::default();
        let mut open: Vec<Section> = Vec::new();
        let mut covered_until = 0;
        for (event, range) in Parser::new_ext(self.body, link_options()).into_offset_iter() {
            // A top-level block's start event spans the whole block, so the
            // events inside it are skipped.
            if range.start < covered_until || range.is_empty() {
                continue;
            }
            covered_until = range.end;
            let heading = match event {
                Event::Start(Tag::Heading { .. }) => headings
                    .iter()
                    .find(|heading| heading.range.start == range.start),
                _ => None,
            };
            // Every other block, a code block included, is whole while it
            // fits (`block_units`).
            if let Some(heading) = heading {
                while let Some(done) = open.pop_if(|s| s.level >= heading.level) {
                    open.last_mut().unwrap_or(&mut root).children.push(done);
                }
                let mut path = open.last().unwrap_or(&root).path.clone();
                path.push(heading.text.clone());
                let mut units = Vec::new();
                self.block_units(range, &path, true, &mut units);
                open.push(Section {
                    level: heading.level,
                    path,
                    units,
                    children: Vec::new(),
                });
            } else {
                let current = open.last_mut().unwrap_or(&mut root);
                let path = current.path.clone();
                self.block_units(range, &path, false, &mut current.units);
            }
        }
        while let Some(done) = open.pop() {
            open.last_mut().unwrap_or(&mut root).children.push(done);
        }
        root
    }

    /// One block as units: whole when it fits, else cut on line boundaries
    /// (and a line that alone is too long on word boundaries).
    fn block_units(
        &self,
        range: Range<usize>,
        path: &[String],
        heading: bool,
        out: &mut Vec<Unit>,
    ) {
        let unit = |bytes: Range<usize>, words: usize| Unit {
            bytes,
            words,
            path: path.to_vec(),
            heading,
        };
        let words = count_words(&self.body[range.clone()]);
        if words == 0 {
            return;
        }
        if words <= PASSAGE_WORDS {
            out.push(unit(range, words));
            return;
        }
        let mut piece: Option<(Range<usize>, usize)> = None;
        let first = self.line_of(range.start);
        let last = self.line_of(range.end.saturating_sub(1).max(range.start));
        for line in first..=last {
            let start = self.starts[line].max(range.start);
            let end = self
                .starts
                .get(line + 1)
                .copied()
                .unwrap_or(self.body.len())
                .min(range.end);
            let line_words = count_words(&self.body[start..end]);
            if line_words == 0 {
                continue;
            }
            if let Some((bytes, words)) = piece.as_mut() {
                if *words + line_words <= PASSAGE_WORDS {
                    bytes.end = end;
                    *words += line_words;
                    continue;
                }
            }
            // The open piece, if any, is full: close it.
            if let Some((bytes, words)) = piece.take() {
                out.push(unit(bytes, words));
            }
            if line_words <= PASSAGE_WORDS {
                piece = Some((start..end, line_words));
            } else {
                for chunk in word_ranges(&self.body[start..end]).chunks(PASSAGE_WORDS) {
                    let bytes = start + chunk[0].start..start + chunk[chunk.len() - 1].end;
                    out.push(unit(bytes, chunk.len()));
                }
            }
        }
        if let Some((bytes, words)) = piece {
            out.push(unit(bytes, words));
        }
    }

    fn passage(&self, units: &[Unit]) -> Passage {
        let start = units[0].bytes.start;
        let end = units[units.len() - 1].bytes.end;
        let mut heading_path = units[0].path.clone();
        for unit in &units[1..] {
            let common = heading_path
                .iter()
                .zip(&unit.path)
                .take_while(|(a, b)| a == b)
                .count();
            heading_path.truncate(common);
        }
        Passage {
            heading_path,
            lines: self.line_of(start)..self.line_of(end.saturating_sub(1).max(start)) + 1,
            text: self.body[start..end].trim().replace("\r\n", "\n"),
        }
    }
}

/// Split a section that does not fit: its own blocks are packed greedily
/// into passages, then each subsection that fits is one passage and one that
/// does not is split the same way. Sibling sections are never packed
/// together, so a short section keeps a passage (and a topic) of its own. A
/// passage of nothing but headings is dropped: the headings are in the
/// prefix of the passages below them.
fn pack(section: &Section, groups: &mut Vec<Vec<Unit>>) {
    let mut packer = Packer::default();
    for unit in &section.units {
        packer.add(vec![unit.clone()], groups);
    }
    packer.flush(groups);
    for child in &section.children {
        if child.words() <= PASSAGE_WORDS {
            let mut units = Vec::new();
            child.all_units(&mut units);
            packer.add(units, groups);
            packer.flush(groups);
        } else {
            pack(child, groups);
        }
    }
}

/// The passage being packed.
#[derive(Default)]
struct Packer {
    open: Vec<Unit>,
    words: usize,
}

impl Packer {
    /// Add `chunk` (units that stay together), starting a new passage first
    /// when it does not fit in the open one.
    fn add(&mut self, chunk: Vec<Unit>, groups: &mut Vec<Vec<Unit>>) {
        let words: usize = chunk.iter().map(|unit| unit.words).sum();
        if !self.open.is_empty() && self.words + words > PASSAGE_WORDS {
            self.flush(groups);
        }
        self.words += words;
        self.open.extend(chunk);
    }

    fn flush(&mut self, groups: &mut Vec<Vec<Unit>>) {
        let open = std::mem::take(&mut self.open);
        self.words = 0;
        if open.iter().any(|unit| !unit.heading) {
            groups.push(open);
        }
    }
}

fn count_words(text: &str) -> usize {
    text.split_whitespace().count()
}

/// The byte ranges of the whitespace-separated words of `text`.
fn word_ranges(text: &str) -> Vec<Range<usize>> {
    let mut words = Vec::new();
    let mut start = None;
    for (at, c) in text.char_indices() {
        match (c.is_whitespace(), start) {
            (true, Some(from)) => {
                words.push(from..at);
                start = None;
            }
            (false, None) => start = Some(at),
            _ => {}
        }
    }
    if let Some(from) = start {
        words.push(from..text.len());
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passages_of(body: &str) -> Vec<Passage> {
        Markdown::body_only(body).passages()
    }

    fn words(n: usize, word: &str) -> String {
        vec![word; n].join(" ")
    }

    fn paths(passages: &[Passage]) -> Vec<String> {
        passages
            .iter()
            .map(|passage| passage.heading_path.join(" > "))
            .collect()
    }

    #[test]
    fn a_short_note_is_one_passage() {
        let body = "# Volvo\n\nIntro.\n\n## Service\n\nOil every year.\n";
        let passages = passages_of(body);
        assert_eq!(passages.len(), 1);
        assert_eq!(passages[0].heading_path, vec!["Volvo".to_string()]);
        assert_eq!(passages[0].lines, 0..7);
        assert_eq!(passages[0].text, body.trim());
    }

    #[test]
    fn an_empty_note_has_no_passages() {
        assert!(passages_of("").is_empty());
        assert!(passages_of("\n\n   \n").is_empty());
    }

    #[test]
    fn a_long_note_splits_along_headings_with_their_paths() {
        let body = format!(
            "# Volvo\n\n{}\n\n## Service\n\n{}\n\n### Brakes\n\n{}\n\n## Tyres\n\n{}\n",
            words(50, "intro"),
            words(120, "service"),
            words(150, "brakes"),
            words(30, "tyres"),
        );
        let passages = passages_of(&body);
        assert_eq!(
            paths(&passages),
            vec![
                "Volvo",
                "Volvo > Service",
                "Volvo > Service > Brakes",
                "Volvo > Tyres"
            ]
        );
        assert!(passages[0].text.starts_with("# Volvo"));
        assert!(passages[1].text.starts_with("## Service"));
        assert!(passages[2].text.starts_with("### Brakes"));
        // Lines are 0-based body lines: "### Brakes" is line 8.
        assert_eq!(passages[2].lines, 8..11);
        assert_eq!(body.lines().nth(8), Some("### Brakes"));
    }

    #[test]
    fn sections_of_a_long_note_are_passages_of_their_own() {
        let body = format!(
            "# Car\n\n## A\n\n{}\n\n## B\n\n{}\n\n## C\n\n{}\n\n## Empty\n",
            words(120, "a"),
            words(10, "b"),
            words(120, "c"),
        );
        let passages = passages_of(&body);
        // The lone "# Car" and "## Empty" headings make no passage.
        assert_eq!(paths(&passages), vec!["Car > A", "Car > B", "Car > C"]);
        assert!(passages[1].text.starts_with("## B"));
        assert!(!passages[1].text.contains("## C"));
    }

    #[test]
    fn a_long_section_splits_on_paragraphs() {
        let body = format!(
            "{}\n\n{}\n\n{}\n",
            words(120, "one"),
            words(120, "two"),
            words(50, "three"),
        );
        let passages = passages_of(&body);
        assert_eq!(passages.len(), 2);
        assert_eq!(passages[0].lines, 0..1);
        assert_eq!(passages[1].lines, 2..5);
        assert!(passages[1].text.starts_with("two") && passages[1].text.ends_with("three"));
        assert!(passages
            .iter()
            .all(|p| count_words(&p.text) <= PASSAGE_WORDS));
    }

    #[test]
    fn a_huge_paragraph_is_cut_on_lines_and_a_huge_line_on_words() {
        let lines: Vec<String> = (0..10).map(|_| words(50, "line")).collect();
        let body = lines.join("\n");
        let passages = passages_of(&body);
        assert_eq!(passages.len(), 3);
        assert_eq!(passages[0].lines, 0..4);
        assert_eq!(passages[1].lines, 4..8);
        assert_eq!(passages[2].lines, 8..10);

        let body = format!("before\n\n{}\n", words(450, "word"));
        let passages = passages_of(&body);
        assert_eq!(passages.len(), 4, "before, then 200 + 200 + 50 words");
        assert_eq!(passages[0].text, "before");
        assert!(passages[1..].iter().all(|p| p.lines == (2..3)));
        assert_eq!(count_words(&passages[3].text), 50);
    }

    #[test]
    fn a_code_block_is_not_cut_unless_it_alone_is_too_long() {
        let code: Vec<String> = (0..12)
            .map(|i| format!("let x{i} = 1; // a b c d e"))
            .collect();
        let body = format!(
            "{}\n\n```rust\n{}\n```\n\nAfter.\n",
            words(150, "prose"),
            code.join("\n")
        );
        let passages = passages_of(&body);
        assert_eq!(passages.len(), 2);
        assert!(passages[1].text.starts_with("```rust") && passages[1].text.ends_with("After."));

        let big: Vec<String> = (0..60)
            .map(|i| format!("let x{i} = 1; // a b c d e"))
            .collect();
        let body = format!("```rust\n{}\n```\n", big.join("\n"));
        let passages = passages_of(&body);
        assert!(passages.len() > 1);
        assert!(passages
            .iter()
            .all(|p| count_words(&p.text) <= PASSAGE_WORDS));
        // A `#` line in a code block is no heading.
        let body = format!("```\n# not a heading\n{}\n```\n", words(250, "x"));
        assert!(passages_of(&body).iter().all(|p| p.heading_path.is_empty()));
    }

    #[test]
    fn setext_headings_and_crlf() {
        let body = format!(
            "Volvo\r\n=====\r\n\r\n{}\r\n\r\nService\r\n-------\r\n\r\n{}\r\n",
            words(150, "intro"),
            words(150, "service"),
        );
        let passages = passages_of(&body);
        assert_eq!(paths(&passages), vec!["Volvo", "Volvo > Service"]);
        assert_eq!(passages[1].lines, 5..9);
        assert!(passages[1].text.starts_with("Service\n-------\n"));
        assert!(!passages.iter().any(|p| p.text.contains('\r')));
    }
}
