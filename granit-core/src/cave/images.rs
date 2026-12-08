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
//!
//! Both kinds go in in two steps, so a host writes the bytes without the
//! cave's lock: pasted image bytes through [`Cave::reserve_image`], then
//! [`NewImage::write`]; an image file pasted or dropped through
//! [`Cave::start_image_copy`], then [`ImageCopy::finish`], copied under the
//! same rule unless it is already inside the cave outside a hidden folder:
//! then it is linked where it is.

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

/// A new image file created (empty, its name taken) in the cave by
/// [`Cave::reserve_image`], to be filled by [`NewImage::write`]. Dropped
/// unfilled, it leaves an empty file behind.
#[derive(Debug)]
pub struct NewImage {
    path: PathBuf,
    file: File,
    saved: SavedImage,
}

impl NewImage {
    /// Write `bytes` into the file, sync it and give the image's link.
    /// Touches no cave state, so a host runs it without the cave's lock; a
    /// write that fails removes the file again.
    pub fn write(self, bytes: &[u8]) -> Result<SavedImage, CaveError> {
        self.fill(|file| file.write_all(bytes))
    }

    /// Fill the file with `write` and sync it; a file whose write fails is
    /// removed again. Needs no cave.
    fn fill(
        mut self,
        write: impl FnOnce(&mut File) -> std::io::Result<()>,
    ) -> Result<SavedImage, CaveError> {
        if let Err(err) = write(&mut self.file).and_then(|()| self.file.sync_all()) {
            drop(self.file);
            let _ = std::fs::remove_file(&self.path);
            return Err(err.into());
        }
        Ok(self.saved)
    }
}

/// What [`Cave::start_image_copy`] decided for a pasted or dropped image
/// file.
#[derive(Debug)]
pub enum ImageCopy {
    /// The file is in the cave already: linked where it is.
    Linked(SavedImage),
    /// The file goes into the cave as a copy, still to be made.
    Copy(PendingCopy),
}

/// A copy of an image file into the cave whose target is created (its name
/// taken) but not filled; [`ImageCopy::finish`] copies the bytes.
#[derive(Debug)]
pub struct PendingCopy {
    from: File,
    target: NewImage,
}

impl ImageCopy {
    /// Copy the bytes, if there are any to copy, and give the image's link.
    /// Touches no cave state, so a host runs it without the cave's lock; a
    /// copy that fails removes the target file again.
    pub fn finish(self) -> Result<SavedImage, CaveError> {
        match self {
            ImageCopy::Linked(saved) => Ok(saved),
            ImageCopy::Copy(PendingCopy { mut from, target }) => {
                target.fill(|file| std::io::copy(&mut from, file).map(|_| ()))
            }
        }
    }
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
    /// Create the file for a new image of the note `note_slug`
    /// (case-insensitive), empty, without writing any bytes:
    /// [`NewImage::write`] then fills it without the cave, so a host holding
    /// the cave's lock writes after releasing it. It goes into
    /// `images_folder` (cave-relative, as `AppConfig::images_folder` gives
    /// it; created when missing) or, with `None`, beside the note. Named
    /// `<note slug>-<YYYYMMDD>-<HHMMSS>.<extension>` in local time, with
    /// `-2`, `-3`, … on a collision (created with `create_new`, so the name
    /// is taken from here on); `extension` (ASCII letters and digits, stored
    /// lowercase) says the format. See [`SavedImage`] for the link.
    pub fn reserve_image(
        &self,
        note_slug: &str,
        images_folder: Option<&str>,
        extension: &str,
    ) -> Result<NewImage, CaveError> {
        let now = chrono::Local::now().naive_local();
        self.reserve_image_at(note_slug, images_folder, extension, now)
    }

