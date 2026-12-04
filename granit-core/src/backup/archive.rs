//! Packing a cave directory into a tar + zstd archive, and unpacking one.
//!
//! [`pack_cave`] streams: it walks the cave and writes each file through tar
//! and zstd into any writer as it reads it, so what it holds in memory is
//! the compressor's window and a copy buffer, whatever the size of the cave.
//! The backup writes it into the encryptor and a temporary file
//! (`super::sealed`).
//!
//! The cave stays open while it is packed, so a file may change, appear or
//! vanish meanwhile. A file or folder that vanished after its folder was
//! listed is left out, as if it had been deleted just before the backup;
//! one that appeared is left out too. A file is read from one open handle,
//! and its size and modification time are compared after it was copied:
//! when they changed, its copy may be torn, and packing fails with
//! [`BackupError::ChangedDuringBackup`] rather than archive it. A file
//! replaced by a rename while it is read (as Granit saves notes) keeps the
//! handle on the old file, which is archived whole.

use std::fs::{File, Metadata};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::SystemTime;

use super::crypto::KEY_FILE_NAME;
use super::{BackupError, GRANIT_DIR};

/// zstd level 3: good ratio on markdown at interactive speed.
const ZSTD_LEVEL: i32 = 3;

/// The embedding cache in `.granit/`, regenerated from the notes anyway.
const EMBEDDINGS_FILE_NAME: &str = "embeddings.bin";

/// Directory names excluded wherever they appear. `.git` is regenerable
/// from its remote and can dwarf the notes themselves. Flip this to
/// include version history in backups.
const EXCLUDED_DIRS: [&str; 1] = [".git"];

/// Whether a path relative to the cave root stays out of the archive: the
/// key cache (it must not be protected by itself), the embedding cache, and
/// [`EXCLUDED_DIRS`].
fn is_excluded(relative: &Path) -> bool {
    if [KEY_FILE_NAME, EMBEDDINGS_FILE_NAME]
        .iter()
        .any(|name| relative == Path::new(GRANIT_DIR).join(name))
    {
        return true;
    }
    relative
        .components()
        .any(|c| EXCLUDED_DIRS.contains(&c.as_os_str().to_string_lossy().as_ref()))
}

/// Pack the whole cave (notes, attachments, and `.granit/` configuration,
/// minus the exclusions above) as a tar.zst archive into `out`, and hand
/// `out` back once the archive is complete in it. `out` is not flushed.
pub(crate) fn pack_cave<W: Write>(cave_root: &Path, out: W) -> Result<W, BackupError> {
    let encoder = zstd::Encoder::new(out, ZSTD_LEVEL)?;
    let mut builder = tar::Builder::new(encoder);
    append_dir(&mut builder, cave_root, cave_root)?;
    let encoder = builder.into_inner()?;
    Ok(encoder.finish()?)
}

/// Unpack a tar.zst archive (the decrypted payload of a backup container)
/// into `target`, which must already exist. `tar::Archive::unpack` refuses
/// entries that would escape the target directory.
pub(crate) fn unpack_cave(archive: &[u8], target: &Path) -> Result<(), BackupError> {
    let decoder = zstd::Decoder::new(archive)?;
    let mut tar = tar::Archive::new(decoder);
    tar.unpack(target)?;
    Ok(())
}

/// `None` for a path that vanished after its folder was listed, which is
/// then left out of the archive.
fn unless_vanished<T>(result: io::Result<T>) -> Result<Option<T>, BackupError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

fn append_dir<W: Write>(
    builder: &mut tar::Builder<W>,
    root: &Path,
    dir: &Path,
) -> Result<(), BackupError> {
    let Some(listing) = unless_vanished(std::fs::read_dir(dir))? else {
        return Ok(());
    };
    let mut entries = Vec::new();
    for entry in listing {
        entries.extend(unless_vanished(entry)?);
    }
    // Deterministic ordering makes archives (and tests) reproducible.
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let path = entry.path();
        // The walk starts at `root` and joins entry names, so every path is
        // under it; one that is not is skipped rather than archived.
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        if is_excluded(relative) {
            continue;
        }
        let Some(file_type) = unless_vanished(entry.file_type())? else {
            continue;
        };
        if file_type.is_dir() {
            // Explicit dir entries so empty folders survive a restore.
            if unless_vanished(builder.append_dir(relative, &path))?.is_some() {
                append_dir(builder, root, &path)?;
            }
        } else if file_type.is_file() {
            append_file(builder, &path, relative)?;
        }
        // Symlinks are skipped: a cave is expected to be plain files, and
        // following links could leak content from outside the cave.
    }
    Ok(())
}

