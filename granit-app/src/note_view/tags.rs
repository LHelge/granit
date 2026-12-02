//! Inline `#tag` completion: typing `#` and the start of a name offers the
//! cave's tags (`Cave::tag_counts`, frontmatter and inline alike) in the
//! `[[` popup of [`super::links`]. Where a tag is being typed is the core's
//! [`LinkSpans::tag_query`](granit_core::markdown::LinkSpans::tag_query), so
//! the popup opens only where the core would see a tag. Kept free of GPUI.

use std::ops::Range;

use granit_core::markdown::{Markdown, TagQuery};

use super::wiki_links::{Candidate, CandidateKind};

/// The cave's tags with the number of notes carrying each, most used
/// first. Built on the background executor when a `#` popup needs it
/// after a cave change; the last one serves until a fresh one arrives.
#[derive(Debug, Default)]
pub struct TagIndex {
    /// Normalized tag names and their note counts, by count, then name.
    tags: Vec<(String, usize)>,
}

impl TagIndex {
    /// The index of `counts`, leaving out the tags that cannot be written
    /// as an inline `#tag` whole ([`Markdown::is_tag_name`]): a frontmatter
    /// `möte` or `work log` would be inserted as a different tag.
    pub fn new(counts: impl IntoIterator<Item = (String, usize)>) -> Self {
        let mut tags: Vec<(String, usize)> = counts
            .into_iter()
            .filter(|(name, _)| Markdown::is_tag_name(name))
            .collect();
        tags.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Self { tags }
    }

    /// The tags `typed` is a prefix of (ignoring case), at most `limit`:
    /// the tag typed in full first, then those it starts, then those with a
    /// part it starts (after a `/`, `-` or `_`: `x` finds `project/x`),
    /// each by count, then name. Nothing typed lists the most used. A list
    /// holding only what is already typed is empty, so typing a whole tag
    /// does not keep a popup open that Enter would only confirm.
    pub fn complete(&self, typed: &str, limit: usize) -> Vec<Candidate> {
        let typed = typed.to_lowercase();
        let mut found: Vec<(u8, &String, usize)> = self
            .tags
            .iter()
            .filter_map(|(name, count)| {
                let rank = if *name == typed {
                    0
                } else if name.starts_with(&typed) {
                    1
                } else if name
                    .match_indices(['/', '-', '_'])
                    .any(|(at, _)| name[at + 1..].starts_with(&typed))
                {
                    2
                } else {
                    return None;
                };
                Some((rank, name, *count))
            })
            .collect();
        if found.len() == 1 && found[0].0 == 0 {
            return Vec::new();
        }
        // Stable: within a rank the index's order, by count, then name.
        found.sort_by_key(|(rank, ..)| *rank);
        found
            .into_iter()
            .take(limit)
            .map(|(_, name, count)| Candidate {
                label: name.clone(),
                kind: CandidateKind::Tag { count },
            })
            .collect()
    }
}

/// The edit that accepts the tag `name` for `query`: its whole written
/// name (also the part after the caret) becomes `name`. The caret belongs
/// at the end of the replacement.
pub fn completion_edit(query: &TagQuery, name: &str) -> (Range<usize>, String) {
    (query.start + 1..query.name_end, name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> TagIndex {
        TagIndex::new([
            ("work".to_string(), 3),
            ("homework".to_string(), 5),
            ("workshop".to_string(), 1),
            ("home".to_string(), 2),
            ("plan".to_string(), 7),
            ("project/work-log".to_string(), 1),
        ])
    }

    fn labels(candidates: &[Candidate]) -> Vec<&str> {
        candidates.iter().map(|c| c.label.as_str()).collect()
    }

    #[test]
    fn prefix_matches_come_first_then_by_count() {
        let index = index();
        // A part of a tag counts; the middle of a word does not.
        assert_eq!(
            labels(&index.complete("wo", 10)),
            ["work", "workshop", "project/work-log"]
        );
        assert_eq!(labels(&index.complete("lo", 10)), ["project/work-log"]);
        assert_eq!(
            index.complete("wo", 10)[0].kind,
            CandidateKind::Tag { count: 3 }
        );
        assert!(index.complete("x", 10).is_empty());
        assert!(index.complete("ork", 10).is_empty());
    }

    #[test]
    fn the_tag_typed_in_full_comes_first() {
        assert_eq!(
            labels(&index().complete("WORK", 10)),
            ["work", "workshop", "project/work-log"]
        );
    }

    #[test]
    fn tags_that_cannot_be_written_inline_are_not_offered() {
        let index = TagIndex::new([
            ("möte".to_string(), 9),
            ("work log".to_string(), 8),
            ("work".to_string(), 1),
        ]);
        assert_eq!(labels(&index.complete("", 10)), ["work"]);
        assert!(index.complete("m", 10).is_empty());
        assert_eq!(labels(&index.complete("wo", 10)), ["work"]);
    }

    #[test]
    fn nothing_typed_lists_the_most_used() {
        assert_eq!(
            labels(&index().complete("", 3)),
            ["plan", "homework", "work"]
        );
        assert_eq!(index().complete("", 50).len(), 6);
    }

    #[test]
    fn a_whole_tag_alone_closes_the_list() {
        assert!(index().complete("plan", 10).is_empty());
        assert_eq!(labels(&index().complete("home", 10)), ["home", "homework"]);
    }

    #[test]
    fn accepting_replaces_the_whole_name() {
        let text = "x #wok y";
        let query = TagQuery {
            start: 2,
            name_end: 6,
            typed: "wo".into(),
        };
        let (range, insert) = completion_edit(&query, "work");
        let mut out = text.to_string();
        out.replace_range(range.clone(), &insert);
        assert_eq!(out, "x #work y");
        assert_eq!(range.start + insert.len(), 7);
    }
}