    /// [`Cave::reserve_image`] and [`NewImage::write`] at the time `now`,
    /// for tests.
    #[cfg(test)]
    fn save_image_at(
        &self,
        note_slug: &str,
        images_folder: Option<&str>,
        bytes: &[u8],
        extension: &str,
        now: NaiveDateTime,
    ) -> Result<SavedImage, CaveError> {
        self.reserve_image_at(note_slug, images_folder, extension, now)?
            .write(bytes)
    }

    /// Decide where the image file at `source` (a pasted or dropped file)
    /// goes for the note `note_slug` (case-insensitive), without copying any
    /// bytes; [`ImageCopy::finish`] then completes it without the cave, so a
    /// host holding the cave's lock copies after releasing it. A file
    /// inside the cave (after resolving symlinks) is linked where it is
    /// ([`ImageCopy::Linked`]): by its bare name when it is in the note's
    /// own directory, else from the cave root (`/<path>`), encoded like a
    /// saved image's link; except under a hidden folder (a component
    /// starting with `.`, so `.granit/` too), which the presentation server
    /// never serves: such a file is copied like one from outside. For any
    /// other file the target is created empty
    /// under the naming rule of [`Cave::reserve_image`] (which reserves the
    /// name, so files added within one second each get their own), its
    /// extension (stored lowercase) kept, and the source opened
    /// ([`ImageCopy::Copy`]); [`ImageCopy::finish`] copies the bytes and
    /// needs no cave. A missing or unreadable `source` is `CaveError::Io`, a
    /// folder `CaveError::InvalidArguments`; which extensions are images is
    /// the caller's to decide.
    pub fn start_image_copy(
        &self,
        note_slug: &str,
        images_folder: Option<&str>,
        source: &Path,
    ) -> Result<ImageCopy, CaveError> {
        let now = chrono::Local::now().naive_local();
        self.start_image_copy_at(note_slug, images_folder, source, now)
    }

    /// [`Cave::start_image_copy`] at the time `now`.
    fn start_image_copy_at(
        &self,
        note_slug: &str,
        images_folder: Option<&str>,
        source: &Path,
        now: NaiveDateTime,
    ) -> Result<ImageCopy, CaveError> {
        let slug = self.resolve_slug(note_slug)?;
        let real = std::fs::canonicalize(source)?;
        if !std::fs::metadata(&real)?.is_file() {
            return Err(CaveError::InvalidArguments(format!(
                "not a file: {}",
                source.display()
            )));
        }
        let root = std::fs::canonicalize(&self.path)?;
        if let Ok(inside) = real.strip_prefix(&root) {
            let hidden = inside
                .components()
                .any(|part| part.as_os_str().to_string_lossy().starts_with('.'));
            if !hidden {
                return self.link_in_cave(&slug, inside).map(ImageCopy::Linked);
            }
        }
        let extension = source
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default();
        let from = File::open(&real)?;
        let target = self.reserve_image_at(&slug, images_folder, extension, now)?;
        Ok(ImageCopy::Copy(PendingCopy { from, target }))
    }

    /// [`Cave::start_image_copy`] and [`ImageCopy::finish`] at the time
    /// `now`, for tests.
    #[cfg(test)]
    fn copy_image_at(
        &self,
        note_slug: &str,
        images_folder: Option<&str>,
        source: &Path,
        now: NaiveDateTime,
    ) -> Result<SavedImage, CaveError> {
        self.start_image_copy_at(note_slug, images_folder, source, now)?
            .finish()
    }

    /// The link from the note `slug` to the file at the cave-relative
    /// `inside` (see [`Cave::start_image_copy`]).
    fn link_in_cave(&self, slug: &str, inside: &Path) -> Result<SavedImage, CaveError> {
        let parts = inside
            .components()
            .map(|component| match component {
                std::path::Component::Normal(part) => part.to_str(),
                _ => None,
            })
            .collect::<Option<Vec<&str>>>()
            .filter(|parts| !parts.is_empty())
            .ok_or_else(|| {
                CaveError::InvalidName(format!("not a usable file name: {}", inside.display()))
            })?;
        let relative_path = parts.join("/");
        let (dir, name) = parts.split_at(parts.len() - 1);
        let link = if dir.join("/") == self.note_dir(slug)? {
            encode_link(name[0])
        } else {
            format!("/{}", encode_link(&relative_path))
        };
        Ok(SavedImage {
            relative_path,
            link,
        })
    }

