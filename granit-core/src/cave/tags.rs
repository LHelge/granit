use super::helpers::note_meta_with_frontmatter;
use super::{Cave, CaveError};
use granit_types::TagMap;
use std::collections::BTreeMap;

impl Cave {
    /// Collect all unique tags across every note in the cave, mapped to the
    /// notes that carry each tag.
    ///
    /// Each note's frontmatter is read to extract its `tags` list. The result
    /// is a `BTreeMap` keyed by tag (alphabetically sorted), where each value
    /// is a `Vec<DocumentMeta>` sorted by slug.
    pub fn list_tags(&self) -> Result<TagMap, CaveError> {
        let mut tags: BTreeMap<String, Vec<granit_types::DocumentMeta>> = BTreeMap::new();

        for abs_path in self.notes.values() {
            let rel = self.relative_path(abs_path);
            let meta = note_meta_with_frontmatter(&rel, abs_path);

            if let Ok(raw) = std::fs::read_to_string(abs_path) {
                let md = crate::markdown::Markdown::new(&raw);
                for tag in md.tags() {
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

    /// Every tag used in the cave, normalized ([`super::normalize_tag`]:
    /// trimmed and lowercase), with the number of notes carrying it, sorted
    /// by tag. Spellings that differ only in case are one tag, as they are
    /// for [`Cave::find_notes`], so a tag's count is the number of notes
    /// `find_notes` finds for it; a note listing a tag twice (in any
    /// spelling) counts once.
    pub fn tag_counts(&self) -> Result<BTreeMap<String, usize>, CaveError> {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for abs_path in self.notes.values() {
            if let Ok(raw) = std::fs::read_to_string(abs_path) {
                let mut tags: Vec<String> = crate::markdown::Markdown::new(&raw)
                    .tags()
                    .iter()
                    .filter_map(|tag| super::normalize_tag(tag))
                    .collect();
                tags.sort();
                tags.dedup();
                for tag in tags {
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
}
