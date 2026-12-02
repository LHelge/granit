//! Small building blocks the cave's operations share: the two ways a file
//! is written (`write_atomic` replaces, `write_new` creates and never
//! overwrites), the name and folder-path checks that keep every path inside
//! the cave, `untitled`-style numbering, and the metadata of a template
//! file.
//!
//! They take paths and names rather than a [`Cave`](super::Cave), because
//! they need none of its indexes; the checks that do (slug uniqueness,
//! containment through symlinks) are `Cave` methods.

use std::path::{Component, Path};

use super::CaveError;

pub use granit_types::{Document, DocumentMeta};

/// Whether `a` and `b` name the same existing file or folder, as on a
/// case-insensitive file system (APFS, NTFS) `volvo.md` and `Volvo.md` do.
///
/// On Unix this compares the device and inode; elsewhere (Windows, where
/// std has no stable file id) two paths that differ only in case count as
/// the same file when both exist.
pub fn is_same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::metadata(a), std::fs::metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        a.exists()
            && b.exists()
            && a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    }
}

/// Write `bytes` to `path` atomically.
///
/// Delegates to [`atomic_write_file`], which creates a hidden sibling
/// temporary file (`.<name>.XXXXXX`), fsyncs it, and renames over the
/// target. On Linux with the `unnamed-tmpfile` feature the temp file is
/// `O_TMPFILE`, so a crash before commit leaves no leftover files.
/// On POSIX the rename is atomic; on Windows the crate uses the
/// platform's atomic replace primitive.
///
/// Using the hidden-dotfile tmp convention means a crashed commit also
/// cannot be picked up by the cave scanner (which skips dotfiles and
/// files without a `.md` extension).
pub fn write_atomic(path: &Path, bytes: impl AsRef<[u8]>) -> std::io::Result<()> {
    use std::io::Write;

    let mut file = atomic_write_file::AtomicWriteFile::open(path)?;
    file.write_all(bytes.as_ref())?;
    file.commit()?;
    Ok(())
}

