//! Full-text search of note bodies: a case-insensitive substring match,
//! line by line, over every note the index holds.
//!
//! There is no search index: each search reads the notes from disk, so it
//! always sees what is saved. Results are sorted by slug
//! (case-insensitive); [`Cave::search_content_bounded`] searches every note
//! before it cuts, so the notes it returns do not depend on the order of
//! the notes map. Frontmatter is not searched, and line numbers count body
//! lines, as the editor shows them.

use super::{Cave, CaveError};
use granit_types::ContentMatch;

/// The matching lines of one note, from [`Cave::search_lines`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteMatches {
    pub slug: String,
    pub lines: Vec<LineMatch>,
}

/// A body line that contains the query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineMatch {
    /// The 0-based line number in the note's body (the text the editor
    /// shows, without frontmatter).
    pub line: usize,
    /// The line's text.
    pub text: String,
}

/// The result of [`Cave::search_content_bounded`]: the first notes by slug
/// that match, and how many matched in all.
#[derive(Clone, Debug)]
pub struct ContentSearch {
    pub matches: Vec<ContentMatch>,
    pub total: usize,
}

impl ContentSearch {
    /// Whether more notes matched than were returned.
    pub fn truncated(&self) -> bool {
        self.total > self.matches.len()
    }
}

impl Cave {
    /// Search note bodies like [`Cave::search_content`], returning the
    /// first `limit` matching notes by slug (case-insensitive) and the
    /// number of notes that matched in all. Unlike `max_results` of
    /// `search_content`, which stops at the first notes found, every note
    /// is searched, so the notes returned do not depend on the index order.
    pub fn search_content_bounded(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<ContentSearch, CaveError> {
        let mut matches = self.search_content(query, None)?;
        let total = matches.len();
        matches.truncate(limit);
        Ok(ContentSearch { matches, total })
    }

    /// Search note bodies for a query string (case-insensitive substring match).
    ///
    /// Returns up to `max_results` matches, each with the note's slug and
    /// context snippets (all matching lines).
    pub fn search_content(
        &self,
        query: &str,
        max_results: Option<usize>,
    ) -> Result<Vec<ContentMatch>, CaveError> {
        Ok(self
            .search_lines(query, max_results)?
            .into_iter()
            .map(|note| ContentMatch {
                slug: note.slug,
                snippets: note.lines.into_iter().map(|line| line.text).collect(),
            })
            .collect())
    }

    /// Like [`Cave::search_content`], with the body line number of every
    /// match, so a match can be opened where it is. Sorted by slug
    /// (case-insensitive), lines in order.
    pub fn search_lines(
        &self,
        query: &str,
        max_results: Option<usize>,
    ) -> Result<Vec<NoteMatches>, CaveError> {
        let query_lower = query.to_lowercase();
        let mut results = Vec::new();

        for (slug, abs_path) in &self.notes {
            if let Some(limit) = max_results {
                if results.len() >= limit {
                    break;
                }
            }
            let raw = std::fs::read_to_string(abs_path)?;
            let body = crate::markdown::Markdown::new(&raw).body();
            let lines: Vec<LineMatch> = body
                .lines()
                .enumerate()
                .filter(|(_, line)| line.to_lowercase().contains(&query_lower))
                .map(|(line, text)| LineMatch {
                    line,
                    text: text.to_string(),
                })
                .collect();
            if !lines.is_empty() {
                results.push(NoteMatches {
                    slug: slug.clone(),
                    lines,
                });
            }
        }

        results.sort_by_key(|m| m.slug.to_lowercase());
        Ok(results)
    }
}

#[cfg(test)]
mod tests {
    use crate::cave::Cave;

    #[test]
    fn searching_finds_the_note_holding_the_text() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "Hello world\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let results = cave.search_content("world", None).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].slug, "note");
    }

    #[test]
    fn searching_ignores_case() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "Hello WORLD\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let results = cave.search_content("world", None).unwrap();
        assert_eq!(results.len(), 1);
    }

    #[test]
    fn searching_for_absent_text_finds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "Hello world\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let results = cave.search_content("zzzzz", None).unwrap();
        assert!(results.is_empty());
    }

    #[test]
    fn line_matches_count_body_lines_without_the_frontmatter() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("note.md"),
            "---\ntags: [x]\n---\n# Title\n\nsome Needle\nhay\nneedle again\n",
        )
        .unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let results = cave.search_lines("needle", None).unwrap();
        assert_eq!(results.len(), 1);
        let lines: Vec<(usize, &str)> = results[0]
            .lines
            .iter()
            .map(|m| (m.line, m.text.as_str()))
            .collect();
        assert_eq!(lines, [(2, "some Needle"), (4, "needle again")]);
    }

    #[test]
    fn searching_returns_at_most_max_results_notes() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..5 {
            std::fs::write(dir.path().join(format!("note-{i}.md")), "findme\n").unwrap();
        }
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let results = cave.search_content("findme", Some(3)).unwrap();
        assert_eq!(results.len(), 3);
    }

    #[test]
    fn a_bounded_search_returns_the_first_notes_by_slug_and_the_total() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..8 {
            std::fs::write(dir.path().join(format!("note-{i}.md")), "findme\n").unwrap();
        }
        std::fs::write(dir.path().join("other.md"), "nothing\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let search = cave.search_content_bounded("FINDME", 3).unwrap();
        let slugs: Vec<&str> = search.matches.iter().map(|m| m.slug.as_str()).collect();
        assert_eq!(slugs, ["note-0", "note-1", "note-2"]);
        assert_eq!(search.total, 8);
        assert!(search.truncated());

        let all = cave.search_content_bounded("findme", 50).unwrap();
        assert_eq!(all.matches.len(), 8);
        assert!(!all.truncated());
    }
}