/// What tells that a file changed while it was copied.
fn fingerprint(meta: &Metadata) -> (u64, Option<SystemTime>) {
    (meta.len(), meta.modified().ok())
}

/// Archive the file at `path` as `relative`, from one open handle: exactly
/// the size its header records, and only if the file did not change while
/// it was copied.
fn append_file<W: Write>(
    builder: &mut tar::Builder<W>,
    path: &Path,
    relative: &Path,
) -> Result<(), BackupError> {
    let Some(mut file) = unless_vanished(File::open(path))? else {
        return Ok(());
    };
    let before = file.metadata()?;
    let mut header = tar::Header::new_gnu();
    header.set_metadata_in_mode(&before, tar::HeaderMode::Complete);
    // Never more than the recorded size, so a file that grows meanwhile
    // cannot overrun its entry; a change of any kind fails the check below.
    builder.append_data(&mut header, relative, (&mut file).take(before.len()))?;
    if fingerprint(&file.metadata()?) != fingerprint(&before) {
        return Err(BackupError::ChangedDuringBackup(relative.to_path_buf()));
    }
    Ok(())
}

/// A writer that keeps what is written to it and, before each write, calls
/// a hook with the number of bytes written so far, so that a test can act
/// on the cave while it is packed.
#[cfg(test)]
pub(crate) struct WriteHook<F: FnMut(usize)> {
    pub(crate) bytes: Vec<u8>,
    /// The most bytes one write handed over.
    pub(crate) largest_write: usize,
    hook: F,
}

#[cfg(test)]
impl<F: FnMut(usize)> WriteHook<F> {
    pub(crate) fn new(hook: F) -> Self {
        Self {
            bytes: Vec::new(),
            largest_write: 0,
            hook,
        }
    }
}