    /// [`Cave::reserve_image`] at the time `now`.
    fn reserve_image_at(
        &self,
        note_slug: &str,
        images_folder: Option<&str>,
        extension: &str,
        now: NaiveDateTime,
    ) -> Result<NewImage, CaveError> {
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
        let (path, file) = loop {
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
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let relative_path = self.relative_dir(&path);
        let link = match folder {
            Some(folder) => format!("/{}", encode_link(&format!("{folder}/{name}"))),
            None => encode_link(&name),
        };
        Ok(NewImage {
            path,
            file,
            saved: SavedImage {
                relative_path,
                link,
            },
        })
    }

    /// The directory a new image of the note `slug` goes into, and the
    /// images folder when it is that: `images_folder` (validated; an
    /// existing folder of that name in another case (`same_folder`) is
    /// used as it is spelled on disk; created when missing; never outside
    /// the cave) or the note's own directory.
    ///
    /// The spelling comes from listing the cave's folders, not from asking
    /// the disk whether the path exists: a case-insensitive disk (macOS,
    /// Windows) finds `Pictures` under `pictures` too, and a link written
    /// with that spelling breaks once the cave is on a case-sensitive one.
    fn image_dir(
        &self,
        slug: &str,
        images_folder: Option<&str>,
    ) -> Result<(PathBuf, Option<String>), CaveError> {
        match images_folder {
            Some(folder) => {
                validate_folder_path(Path::new(folder))?;
                let folders = self.list_folders()?;
                let folder = folders
                    .iter()
                    .find(|existing| *existing == folder)
                    .or_else(|| {
                        folders
                            .iter()
                            .find(|existing| super::same_folder(existing, folder))
                    })
                    .map_or_else(|| folder.to_string(), String::clone);
                let folder = folder.as_str();
                let dir = self.path.join(folder);
                self.check_containment(&dir)?;
                std::fs::create_dir_all(&dir)?;
                // Created through a symlink that points out of the cave?
                self.check_containment(&dir)?;
                Ok((dir, Some(folder.to_string())))
            }
            None => {
                let note = self.note_path(slug)?;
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
    fn a_file_outside_the_cave_is_copied_under_the_naming_rule() {
        let (dir, cave) = cave_with(&[("projects/Volvo.md", "")]);
        let outside = tempfile::tempdir().unwrap();
        let photo = outside.path().join("Holiday photo.JPG");
        std::fs::write(&photo, b"jpeg bytes").unwrap();
        let now = at("2026-12-01 09:05:07");
        let first = cave
            .copy_image_at("volvo", Some("images"), &photo, now)
            .unwrap();
        assert_eq!(first.relative_path, "images/Volvo-20261201-090507.jpg");
        assert_eq!(first.link, "/images/Volvo-20261201-090507.jpg");
        assert_eq!(
            std::fs::read(dir.path().join(&first.relative_path)).unwrap(),
            b"jpeg bytes"
        );
        // A second file in the same second gets its own name.
        let second = cave
            .copy_image_at("volvo", Some("images"), &photo, now)
            .unwrap();
        assert_eq!(second.relative_path, "images/Volvo-20261201-090507-2.jpg");
        // Without an images folder: beside the note, by its bare name.
        let beside = cave.copy_image_at("volvo", None, &photo, now).unwrap();
        assert_eq!(beside.relative_path, "projects/Volvo-20261201-090507.jpg");
        assert_eq!(
            resolved("projects", &beside).as_deref(),
            Some(beside.relative_path.as_str())
        );
        // The source is left alone.
        assert_eq!(std::fs::read(&photo).unwrap(), b"jpeg bytes");
    }

    #[test]
    fn the_copy_is_finished_without_the_cave() {
        let (dir, cave) = cave_with(&[("a.md", "")]);
        let outside = tempfile::tempdir().unwrap();
        let photo = outside.path().join("p.png");
        std::fs::write(&photo, b"png bytes").unwrap();
        let now = at("2026-12-01 10:00:00");
        let first = cave
            .start_image_copy_at("a", Some("images"), &photo, now)
            .unwrap();
        // The name is taken before any byte is copied.
        let second = cave
            .start_image_copy_at("a", Some("images"), &photo, now)
            .unwrap();
        assert_eq!(
            files_under(&dir.path().join("images")),
            ["a-20261201-100000-2.png", "a-20261201-100000.png"]
        );
        drop(cave);
        assert_eq!(
            first.finish().unwrap().relative_path,
            "images/a-20261201-100000.png"
        );
        assert_eq!(
            second.finish().unwrap().relative_path,
            "images/a-20261201-100000-2.png"
        );
        assert_eq!(
            std::fs::read(dir.path().join("images/a-20261201-100000-2.png")).unwrap(),
            b"png bytes"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_copy_leaves_no_file() {
        let (dir, cave) = cave_with(&[("a.md", "")]);
        let outside = tempfile::tempdir().unwrap();
        // A directory opens as a file on unix, but reading it fails.
        let copy = ImageCopy::Copy(PendingCopy {
            from: File::open(outside.path()).unwrap(),
            target: cave
                .reserve_image_at("a", Some("images"), "png", at("2026-12-01 10:00:00"))
                .unwrap(),
        });
        assert!(matches!(copy.finish(), Err(CaveError::Io(_))));
        assert!(files_under(&dir.path().join("images")).is_empty());
    }

    #[test]
    fn a_file_inside_the_cave_is_linked_where_it_is() {
        let (dir, cave) = cave_with(&[
            ("projects/Volvo.md", ""),
            ("projects/chart.png", "png"),
            ("assets/My shot (1).png", "png"),
        ]);
        let before = files_under(dir.path());
        let now = at("2026-12-01 09:05:07");

        let beside = cave
            .copy_image_at(
                "volvo",
                Some("images"),
                &dir.path().join("projects/chart.png"),
                now,
            )
            .unwrap();
        assert_eq!(beside.relative_path, "projects/chart.png");
        assert_eq!(beside.link, "chart.png");

        // A path through `..` is the same file.
        let elsewhere = cave
            .copy_image_at(
                "volvo",
                None,
                &dir.path().join("projects/../assets/My shot (1).png"),
                now,
            )
            .unwrap();
        assert_eq!(elsewhere.relative_path, "assets/My shot (1).png");
        assert_eq!(elsewhere.link, "/assets/My%20shot%20%281%29.png");
        assert_eq!(
            resolved("projects", &elsewhere).as_deref(),
            Some(elsewhere.relative_path.as_str())
        );
        // Nothing was copied, no images folder made.
        assert_eq!(files_under(dir.path()), before);
    }

    #[test]
    fn a_file_in_a_hidden_folder_of_the_cave_is_copied() {
        let (dir, cave) = cave_with(&[
            ("a.md", ""),
            (".granit/presentations/bg.png", "background"),
            ("notes/.drafts/shot.PNG", "shot"),
        ]);
        let now = at("2026-12-01 10:00:00");
        let bg = cave
            .copy_image_at(
                "a",
                Some("images"),
                &dir.path().join(".granit/presentations/bg.png"),
                now,
            )
            .unwrap();
        assert_eq!(bg.relative_path, "images/a-20261201-100000.png");
        assert_eq!(bg.link, "/images/a-20261201-100000.png");
        assert_eq!(
            std::fs::read(dir.path().join(&bg.relative_path)).unwrap(),
            b"background"
        );
        let shot = cave
            .copy_image_at("a", None, &dir.path().join("notes/.drafts/shot.PNG"), now)
            .unwrap();
        assert_eq!(shot.relative_path, "a-20261201-100000.png");
        // The originals stay.
        assert!(dir.path().join(".granit/presentations/bg.png").is_file());
        assert!(dir.path().join("notes/.drafts/shot.PNG").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_into_the_cave_is_linked_to_its_target() {
        let (dir, cave) = cave_with(&[("a.md", ""), ("pics/a.png", "png")]);
        let outside = tempfile::tempdir().unwrap();
        let link = outside.path().join("shortcut.png");
        std::os::unix::fs::symlink(dir.path().join("pics/a.png"), &link).unwrap();
        let saved = cave
            .copy_image_at("a", Some("images"), &link, at("2026-12-01 10:00:00"))
            .unwrap();
        assert_eq!(saved.link, "/pics/a.png");
        assert!(!dir.path().join("images").exists());
    }

    #[test]
    fn a_folder_or_a_missing_file_is_not_copied() {
        let (dir, cave) = cave_with(&[("a.md", "")]);
        let outside = tempfile::tempdir().unwrap();
        let folder = outside.path().join("photos.png");
        std::fs::create_dir(&folder).unwrap();
        let now = at("2026-12-01 10:00:00");
        assert!(matches!(
            cave.copy_image_at("a", Some("images"), &folder, now),
            Err(CaveError::InvalidArguments(_))
        ));
        assert!(matches!(
            cave.copy_image_at("a", Some("images"), &outside.path().join("gone.png"), now),
            Err(CaveError::Io(_))
        ));
        let file = outside.path().join("x.png");
        std::fs::write(&file, "png").unwrap();
        assert!(matches!(
            cave.copy_image_at("missing", Some("images"), &file, now),
            Err(CaveError::NotFound(_))
        ));
        assert!(!dir.path().join("images").exists());
    }

    /// Every file under `root`, cave-relative, sorted.
    fn files_under(root: &Path) -> Vec<String> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(root, &path, out);
                } else {
                    let relative = path.strip_prefix(root).unwrap();
                    out.push(relative.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        let mut out = Vec::new();
        walk(root, root, &mut out);
        out.sort();
        out
    }

    #[test]
    fn the_write_is_finished_without_the_cave() {
        let (dir, cave) = cave_with(&[("a.md", "")]);
        let now = at("2026-12-01 10:00:00");
        let first = cave
            .reserve_image_at("a", Some("images"), "PNG", now)
            .unwrap();
        // The name is taken before any byte is written.
        let second = cave
            .reserve_image_at("a", Some("images"), "png", now)
            .unwrap();
        assert_eq!(
            files_under(&dir.path().join("images")),
            ["a-20261201-100000-2.png", "a-20261201-100000.png"]
        );
        drop(cave);
        let saved = second.write(b"second").unwrap();
        assert_eq!(saved.relative_path, "images/a-20261201-100000-2.png");
        assert_eq!(saved.link, "/images/a-20261201-100000-2.png");
        assert_eq!(
            first.write(PNG).unwrap().relative_path,
            "images/a-20261201-100000.png"
        );
        assert_eq!(
            std::fs::read(dir.path().join("images/a-20261201-100000.png")).unwrap(),
            PNG
        );
        assert_eq!(
            std::fs::read(dir.path().join("images/a-20261201-100000-2.png")).unwrap(),
            b"second"
        );
    }

    #[test]
    fn a_failed_write_leaves_no_file() {
        let (dir, cave) = cave_with(&[("a.md", "")]);
        let result = cave
            .reserve_image_at("a", Some("images"), "png", at("2026-12-01 10:00:00"))
            .unwrap()
            .fill(|_| Err(std::io::Error::other("disk full")));
        assert!(matches!(result, Err(CaveError::Io(_))));
        assert_eq!(
            std::fs::read_dir(dir.path().join("images"))
                .unwrap()
                .count(),
            0
        );
    }
}
