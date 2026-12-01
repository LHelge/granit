//! Image files saved into the cave for a note (a pasted picture): where they
//! go, what they are called, and the link the note gets.
//!
//! An image goes into the cave's images folder (`AppConfig::images_folder`,
//! created with the first image) and is linked from the cave root
//! (`/images/name.png`), so the link survives the note moving; without an
//! images folder it goes beside the note and is linked by its bare file
//! name. The file is named `<note slug>-<YYYYMMDD>-<HHMMSS>.<ext>` in local
//! time, `-2`, `-3`, … appended when that name is taken. Nothing is ever
//! overwritten: the file is created with `create_new`.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;

use super::helpers::validate_folder_path;
use super::{Cave, CaveError};

/// An image file written into the cave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedImage {
    /// The file, cave-relative with forward slashes.
    pub relative_path: String,
    /// What goes between the parentheses of `![](…)` in the note:
    /// `/<folder>/<name>` from the cave root when an images folder is set,
    /// the bare file name beside the note otherwise; percent-encoded where
    /// Markdown or the editor needs it (a space, parentheses, `%`).
    pub link: String,
}

/// ASCII characters of a file name or folder that a link destination cannot
/// hold as they are: whitespace and controls end it, `(`/`)`, `<`/`>` and
/// `[`/`]` are Markdown syntax (the editor ends a source at the first `)`),
/// `%` starts an escape, `#`/`?` mean a fragment or query to a browser, and
/// a `:` would make a bare name such as `Re:Volvo-….png` read as a URL with
/// the scheme `Re` (`%3A` is decoded only after that check).
fn needs_encoding(c: char) -> bool {
    c.is_ascii_control()
        || matches!(
            c,
            ' ' | '"' | '#' | '%' | '(' | ')' | ':' | '<' | '>' | '?' | '[' | '\\' | ']' | '`'
        )
}

