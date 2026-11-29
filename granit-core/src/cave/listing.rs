//! The filtered, sorted and bounded note listing of [`Cave::find_notes`],
//! which the agent's `list_notes` tool shows.

use super::header::normalize_tag;
use super::helpers::validate_folder_path;
use super::{path_in_folder, Cave, CaveError};
use chrono::{DateTime, Utc};
use std::path::Path;

/// How [`Cave::find_notes`] orders the notes it finds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoteSort {
    /// By slug, case-insensitive.
    #[default]
    Name,
    /// Newest first by [`NoteListEntry::modified`]; notes without a date
    /// last, then by slug.
    Modified,
}

/// Which notes [`Cave::find_notes`] finds. Every field that is set (and not
/// blank) narrows the result; the default finds every note.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoteFilter<'a> {
    /// A case-insensitive substring of the slug.
    pub query: Option<&'a str>,
    /// Only notes in this folder (a relative path from the cave root) or
    /// any folder below it, by whole path components, ignoring case
    /// ([`path_in_folder`]). Leading and trailing `/` are ignored; an empty
    /// folder is the whole cave.
    pub folder: Option<&'a str>,
    /// Only notes carrying this tag, in frontmatter or as an inline `#tag`
    /// (case-insensitive, a leading `#` ignored).
    pub tag: Option<&'a str>,
    /// Only notes whose [`NoteListEntry::modified`] is at or after this
    /// instant; a note with no known time is left out.
    pub modified_since: Option<DateTime<Utc>>,
    /// Leave out the notes `folder` with the same value would keep: the
    /// ones in this folder or any folder below it, matched the same way
    /// ([`path_in_folder`]). A folder that does not exist leaves out
    /// nothing; an invalid one (`..`, hidden) is
    /// [`CaveError::InvalidName`], as for `folder`. Blank excludes nothing.
    pub exclude_folder: Option<&'a str>,
}

/// One note of a [`NoteListing`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteListEntry {
    pub slug: String,
    /// The path from the cave root, with `/` separators.
    pub relative_path: String,
    /// The frontmatter's `modified_at`, else the file's modification time.
    pub modified: Option<DateTime<Utc>>,
    /// Every tag of the note, frontmatter then inline
    /// ([`crate::markdown::Markdown::all_tags`]: normalized, no duplicates).
    pub tags: Vec<String>,
}

/// The result of [`Cave::find_notes`]: at most `limit` notes, and how many
/// matched in all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteListing {
    pub notes: Vec<NoteListEntry>,
    pub total: usize,
}

impl NoteListing {
    /// Whether more notes matched than were returned.
    pub fn truncated(&self) -> bool {
        self.total > self.notes.len()
    }
}

/// `text` trimmed, `None` when blank.
fn set(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|t| !t.is_empty())
}

/// A folder argument without surrounding blanks and `/`, `None` when that
/// leaves nothing (the whole cave).
fn folder_arg(folder: Option<&str>) -> Option<&str> {
    set(folder)
        .map(|folder| folder.trim_matches('/'))
        .filter(|folder| !folder.is_empty())
}