/// Create `path` with `bytes`, failing if it already exists.
///
/// Uses `OpenOptions::create_new(true)` so the existence check and claim are
/// atomic at the filesystem level, closing the TOCTOU window that a separate
/// `exists()` check would leave open. Contents are fsynced before returning.
pub fn write_new(path: &Path, bytes: impl AsRef<[u8]>) -> std::io::Result<()> {
    use std::io::Write;

    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    let result = (|| -> std::io::Result<()> {
        file.write_all(bytes.as_ref())?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(e) = result {
        // Best effort: remove the partial file we just created.
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(e);
    }
    Ok(())
}

/// Build template metadata including the icon from a file on disk.
///
/// `favorite` is always `None` for templates. A free function, unlike
/// `Cave::note_meta`: a template's metadata needs nothing of the cave.
pub fn template_meta_with_icon(abs_path: &Path) -> DocumentMeta {
    let mut meta = template_meta_from_path(abs_path);
    if let Ok(raw) = std::fs::read_to_string(abs_path) {
        meta.icon = crate::markdown::Markdown::new(&raw).icon();
    }
    meta
}

/// Build template metadata from a template file path.
///
/// `favorite` is always `None` for templates. Free, like
/// [`template_meta_with_icon`]: it needs nothing of the cave.
pub fn template_meta_from_path(path: &Path) -> DocumentMeta {
    let slug = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let relative_path = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    DocumentMeta::new(slug, relative_path)
}

/// Validate a bare note filename (no directory components).
/// Must be non-empty, no path separators, no null bytes, not starting with a dot.
pub fn validate_name(name: &str) -> Result<(), CaveError> {
    if name.is_empty() {
        return Err(CaveError::InvalidName("name cannot be empty".to_string()));
    }
    if name.contains('/') || name.contains('\\') || name.contains('\0') {
        return Err(CaveError::InvalidName(
            "name cannot contain path separators".to_string(),
        ));
    }
    if name.starts_with('.') {
        return Err(CaveError::InvalidName(
            "name cannot start with a dot".to_string(),
        ));
    }
    Ok(())
}

/// Validate a relative folder path using `Path::components()`.
///
/// Rejects traversal (`..`), current-dir (`.`), root, and hidden components.
pub fn validate_folder_path(path: &Path) -> Result<(), CaveError> {
    let mut has_components = false;
    for component in path.components() {
        match component {
            Component::Normal(s) => {
                has_components = true;
                let s = s.to_string_lossy();
                if s.starts_with('.') {
                    return Err(CaveError::InvalidName(format!(
                        "path component cannot start with a dot: {s:?}"
                    )));
                }
                if s.contains('\0') {
                    return Err(CaveError::InvalidName(format!(
                        "invalid characters in path component: {s:?}"
                    )));
                }
            }
            _ => {
                return Err(CaveError::InvalidName(format!(
                    "invalid path component: {component:?}"
                )));
            }
        }
    }
    if !has_components {
        return Err(CaveError::InvalidName(
            "folder path cannot be empty".to_string(),
        ));
    }
    Ok(())
}

/// The first of `base`, `base-2`, `base-3`, … that `taken` says is free:
/// how an untitled note, template, skill, task or presentation template is
/// named. [`CaveError::SlugExhausted`] when the numbers run out.
pub(super) fn numbered_name(base: &str, taken: impl Fn(&str) -> bool) -> Result<String, CaveError> {
    if !taken(base) {
        return Ok(base.to_string());
    }
    let mut n = 2u32;
    loop {
        let candidate = format!("{base}-{n}");
        if !taken(&candidate) {
            return Ok(candidate);
        }
        n = n
            .checked_add(1)
            .ok_or_else(|| CaveError::SlugExhausted(base.to_string()))?;
    }
}

/// Ensure the name has a .md extension, adding it if missing.
pub fn ensure_md_extension(name: &str) -> String {
    if name.ends_with(".md") {
        name.to_string()
    } else {
        format!("{name}.md")
    }
}

/// Strip any trailing `.md` extension(s) from a user-supplied note/template name.
///
/// The slug is always the filename stem, so a name like `"foo.md"` must become
/// the slug `"foo"` (file `foo.md`). Without this, the index would key the note
/// under `"foo.md"` while every rescan derives `"foo"` from the file stem — and
/// a rename to `"bar.md"` would rewrite inbound wiki-links to the bogus
/// `[[bar.md]]` on disk, permanently breaking them after the next restart.
pub fn normalize_note_name(name: &str) -> &str {
    let mut name = name;
    while let Some(stripped) = name.strip_suffix(".md") {
        name = stripped;
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_same_file_tells_one_file_under_two_names_from_two_files() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("volvo.md");
        let b = dir.path().join("saab.md");
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        assert!(is_same_file(&a, &a));
        assert!(!is_same_file(&a, &b));
        assert!(!is_same_file(&a, &dir.path().join("missing.md")));
        assert!(is_same_file(dir.path(), dir.path()));
        // A second name for the same file, as `Volvo.md` is for `volvo.md`
        // on a case-insensitive file system (a hard link, so the test also
        // runs on a case-sensitive one).
        #[cfg(unix)]
        {
            let alias = dir.path().join("volvo-alias.md");
            std::fs::hard_link(&a, &alias).unwrap();
            assert!(is_same_file(&alias, &a));
        }
    }

    #[test]
    fn plain_note_names_are_valid() {
        assert!(validate_name("my-note").is_ok());
        assert!(validate_name("Note Title").is_ok());
        assert!(validate_name("2024-01-01").is_ok());
    }

    #[test]
    fn empty_hidden_or_path_like_note_names_are_invalid() {
        assert!(validate_name("").is_err());
        assert!(validate_name("../escape").is_err());
        assert!(validate_name("sub/path").is_err());
        assert!(validate_name(".hidden").is_err());
    }

    #[test]
    fn a_name_gains_the_md_extension_once() {
        assert_eq!(ensure_md_extension("note"), "note.md");
        assert_eq!(ensure_md_extension("note.md"), "note.md");
    }

    #[test]
    fn numbered_name_takes_the_base_when_free_else_the_first_free_number() {
        assert_eq!(numbered_name("untitled", |_| false).unwrap(), "untitled");
        let taken = ["untitled", "untitled-2", "untitled-3"];
        assert_eq!(
            numbered_name("untitled", |name| taken.contains(&name)).unwrap(),
            "untitled-4"
        );
        // A gap is filled rather than skipped.
        let taken = ["untitled", "untitled-3"];
        assert_eq!(
            numbered_name("untitled", |name| taken.contains(&name)).unwrap(),
            "untitled-2"
        );
    }

    #[test]
    fn a_template_meta_has_the_stem_and_no_favorite() {
        let meta = template_meta_from_path(Path::new("daily.md"));
        assert_eq!(meta.slug, "daily");
        assert!(meta.favorite.is_none());
    }

    #[test]
    fn plain_and_nested_folder_paths_are_valid() {
        assert!(validate_folder_path(Path::new("notes")).is_ok());
        assert!(validate_folder_path(Path::new("a/b/c")).is_ok());
        assert!(validate_folder_path(Path::new("My Folder")).is_ok());
    }

    #[test]
    fn empty_hidden_or_parent_folder_paths_are_invalid() {
        assert!(validate_folder_path(Path::new("")).is_err());
        assert!(validate_folder_path(Path::new("..")).is_err());
        assert!(validate_folder_path(Path::new("a/../b")).is_err());
        assert!(validate_folder_path(Path::new(".hidden")).is_err());
    }

    #[test]
    fn an_atomic_write_creates_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("note.md");
        write_atomic(&target, b"hello").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"hello");
    }

    #[test]
    fn an_atomic_write_replaces_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("note.md");
        std::fs::write(&target, "old").unwrap();
        write_atomic(&target, b"new").unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
    }

    #[test]
    fn an_atomic_write_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("note.md");
        write_atomic(&target, b"payload").unwrap();
        let entries: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        // Only the committed file should remain; no sibling temp/dotfiles.
        assert_eq!(entries, vec!["note.md".to_string()]);
    }
}