#[cfg(test)]
impl<F: FnMut(usize)> Write for WriteHook<F> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (self.hook)(self.bytes.len());
        self.largest_write = self.largest_write.max(buf.len());
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use super::*;

    fn build_fixture_cave() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".granit/templates")).unwrap();
        std::fs::create_dir_all(root.join("projects")).unwrap();
        std::fs::create_dir_all(root.join("empty-folder")).unwrap();
        std::fs::create_dir_all(root.join(".git/objects")).unwrap();
        std::fs::write(root.join("note.md"), "# A note\n").unwrap();
        std::fs::write(root.join("projects/plan.md"), "# Plan\n").unwrap();
        std::fs::write(root.join("projects/image.png"), b"\x89PNG fake").unwrap();
        std::fs::write(root.join(".granit/config.yml"), "theme: default\n").unwrap();
        std::fs::write(root.join(".granit/templates/daily.md"), "# {{date}}\n").unwrap();
        std::fs::write(root.join(".granit/backup.key"), "SECRET").unwrap();
        std::fs::write(root.join(".granit/embeddings.bin"), b"\0\0cache").unwrap();
        std::fs::write(root.join(".git/objects/abc"), b"git blob").unwrap();
        dir
    }

    fn archive_paths(archive: &[u8]) -> BTreeSet<PathBuf> {
        let decoder = zstd::Decoder::new(archive).unwrap();
        let mut tar = tar::Archive::new(decoder);
        tar.entries()
            .unwrap()
            .map(|entry| entry.unwrap().path().unwrap().into_owned())
            .collect()
    }

    fn pack(root: &Path) -> Vec<u8> {
        pack_cave(root, Vec::new()).unwrap()
    }

    /// A cave of one large file of random bytes, `a.bin`, which zstd
    /// cannot shrink, and a note after it, `z.md`.
    fn cave_with_a_large_file() -> tempfile::TempDir {
        use rand::RngCore;
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0u8; 4 * 1024 * 1024];
        rand::rng().fill_bytes(&mut bytes);
        std::fs::write(dir.path().join("a.bin"), bytes).unwrap();
        std::fs::write(dir.path().join("z.md"), "# Last\n").unwrap();
        dir
    }

    /// Once this much of the archive has been written, `a.bin` of
    /// [`cave_with_a_large_file`] is being read: the cave has been listed and
    /// `z.md` is not open yet.
    const WHILE_READING: usize = 64 * 1024;

    #[test]
    fn a_file_that_vanishes_while_the_cave_is_packed_is_left_out() {
        let cave = cave_with_a_large_file();
        let last = cave.path().join("z.md");
        let out = WriteHook::new(|written| {
            if written >= WHILE_READING {
                let _ = std::fs::remove_file(&last);
            }
        });
        let archive = pack_cave(cave.path(), out).unwrap().bytes;
        assert!(!last.exists());
        assert_eq!(
            archive_paths(&archive),
            BTreeSet::from([PathBuf::from("a.bin")])
        );
        // The file that was packed is whole.
        let restore = tempfile::tempdir().unwrap();
        unpack_cave(&archive, restore.path()).unwrap();
        assert_eq!(
            std::fs::read(restore.path().join("a.bin")).unwrap(),
            std::fs::read(cave.path().join("a.bin")).unwrap()
        );
    }

    #[test]
    fn a_file_that_grows_while_it_is_packed_fails_with_its_name() {
        let cave = cave_with_a_large_file();
        let big = cave.path().join("a.bin");
        let mut grown = false;
        let out = WriteHook::new(|written| {
            if written >= WHILE_READING && !grown {
                grown = true;
                let mut file = std::fs::OpenOptions::new().append(true).open(&big).unwrap();
                file.write_all(b"more").unwrap();
            }
        });
        let err = pack_cave(cave.path(), out).err().unwrap();
        assert!(
            matches!(&err, BackupError::ChangedDuringBackup(path) if path == Path::new("a.bin")),
            "{err:?}"
        );
        assert!(err.to_string().contains("a.bin"), "{err}");
    }

    #[test]
    fn a_file_that_shrinks_while_it_is_packed_fails_with_its_name() {
        let cave = cave_with_a_large_file();
        let big = cave.path().join("a.bin");
        let mut cut = false;
        let out = WriteHook::new(|written| {
            if written >= WHILE_READING && !cut {
                cut = true;
                std::fs::OpenOptions::new()
                    .write(true)
                    .open(&big)
                    .unwrap()
                    .set_len(1024)
                    .unwrap();
            }
        });
        let err = pack_cave(cave.path(), out).err().unwrap();
        assert!(
            matches!(&err, BackupError::ChangedDuringBackup(path) if path == Path::new("a.bin")),
            "{err:?}"
        );
    }

    #[test]
    fn an_empty_cave_packs_into_an_empty_archive() {
        let cave = tempfile::tempdir().unwrap();
        assert!(archive_paths(&pack(cave.path())).is_empty());
    }

    #[test]
    fn packs_notes_config_and_empty_dirs_but_not_secrets() {
        let cave = build_fixture_cave();
        let archive = pack(cave.path());
        let paths = archive_paths(&archive);

        for expected in [
            "note.md",
            "projects/plan.md",
            "projects/image.png",
            ".granit/config.yml",
            ".granit/templates/daily.md",
            "empty-folder",
        ] {
            assert!(
                paths.contains(Path::new(expected)),
                "missing {expected} in {paths:?}"
            );
        }
        for excluded in [".granit/backup.key", ".granit/embeddings.bin"] {
            assert!(!paths.contains(Path::new(excluded)), "{excluded} leaked");
        }
        assert!(
            !paths.iter().any(|p| p.starts_with(".git")),
            ".git leaked into the archive"
        );
    }

    #[test]
    fn archived_contents_round_trip() {
        let cave = build_fixture_cave();
        let archive = pack(cave.path());

        let restore = tempfile::tempdir().unwrap();
        let decoder = zstd::Decoder::new(&archive[..]).unwrap();
        tar::Archive::new(decoder).unpack(restore.path()).unwrap();

        assert_eq!(
            std::fs::read_to_string(restore.path().join("projects/plan.md")).unwrap(),
            "# Plan\n"
        );
        assert_eq!(
            std::fs::read_to_string(restore.path().join(".granit/config.yml")).unwrap(),
            "theme: default\n"
        );
        assert!(restore.path().join("empty-folder").is_dir());
        assert!(!restore.path().join(".granit/backup.key").exists());
    }

    #[test]
    fn packing_is_deterministic() {
        let cave = build_fixture_cave();
        let first = pack(cave.path());
        let second = pack(cave.path());
        // tar headers embed mtimes, which are stable here; ordering is what
        // this guards.
        assert_eq!(first, second);
    }
}