impl Cave {
    /// The notes `filter` finds, ordered by `sort`, the first `limit` of
    /// them. A `folder` that is not a folder of the cave is
    /// [`CaveError::FolderNotFound`]; an invalid one (`..`, hidden) is
    /// [`CaveError::InvalidName`].
    ///
    /// Only the notes the slug and folder filters keep are read from disk
    /// (for their tags and date).
    pub fn find_notes(
        &self,
        filter: NoteFilter<'_>,
        sort: NoteSort,
        limit: usize,
    ) -> Result<NoteListing, CaveError> {
        let query = set(filter.query).map(str::to_lowercase);
        let folder = folder_arg(filter.folder)
            .map(|folder| self.folder_prefix(folder))
            .transpose()?;
        let exclude = folder_arg(filter.exclude_folder)
            .map(|folder| validate_folder_path(Path::new(folder)).map(|()| folder))
            .transpose()?;
        let tag = set(filter.tag)
            .map(|tag| tag.trim_start_matches('#'))
            .and_then(normalize_tag);

        let mut notes: Vec<NoteListEntry> = Vec::new();
        for (slug, abs_path) in &self.notes {
            if let Some(query) = &query {
                if !slug.to_lowercase().contains(query) {
                    continue;
                }
            }
            let relative_path =
                super::helpers::note_meta_from_relative_path(&self.relative_path(abs_path))
                    .relative_path;
            if let Some(folder) = &folder {
                if !path_in_folder(&relative_path, folder) {
                    continue;
                }
            }
            if exclude.is_some_and(|folder| path_in_folder(&relative_path, folder)) {
                continue;
            }
            let raw = std::fs::read_to_string(abs_path).unwrap_or_default();
            let md = crate::markdown::Markdown::new(&raw);
            let tags = md.all_tags();
            if let Some(tag) = &tag {
                if !tags.contains(tag) {
                    continue;
                }
            }
            let modified = md.frontmatter().and_then(|f| f.modified_at).or_else(|| {
                std::fs::metadata(abs_path)
                    .and_then(|m| m.modified())
                    .ok()
                    .map(DateTime::<Utc>::from)
            });
            if let Some(since) = filter.modified_since {
                if modified.is_none_or(|at| at < since) {
                    continue;
                }
            }
            notes.push(NoteListEntry {
                slug: slug.clone(),
                relative_path,
                modified,
                tags,
            });
        }

        let by_name = |a: &NoteListEntry, b: &NoteListEntry| {
            a.slug
                .to_lowercase()
                .cmp(&b.slug.to_lowercase())
                .then_with(|| a.slug.cmp(&b.slug))
        };
        match sort {
            NoteSort::Name => notes.sort_by(by_name),
            // `Some` sorts after `None`, so the reverse puts dated notes
            // first, newest first.
            NoteSort::Modified => {
                notes.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| by_name(a, b)))
            }
        }

        let total = notes.len();
        notes.truncate(limit);
        Ok(NoteListing { notes, total })
    }

    /// `folder` (without surrounding `/`) as the `/`-separated prefix of
    /// the relative paths of the notes in it, once it is known to be a
    /// folder of the cave.
    fn folder_prefix(&self, folder: &str) -> Result<String, CaveError> {
        let path = Path::new(folder);
        validate_folder_path(path)?;
        let abs = self.path.join(path);
        if !abs.is_dir() {
            return Err(CaveError::FolderNotFound(folder.to_string()));
        }
        self.check_containment(&abs)?;
        Ok(self.relative_dir(&abs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cave_with(files: &[(&str, &str)]) -> (tempfile::TempDir, Cave) {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        (dir, cave)
    }

    fn slugs(listing: &NoteListing) -> Vec<&str> {
        listing.notes.iter().map(|n| n.slug.as_str()).collect()
    }

    fn find(cave: &Cave, filter: NoteFilter<'_>) -> NoteListing {
        cave.find_notes(filter, NoteSort::Name, 200).unwrap()
    }

    #[test]
    fn finds_every_note_by_name_without_a_filter() {
        let (_dir, cave) = cave_with(&[("b.md", ""), ("A.md", ""), ("sub/c.md", "")]);
        let listing = find(&cave, NoteFilter::default());
        assert_eq!(slugs(&listing), ["A", "b", "c"]);
        assert_eq!(listing.total, 3);
        assert!(!listing.truncated());
        assert_eq!(listing.notes[2].relative_path, "sub/c.md");
    }

    #[test]
    fn the_query_matches_part_of_the_slug_in_any_case() {
        let (_dir, cave) = cave_with(&[("Volvo-V70.md", ""), ("saab.md", ""), ("volvo.md", "")]);
        let filter = NoteFilter {
            query: Some("VOLVO"),
            ..Default::default()
        };
        assert_eq!(slugs(&find(&cave, filter)), ["volvo", "Volvo-V70"]);
        let blank = NoteFilter {
            query: Some("  "),
            ..Default::default()
        };
        assert_eq!(find(&cave, blank).total, 3);
    }

    #[test]
    fn the_folder_keeps_the_notes_in_it_and_below_it() {
        let (_dir, cave) = cave_with(&[
            ("root.md", ""),
            ("work/a.md", ""),
            ("work/deep/b.md", ""),
            ("workshop/c.md", ""),
        ]);
        let filter = |folder| NoteFilter {
            folder: Some(folder),
            ..Default::default()
        };
        assert_eq!(slugs(&find(&cave, filter("work"))), ["a", "b"]);
        assert_eq!(slugs(&find(&cave, filter("/work/"))), ["a", "b"]);
        assert_eq!(slugs(&find(&cave, filter("work/deep"))), ["b"]);
        assert_eq!(find(&cave, filter("")).total, 4);
        assert!(matches!(
            cave.find_notes(filter("nope"), NoteSort::Name, 10),
            Err(CaveError::FolderNotFound(f)) if f == "nope"
        ));
        assert!(matches!(
            cave.find_notes(filter("../x"), NoteSort::Name, 10),
            Err(CaveError::InvalidName(_))
        ));
    }

    #[test]
    fn the_tag_keeps_the_notes_carrying_it() {
        let (_dir, cave) = cave_with(&[
            ("a.md", "---\ntags: [Work, home]\n---\nA"),
            ("b.md", "---\ntags: [work]\n---\nB"),
            ("c.md", "---\ntags: [home]\n---\nC"),
            ("d.md", "D"),
        ]);
        let filter = |tag| NoteFilter {
            tag: Some(tag),
            ..Default::default()
        };
        let listing = find(&cave, filter("#work"));
        assert_eq!(slugs(&listing), ["a", "b"]);
        assert_eq!(listing.notes[0].tags, ["work", "home"]);
        assert_eq!(slugs(&find(&cave, filter("HOME"))), ["a", "c"]);
        assert!(find(&cave, filter("none")).notes.is_empty());
    }

    #[test]
    fn filters_combine() {
        let (_dir, cave) = cave_with(&[
            ("work/plan-a.md", "---\ntags: [x]\n---\n"),
            ("work/plan-b.md", "---\ntags: [y]\n---\n"),
            ("plan-c.md", "---\ntags: [x]\n---\n"),
        ]);
        let filter = NoteFilter {
            query: Some("plan"),
            folder: Some("work"),
            tag: Some("x"),
            ..Default::default()
        };
        assert_eq!(slugs(&find(&cave, filter)), ["plan-a"]);
    }

    #[test]
    fn modified_since_keeps_the_notes_changed_at_or_after_it() {
        let (_dir, cave) = cave_with(&[
            ("before.md", "---\nmodified_at: 2026-11-19T23:59:59Z\n---\n"),
            ("at.md", "---\nmodified_at: 2026-11-20T00:00:00Z\n---\n"),
            ("after.md", "---\nmodified_at: 2026-11-28T10:00:00Z\n---\n"),
        ]);
        let since = |at: &str| NoteFilter {
            modified_since: Some(at.parse().unwrap()),
            ..Default::default()
        };
        let listing = find(&cave, since("2026-11-20T00:00:00Z"));
        assert_eq!(slugs(&listing), ["after", "at"]);
        assert_eq!(listing.total, 2);
        assert_eq!(
            slugs(&find(&cave, since("2026-11-20T00:00:01Z"))),
            ["after"]
        );
        // A future date lists nothing, and is no error.
        assert_eq!(find(&cave, since("2999-01-01T00:00:00Z")).total, 0);
    }

    #[test]
    fn modified_since_falls_back_to_the_file_time_and_needs_a_time() {
        let (dir, cave) = cave_with(&[("plain.md", "No frontmatter.")]);
        let filter = |at: DateTime<Utc>| NoteFilter {
            modified_since: Some(at),
            ..Default::default()
        };
        let an_hour = chrono::Duration::hours(1);
        assert_eq!(slugs(&find(&cave, filter(Utc::now() - an_hour))), ["plain"]);
        assert!(find(&cave, filter(Utc::now() + an_hour)).notes.is_empty());

        // A note that cannot be read has no known time and is left out.
        std::fs::remove_file(dir.path().join("plain.md")).unwrap();
        assert!(find(&cave, filter(DateTime::<Utc>::MIN_UTC))
            .notes
            .is_empty());
        assert_eq!(find(&cave, NoteFilter::default()).total, 1);
    }

    #[test]
    fn exclude_folder_leaves_out_what_folder_would_keep() {
        let (_dir, cave) = cave_with(&[
            ("root.md", ""),
            ("brain/a.md", ""),
            ("brain/deep/b.md", ""),
            ("brainstorm/c.md", ""),
            ("work/brain/d.md", ""),
        ]);
        let exclude = |folder| NoteFilter {
            exclude_folder: Some(folder),
            ..Default::default()
        };
        assert_eq!(
            slugs(&find(&cave, exclude("brain"))),
            ["c", "d", "root"],
            "the nested folder goes, brainstorm and work/brain stay"
        );
        assert_eq!(slugs(&find(&cave, exclude("/Brain/"))), ["c", "d", "root"]);
        assert_eq!(
            slugs(&find(&cave, exclude("brain/deep"))),
            ["a", "c", "d", "root"]
        );
        assert_eq!(find(&cave, exclude("  ")).total, 5);
        assert_eq!(find(&cave, exclude("/")).total, 5);
        assert_eq!(find(&cave, exclude("missing")).total, 5);
        assert!(matches!(
            cave.find_notes(exclude("../x"), NoteSort::Name, 10),
            Err(CaveError::InvalidName(_))
        ));

        // The exact inverse of folder with the same value.
        for value in ["brain", "brain/deep", "brainstorm", "work"] {
            let kept = find(
                &cave,
                NoteFilter {
                    folder: Some(value),
                    ..Default::default()
                },
            );
            let left = find(&cave, exclude(value));
            assert_eq!(kept.total + left.total, 5, "{value}");
            assert!(
                kept.notes.iter().all(|n| !left.notes.contains(n)),
                "{value}"
            );
        }

        let both = NoteFilter {
            folder: Some("brain"),
            exclude_folder: Some("brain/deep"),
            ..Default::default()
        };
        assert_eq!(slugs(&find(&cave, both)), ["a"]);
    }

    #[test]
    fn the_new_filters_combine_with_the_others_and_count_after_filtering() {
        let (_dir, cave) = cave_with(&[
            (
                "brain/plan-a.md",
                "---\ntags: [x]\nmodified_at: 2026-11-25T10:00:00Z\n---\n",
            ),
            (
                "plan-b.md",
                "---\ntags: [x]\nmodified_at: 2026-11-25T10:00:00Z\n---\n",
            ),
            (
                "plan-c.md",
                "---\ntags: [x]\nmodified_at: 2026-11-26T10:00:00Z\n---\n",
            ),
            (
                "plan-d.md",
                "---\ntags: [x]\nmodified_at: 2026-01-01T10:00:00Z\n---\n",
            ),
            (
                "other.md",
                "---\ntags: [x]\nmodified_at: 2026-11-27T10:00:00Z\n---\n",
            ),
        ]);
        let filter = NoteFilter {
            query: Some("plan"),
            tag: Some("x"),
            modified_since: Some("2026-11-20T00:00:00Z".parse().unwrap()),
            exclude_folder: Some("brain"),
            ..Default::default()
        };
        let listing = cave.find_notes(filter, NoteSort::Modified, 1).unwrap();
        assert_eq!(slugs(&listing), ["plan-c"]);
        assert_eq!(listing.total, 2);
        assert!(listing.truncated());
    }

    #[test]
    fn sorting_by_modified_puts_the_newest_first() {
        let (_dir, cave) = cave_with(&[
            ("old.md", "---\nmodified_at: 2026-01-01T10:00:00Z\n---\n"),
            ("new.md", "---\nmodified_at: 2026-11-28T10:00:00Z\n---\n"),
            ("mid.md", "---\nmodified_at: 2026-06-01T10:00:00Z\n---\n"),
        ]);
        let listing = cave
            .find_notes(NoteFilter::default(), NoteSort::Modified, 10)
            .unwrap();
        assert_eq!(slugs(&listing), ["new", "mid", "old"]);
        assert_eq!(
            listing.notes[0].modified,
            Some("2026-11-28T10:00:00Z".parse().unwrap())
        );
    }

    #[test]
    fn a_note_without_a_date_in_its_frontmatter_has_its_file_time() {
        let (_dir, cave) = cave_with(&[("plain.md", "No frontmatter.")]);
        let listing = find(&cave, NoteFilter::default());
        let modified = listing.notes[0].modified.expect("the file's time");
        assert!((Utc::now() - modified).num_minutes().abs() < 5);
    }

    #[test]
    fn the_limit_bounds_the_notes_and_keeps_the_total() {
        let files: Vec<(String, &str)> = (0..30).map(|i| (format!("n{i:02}.md"), "")).collect();
        let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (n.as_str(), *t)).collect();
        let (_dir, cave) = cave_with(&files);
        let listing = cave
            .find_notes(NoteFilter::default(), NoteSort::Name, 10)
            .unwrap();
        assert_eq!(listing.notes.len(), 10);
        assert_eq!(listing.total, 30);
        assert!(listing.truncated());
        assert_eq!(listing.notes[0].slug, "n00");
        assert_eq!(listing.notes[9].slug, "n09");
    }
}
