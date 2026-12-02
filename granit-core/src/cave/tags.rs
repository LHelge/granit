//! The tags used across the cave, for the tags panel and the agent.
//!
//! A note's tags are its frontmatter `tags` together with the inline
//! `#tags` of its body, both found and normalized by the markdown parser
//! ([`Markdown::all_tags`](crate::markdown::Markdown::all_tags)), so the
//! panel, the agent's `list_tags` and its `list_notes` tag filter agree on
//! what a tag is. Like search, it reads the notes from disk on each call;
//! a note that cannot be read is left out.

use super::{Cave, CaveError};
use granit_types::TagMap;
use std::collections::BTreeMap;

impl Cave {
    /// Collect all unique tags across every note in the cave, mapped to the
    /// notes that carry each tag.
    ///
    /// A note's tags are its frontmatter `tags` and the inline `#tags` of
    /// its body ([`crate::markdown::Markdown::all_tags`]: normalized, so
    /// spellings that differ in case are one tag, and a note is listed once
    /// under a tag it carries in both places). The result is a `BTreeMap`
    /// keyed by tag (alphabetically sorted), where each value is a
    /// `Vec<DocumentMeta>` sorted by slug.
    pub fn list_tags(&self) -> Result<TagMap, CaveError> {
        let mut tags: BTreeMap<String, Vec<granit_types::DocumentMeta>> = BTreeMap::new();

        for abs_path in self.notes.values() {
            if let Ok(raw) = std::fs::read_to_string(abs_path) {
                let note_tags = crate::markdown::Markdown::new(&raw).all_tags();
                if note_tags.is_empty() {
                    continue;
                }
                let meta = self.note_meta_with_frontmatter(abs_path);
                for tag in note_tags {
                    tags.entry(tag).or_default().push(meta.clone());
                }
            }
        }

        // Sort notes within each tag by slug (case-insensitive)
        for notes in tags.values_mut() {
            notes.sort_by_key(|n| n.slug.to_lowercase());
        }

        Ok(TagMap { tags })
    }

    /// Every tag used in the cave, frontmatter and inline `#tags`
    /// ([`crate::markdown::Markdown::all_tags`]), normalized
    /// ([`super::normalize_tag`]: trimmed and lowercase), with the number of
    /// notes carrying it, sorted by tag. Spellings that differ only in case
    /// are one tag, as they are for [`Cave::find_notes`], so a tag's count
    /// is the number of notes `find_notes` finds for it; a note carrying a
    /// tag twice (in any spelling, in frontmatter or text) counts once.
    pub fn tag_counts(&self) -> Result<BTreeMap<String, usize>, CaveError> {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for abs_path in self.notes.values() {
            if let Ok(raw) = std::fs::read_to_string(abs_path) {
                for tag in crate::markdown::Markdown::new(&raw).all_tags() {
                    *counts.entry(tag).or_default() += 1;
                }
            }
        }
        Ok(counts)
    }
}

#[cfg(test)]
mod tests {
    use crate::cave::Cave;

    #[test]
    fn tag_counts_count_the_notes_of_each_tag() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("a.md"),
            "---\ntags: [projekt, viktigt, projekt]\n---\nA",
        )
        .unwrap();
        std::fs::write(dir.path().join("b.md"), "---\ntags: [projekt]\n---\nB").unwrap();
        std::fs::write(dir.path().join("c.md"), "C").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let counts = cave.tag_counts().unwrap();
        assert_eq!(
            counts.into_iter().collect::<Vec<_>>(),
            [("projekt".to_string(), 2), ("viktigt".to_string(), 1)]
        );
    }

    #[test]
    fn tag_counts_group_spellings_as_finding_notes_does() {
        use crate::cave::{NoteFilter, NoteSort};
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.md"), "---\ntags: [Work]\n---\nA").unwrap();
        std::fs::write(dir.path().join("b.md"), "---\ntags: [work]\n---\nB").unwrap();
        std::fs::write(dir.path().join("c.md"), "---\ntags: [WORK, work]\n---\nC").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let counts = cave.tag_counts().unwrap();
        assert_eq!(
            counts.into_iter().collect::<Vec<_>>(),
            [("work".to_string(), 3)]
        );
        let filter = NoteFilter {
            tag: Some("work"),
            ..Default::default()
        };
        let found = cave.find_notes(filter, NoteSort::Name, 10).unwrap();
        assert_eq!(found.total, 3);
    }

    #[test]
    fn inline_tags_count_beside_frontmatter_tags_once_per_note() {
        use crate::cave::{NoteFilter, NoteSort};
        let dir = tempfile::tempdir().unwrap();
        // Only in the text, in both places, and in code (no tag).
        std::fs::write(dir.path().join("a.md"), "Met about #Work today.\n").unwrap();
        std::fs::write(
            dir.path().join("b.md"),
            "---\ntags: [work]\n---\n#work and #work again, #home\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("c.md"), "`#work` and https://x.se/#work\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let counts = cave.tag_counts().unwrap();
        assert_eq!(
            counts.into_iter().collect::<Vec<_>>(),
            [("home".to_string(), 1), ("work".to_string(), 2)]
        );

        let listed = cave.list_tags().unwrap().tags;
        let slugs = |tag: &str| -> Vec<String> {
            listed[tag].iter().map(|meta| meta.slug.clone()).collect()
        };
        assert_eq!(listed.keys().collect::<Vec<_>>(), ["home", "work"]);
        assert_eq!(slugs("work"), ["a", "b"]);
        assert_eq!(slugs("home"), ["b"]);

        let filter = NoteFilter {
            tag: Some("work"),
            ..Default::default()
        };
        let found = cave.find_notes(filter, NoteSort::Name, 10).unwrap();
        let found_slugs: Vec<&str> = found.notes.iter().map(|n| n.slug.as_str()).collect();
        assert_eq!(found_slugs, ["a", "b"]);
        assert_eq!(found.notes[0].tags, ["work"]);
        assert_eq!(found.notes[1].tags, ["work", "home"]);

        // A frontmatter tag written with its `#` is the same tag.
        std::fs::write(dir.path().join("d.md"), "---\ntags: [\"#Work\"]\n---\nD\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        assert_eq!(cave.tag_counts().unwrap()["work"], 3);
        assert_eq!(
            cave.list_tags().unwrap().tags.keys().collect::<Vec<_>>(),
            ["home", "work"]
        );
        let filter = NoteFilter {
            tag: Some("work"),
            ..Default::default()
        };
        assert_eq!(
            cave.find_notes(filter, NoteSort::Name, 10).unwrap().total,
            3
        );

        // The header shows and edits only the frontmatter list.
        let mut cave = cave;
        cave.ensure_scanned().unwrap();
        assert!(cave.note_header("a").unwrap().tags.is_empty());
        assert_eq!(cave.note_header("b").unwrap().tags, ["work"]);
    }
}