/// `path` (forward slashes) as a link destination: each character of
/// [`needs_encoding`] percent-encoded, everything else (the slashes and
/// non-ASCII letters included) kept readable. `cave_image_path` decodes it
/// back.
fn encode_link(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        if needs_encoding(c) {
            out.push_str(&format!("%{:02X}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// The stem of the `n`th candidate name (1: no suffix).
fn candidate_stem(base: &str, n: u32) -> String {
    if n == 1 {
        base.to_string()
    } else {
        format!("{base}-{n}")
    }
}

impl Cave {
    /// Write an image for the note `note_slug` (case-insensitive): into
    /// `images_folder` (cave-relative, as `AppConfig::images_folder` gives
    /// it; created when missing) or, with `None`, beside the note. Named
    /// `<note slug>-<YYYYMMDD>-<HHMMSS>.<extension>` in local time, with
    /// `-2`, `-3`, … on a collision; `extension` (ASCII letters and digits,
    /// stored lowercase) says the format. See [`SavedImage`] for the link.
    pub fn save_image(
        &self,
        note_slug: &str,
        images_folder: Option<&str>,
        bytes: &[u8],
        extension: &str,
    ) -> Result<SavedImage, CaveError> {
        let now = chrono::Local::now().naive_local();
        self.write_new_image(note_slug, images_folder, extension, now, |file| {
            file.write_all(bytes)
        })
    }

    /// [`Cave::save_image`] at the time `now`, for tests.
    #[cfg(test)]
    fn save_image_at(
        &self,
        note_slug: &str,
        images_folder: Option<&str>,
        bytes: &[u8],
        extension: &str,
        now: NaiveDateTime,
    ) -> Result<SavedImage, CaveError> {
        self.write_new_image(note_slug, images_folder, extension, now, |file| {
            file.write_all(bytes)
        })
    }

    /// Create a new image file for `note_slug` named by the rule of
    /// [`Cave::save_image`] at `now`, and fill it with `write`. A file whose
    /// write fails is removed again.
    fn write_new_image(
        &self,
        note_slug: &str,
        images_folder: Option<&str>,
        extension: &str,
        now: NaiveDateTime,
        write: impl FnOnce(&mut File) -> std::io::Result<()>,
    ) -> Result<SavedImage, CaveError> {
        if extension.is_empty() || !extension.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(CaveError::InvalidArguments(format!(
                "not an image file extension: {extension:?}"
            )));
        }
        let extension = extension.to_ascii_lowercase();
        let slug = self.resolve_slug(note_slug)?;
        let (dir, folder) = self.image_dir(&slug, images_folder)?;
        let base = format!("{slug}-{}", now.format("%Y%m%d-%H%M%S"));
        let mut n = 1u32;
        let (path, mut file) = loop {
            let name = format!("{}.{extension}", candidate_stem(&base, n));
            let path = dir.join(&name);
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => break (path, file),
                Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                    n = n
                        .checked_add(1)
                        .ok_or_else(|| CaveError::SlugExhausted(base.clone()))?;
                }
                Err(err) => return Err(err.into()),
            }
        };
        if let Err(err) = write(&mut file).and_then(|()| file.sync_all()) {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(err.into());
        }
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let relative_path = self.relative_dir(&path);
        let link = match folder {
            Some(folder) => format!("/{}", encode_link(&format!("{folder}/{name}"))),
            None => encode_link(&name),
        };
        Ok(SavedImage {
            relative_path,
            link,
        })
    }

    /// The directory a new image of the note `slug` goes into, and the
    /// images folder when it is that: `images_folder` (validated; an
    /// existing folder of that name in another case (`same_folder`) is
    /// used as it is spelled on disk; created when missing; never outside
    /// the cave) or the note's own directory.
    fn image_dir(
        &self,
        slug: &str,
        images_folder: Option<&str>,
    ) -> Result<(PathBuf, Option<String>), CaveError> {
        match images_folder {
            Some(folder) => {
                validate_folder_path(Path::new(folder))?;
                let folder = if self.path.join(folder).is_dir() {
                    folder.to_string()
                } else {
                    self.list_folders()?
                        .into_iter()
                        .find(|existing| super::same_folder(existing, folder))
                        .unwrap_or_else(|| folder.to_string())
                };
                let folder = folder.as_str();
                let dir = self.path.join(folder);
                self.check_containment(&dir)?;
                std::fs::create_dir_all(&dir)?;
                // Created through a symlink that points out of the cave?
                self.check_containment(&dir)?;
                Ok((dir, Some(folder.to_string())))
            }
            None => {
                let note = self
                    .notes
                    .get(slug)
                    .ok_or_else(|| CaveError::NotFound(slug.to_string()))?;
                let dir = note.parent().unwrap_or(&self.path).to_path_buf();
                Ok((dir, None))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::cave_image_path;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nnot really";

    fn at(time: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(time, "%Y-%m-%d %H:%M:%S").unwrap()
    }

    fn cave_with(notes: &[(&str, &str)]) -> (tempfile::TempDir, Cave) {
        let dir = tempfile::tempdir().unwrap();
        for (path, body) in notes {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        }
        let mut cave = Cave::new(dir.path().to_path_buf());
        cave.ensure_scanned().unwrap();
        (dir, cave)
    }

    /// The file the link of `saved` points at, read from the directory of
    /// the note at `note_dir` the way the editor and the slides resolve it.
    fn resolved(note_dir: &str, saved: &SavedImage) -> Option<String> {
        cave_image_path(note_dir, &saved.link)
    }

    #[test]
    fn an_image_goes_into_the_images_folder_linked_from_the_root() {
        let (dir, cave) = cave_with(&[("projects/Volvo.md", "# Volvo\n")]);
        let saved = cave
            .save_image_at(
                "volvo",
                Some("assets/images"),
                PNG,
                "PNG",
                at("2026-12-01 09:05:07"),
            )
            .unwrap();
        assert_eq!(
            saved.relative_path,
            "assets/images/Volvo-20261201-090507.png"
        );
        assert_eq!(saved.link, "/assets/images/Volvo-20261201-090507.png");
        assert_eq!(
            std::fs::read(dir.path().join(&saved.relative_path)).unwrap(),
            PNG
        );
        assert_eq!(
            resolved("projects", &saved).as_deref(),
            Some(saved.relative_path.as_str())
        );
    }

    #[test]
    fn a_colon_in_the_slug_is_not_read_as_a_url_scheme() {
        let (_dir, cave) = cave_with(&[("notes/Re:Volvo.md", "")]);
        let now = at("2026-12-01 10:00:00");
        let beside = cave
            .save_image_at("re:volvo", None, PNG, "png", now)
            .unwrap();
        assert_eq!(beside.link, "Re%3AVolvo-20261201-100000.png");
        assert_eq!(
            resolved("notes", &beside).as_deref(),
            Some(beside.relative_path.as_str())
        );
        let rooted = cave
            .save_image_at("Re:Volvo", Some("images"), PNG, "png", now)
            .unwrap();
        assert_eq!(rooted.link, "/images/Re%3AVolvo-20261201-100000.png");
        assert_eq!(
            resolved("notes", &rooted).as_deref(),
            Some(rooted.relative_path.as_str())
        );
    }

    #[test]
    fn the_images_folder_is_matched_ignoring_case() {
        let (dir, cave) = cave_with(&[("a.md", ""), ("Pictures/keep.md", "")]);
        let saved = cave
            .save_image_at("a", Some("pictures"), PNG, "png", at("2026-12-01 10:00:00"))
            .unwrap();
        assert_eq!(saved.relative_path, "Pictures/a-20261201-100000.png");
        assert_eq!(saved.link, "/Pictures/a-20261201-100000.png");
        assert!(dir.path().join(&saved.relative_path).is_file());
    }

    #[test]
    fn without_a_folder_the_image_goes_beside_the_note() {
        let (dir, cave) = cave_with(&[("projects/volvo.md", "# Volvo\n")]);
        let saved = cave
            .save_image_at("volvo", None, PNG, "png", at("2026-12-01 23:59:59"))
            .unwrap();
        assert_eq!(saved.relative_path, "projects/volvo-20261201-235959.png");
        assert_eq!(saved.link, "volvo-20261201-235959.png");
        assert!(dir.path().join(&saved.relative_path).is_file());
        assert_eq!(
            resolved("projects", &saved).as_deref(),
            Some(saved.relative_path.as_str())
        );
    }

    #[test]
    fn a_taken_name_gets_a_numeric_suffix() {
        let (dir, cave) = cave_with(&[("a.md", "")]);
        let now = at("2026-12-01 10:00:00");
        let names: Vec<String> = (0..3)
            .map(|_| {
                cave.save_image_at("a", Some("images"), PNG, "png", now)
                    .unwrap()
                    .relative_path
            })
            .collect();
        assert_eq!(
            names,
            [
                "images/a-20261201-100000.png",
                "images/a-20261201-100000-2.png",
                "images/a-20261201-100000-3.png",
            ]
        );
        // Another extension is another name.
        let gif = cave
            .save_image_at("a", Some("images"), b"GIF89a", "gif", now)
            .unwrap();
        assert_eq!(gif.relative_path, "images/a-20261201-100000.gif");
        // Nothing was overwritten.
        assert_eq!(
            std::fs::read(dir.path().join("images/a-20261201-100000.png")).unwrap(),
            PNG
        );
    }

    #[test]
    fn a_slug_with_a_space_or_parentheses_is_encoded_in_the_link() {
        let (_dir, cave) = cave_with(&[("my notes/Möte (v2).md", "")]);
        let now = at("2026-12-01 08:00:00");
        let beside = cave
            .save_image_at("möte (v2)", None, PNG, "png", now)
            .unwrap();
        assert_eq!(
            beside.relative_path,
            "my notes/Möte (v2)-20261201-080000.png"
        );
        assert_eq!(beside.link, "Möte%20%28v2%29-20261201-080000.png");
        assert_eq!(
            resolved("my notes", &beside).as_deref(),
            Some(beside.relative_path.as_str())
        );

        let rooted = cave
            .save_image_at("Möte (v2)", Some("my images"), PNG, "png", now)
            .unwrap();
        assert_eq!(
            rooted.link,
            "/my%20images/Möte%20%28v2%29-20261201-080000.png"
        );
        assert_eq!(
            resolved("my notes", &rooted).as_deref(),
            Some(rooted.relative_path.as_str())
        );
        // Nothing in the link ends a Markdown destination early.
        assert!(!rooted.link.contains([' ', '(', ')', '<', '>']));
    }

    #[test]
    fn bad_input_writes_nothing() {
        let (dir, cave) = cave_with(&[("a.md", "")]);
        let now = at("2026-12-01 10:00:00");
        assert!(matches!(
            cave.save_image_at("missing", None, PNG, "png", now),
            Err(CaveError::NotFound(_))
        ));
        for extension in ["", "p/ng", ".png", "png "] {
            assert!(matches!(
                cave.save_image_at("a", None, PNG, extension, now),
                Err(CaveError::InvalidArguments(_))
            ));
        }
        for folder in ["../out", ".hidden"] {
            assert!(
                cave.save_image_at("a", Some(folder), PNG, "png", now)
                    .is_err(),
                "{folder}"
            );
        }
        let entries: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, ["a.md"]);
    }

    #[test]
    fn a_failed_write_leaves_no_file() {
        let (dir, cave) = cave_with(&[("a.md", "")]);
        let result = cave.write_new_image(
            "a",
            Some("images"),
            "png",
            at("2026-12-01 10:00:00"),
            |_| Err(std::io::Error::other("disk full")),
        );
        assert!(matches!(result, Err(CaveError::Io(_))));
        assert_eq!(
            std::fs::read_dir(dir.path().join("images"))
                .unwrap()
                .count(),
            0
        );
    }
}
