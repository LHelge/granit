//! The encrypted archive of a cave in a temporary file, which a backup
//! uploads.
//!
//! The server needs the archive's size and SHA-256 before the upload
//! starts, so the archive is written whole before any of it is sent.
//! [`SealedArchive::create`] packs the cave (`archive`) through the
//! encryptor (`crypto`) into the file in one pass, counting and hashing the
//! ciphertext as it is written, so memory holds the compressor's window and
//! one chunk whatever the size of the cave.
//!
//! The temporary file holds ciphertext only and lives in a spool folder the
//! host names (the app's cache folder, created if missing), never in the
//! cave, where the next backup would pack it and anything syncing the cave
//! would copy it. The host's folder is on disk; the system temp folder,
//! the fallback when the host names none or the folder cannot be created,
//! is a RAM-backed tmpfs on many Linux systems, which would put the whole
//! archive back in memory. The file has no name: it is created already
//! unlinked (on Windows, deleted when closed) and, on Unix, readable by its
//! owner only. It is gone once its last handle closes: when the upload is
//! done, when the backup fails or is dropped, and when the app quits
//! mid-way.
//!
//! An archive over [`MAX_ARCHIVE_BYTES`] is refused with its size, before
//! the server is told about it. Past the limit, the rest of the ciphertext
//! is still counted, to report the size, but no longer written, so a cave
//! far over the limit does not fill the temporary folder.

use std::fs::File;
use std::io::{self, Seek, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::archive;
use super::crypto::{CachedKey, EncryptingWriter};
use super::BackupError;

/// One gibibyte.
pub(crate) const GIB: u64 = 1024 * 1024 * 1024;

/// The largest archive the backup server takes (`MAX_BACKUP_BYTES` in
/// `backend/src/routes/backups.rs`).
pub(crate) const MAX_ARCHIVE_BYTES: u64 = GIB;

/// A cave's encrypted archive, whole in an unnamed temporary file, with the
/// size and SHA-256 the server is told before the upload.
pub(crate) struct SealedArchive {
    /// Positioned at its start.
    file: File,
    size: u64,
    sha256_hex: String,
}

impl SealedArchive {
    /// Pack and encrypt the cave at `cave_root` with `key` into a temporary
    /// file in `spool` (created if missing, else the system temp folder).
    /// Blocking: run it off the async runtime.
    pub(crate) fn create(
        cave_root: &Path,
        key: &CachedKey,
        spool: Option<&Path>,
    ) -> Result<Self, BackupError> {
        Self::create_within(cave_root, key, spool, MAX_ARCHIVE_BYTES)
    }

    /// [`Self::create`], refusing an archive over `limit` bytes.
    fn create_within(
        cave_root: &Path,
        key: &CachedKey,
        spool: Option<&Path>,
        limit: u64,
    ) -> Result<Self, BackupError> {
        let file = private_temp_file(&spool_dir(spool)).map_err(|err| out_of_space(err.into()))?;
        let (mut file, size, sha256_hex) = seal_into(cave_root, key, file, limit)?;
        file.rewind()?;
        Ok(Self {
            file,
            size,
            sha256_hex,
        })
    }

    /// The archive's length in bytes.
    pub(crate) fn size(&self) -> u64 {
        self.size
    }

    /// The archive's SHA-256, as lowercase hex.
    pub(crate) fn sha256_hex(&self) -> &str {
        &self.sha256_hex
    }

    /// The file, positioned at the start of the archive, to upload. The
    /// archive is gone once the file is closed.
    pub(crate) fn into_file(self) -> File {
        self.file
    }
}

/// The folder the temporary file goes in: `spool`, created if missing, or
/// the system temp folder when there is none or it cannot be created.
fn spool_dir(spool: Option<&Path>) -> PathBuf {
    match spool {
        Some(dir) => match std::fs::create_dir_all(dir) {
            Ok(()) => dir.to_path_buf(),
            Err(err) => {
                log::warn!(
                    "Cannot create the backup spool folder {}, using the temp folder: {err}",
                    dir.display()
                );
                std::env::temp_dir()
            }
        },
        None => std::env::temp_dir(),
    }
}

/// An unnamed file in `dir`, on Unix readable by its owner only before
/// anything is written to it. Linux creates it with the usual mode
/// (`O_TMPFILE`), hence the explicit change.
fn private_temp_file(dir: &Path) -> io::Result<File> {
    let file = tempfile::tempfile_in(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

/// Pack and encrypt the cave into `out`, which gets the archive's first
/// `limit` bytes; hand `out` back with the archive's size and SHA-256.
/// Fails as [`BackupError::TooLarge`] past `limit`, and as
/// [`BackupError::NoTempSpace`] when `out` runs out of space.
fn seal_into<W: Write>(
    cave_root: &Path,
    key: &CachedKey,
    out: W,
    limit: u64,
) -> Result<(W, u64, String), BackupError> {
    let sink = CiphertextSink {
        inner: out,
        hasher: Sha256::new(),
        size: 0,
        limit,
    };
    let sink = EncryptingWriter::new(key, sink)
        .and_then(|writer| archive::pack_cave(cave_root, writer))
        .and_then(EncryptingWriter::finish)
        .map_err(out_of_space)?;
    if sink.size > limit {
        return Err(BackupError::TooLarge { size: sink.size });
    }
    Ok((sink.inner, sink.size, hex::encode(sink.hasher.finalize())))
}

/// A full disk or quota, while the temporary file is written, as the error
/// that says so; every other error as it is. A free function: it maps the
/// result of the whole sealing step, which no type owns.
fn out_of_space(err: BackupError) -> BackupError {
    match &err {
        BackupError::Io(io)
            if matches!(
                io.kind(),
                io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
            ) =>
        {
            BackupError::NoTempSpace
        }
        _ => err,
    }
}

/// Where the ciphertext goes: counted and hashed on its way into `inner`,
/// and, past `limit`, only counted.
struct CiphertextSink<W: Write> {
    inner: W,
    hasher: Sha256,
    size: u64,
    limit: u64,
}

impl<W: Write> Write for CiphertextSink<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let size = self.size + buf.len() as u64;
        if size <= self.limit {
            self.inner.write_all(buf)?;
            self.hasher.update(buf);
        }
        self.size = size;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::io::Read;
    use std::path::PathBuf;

    use super::*;
    use crate::backup::archive::WriteHook;
    use crate::backup::crypto::{fast_key, ParsedContainer, SEALED_CHUNK_LEN};

    const PASSPHRASE: &str = "correct horse battery";

    /// A cave of `random` bytes of noise in `a.bin`, which zstd cannot
    /// shrink, and a note after it, `z.md`.
    fn cave_with_noise(random: usize) -> tempfile::TempDir {
        use rand::RngCore;
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0u8; random];
        rand::rng().fill_bytes(&mut bytes);
        std::fs::write(dir.path().join("a.bin"), bytes).unwrap();
        std::fs::write(dir.path().join("z.md"), "# The last note\n").unwrap();
        dir
    }

    /// The paths in an encrypted archive made with the [`fast_key`].
    fn archive_paths(container: &[u8]) -> BTreeSet<PathBuf> {
        let mut packed = Vec::new();
        ParsedContainer::read(container)
            .unwrap()
            .open_with_key(&fast_key(PASSPHRASE))
            .unwrap()
            .read_to_end(&mut packed)
            .unwrap();
        tar::Archive::new(zstd::Decoder::new(packed.as_slice()).unwrap())
            .entries()
            .unwrap()
            .map(|entry| entry.unwrap().path().unwrap().into_owned())
            .collect()
    }

    /// The cave at `cave` sealed with the [`fast_key`] into a spool folder
    /// of the test's own.
    fn sealed(cave: &Path) -> SealedArchive {
        let spool = tempfile::tempdir().unwrap();
        SealedArchive::create(cave, &fast_key(PASSPHRASE), Some(spool.path())).unwrap()
    }

    #[test]
    fn a_missing_spool_folder_is_created_and_left_empty() {
        let cave = cave_with_noise(1024);
        let parent = tempfile::tempdir().unwrap();
        let spool = parent.path().join("cache").join("backup");
        let archive =
            SealedArchive::create(cave.path(), &fast_key(PASSPHRASE), Some(&spool)).unwrap();
        assert!(spool.is_dir());
        assert!(archive.size() > 0);
        assert_eq!(
            std::fs::read_dir(&spool).unwrap().count(),
            0,
            "the archive's file has no name in the folder"
        );
    }

    #[test]
    fn a_spool_folder_that_cannot_be_created_falls_back_to_the_temp_folder() {
        let cave = cave_with_noise(1024);
        let parent = tempfile::tempdir().unwrap();
        let blocker = parent.path().join("not-a-folder");
        std::fs::write(&blocker, "a file").unwrap();
        let spool = blocker.join("backup");
        assert_eq!(spool_dir(Some(&spool)), std::env::temp_dir());
        let archive =
            SealedArchive::create(cave.path(), &fast_key(PASSPHRASE), Some(&spool)).unwrap();
        assert!(archive.size() > 0);
    }

    #[test]
    fn without_a_spool_folder_the_temp_folder_is_used() {
        assert_eq!(spool_dir(None), std::env::temp_dir());
    }

    #[test]
    fn the_archive_reaches_its_file_while_the_cave_is_still_being_read() {
        let cave = cave_with_noise(4 * 1024 * 1024);
        let last = cave.path().join("z.md");
        // Delete the last note as soon as the first chunk has arrived: if
        // the archive were built whole before any of it was written, the
        // note would be in it.
        let out = WriteHook::new(|written| {
            if written > SEALED_CHUNK_LEN {
                let _ = std::fs::remove_file(&last);
            }
        });
        let (out, size, _) = seal_into(cave.path(), &fast_key(PASSPHRASE), out, GIB).unwrap();

        assert_eq!(out.bytes.len() as u64, size);
        assert!(size > 4 * 1024 * 1024);
        assert!(
            out.largest_write <= SEALED_CHUNK_LEN,
            "a write of {} bytes: the archive accumulated somewhere",
            out.largest_write
        );
        assert_eq!(
            archive_paths(&out.bytes),
            BTreeSet::from([PathBuf::from("a.bin")]),
            "the note was read after ciphertext had been written"
        );
    }

    #[test]
    fn the_file_holds_the_ciphertext_its_size_and_digest_describe() {
        let cave = cave_with_noise(3 * 64 * 1024);
        let archive = sealed(cave.path());
        let size = archive.size();
        let digest = archive.sha256_hex().to_string();

        let mut bytes = Vec::new();
        archive.into_file().read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes.len() as u64, size);
        assert_eq!(hex::encode(Sha256::digest(&bytes)), digest);
        assert_eq!(&bytes[..4], b"GRNT", "an encrypted container");
        assert_eq!(
            archive_paths(&bytes),
            BTreeSet::from([PathBuf::from("a.bin"), PathBuf::from("z.md")])
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_temporary_file_is_private_and_has_no_name() {
        use std::os::unix::fs::MetadataExt;
        let cave = cave_with_noise(1024);
        let file = sealed(cave.path()).into_file();
        let meta = file.metadata().unwrap();
        assert_eq!(meta.mode() & 0o777, 0o600);
        assert_eq!(meta.nlink(), 0, "no folder holds it: closing it removes it");
    }

    #[test]
    fn an_archive_over_the_limit_is_refused_with_its_size() {
        let cave = cave_with_noise(256 * 1024);
        let key = fast_key(PASSPHRASE);
        let whole = sealed(cave.path()).size();

        let spool = tempfile::tempdir().unwrap();
        let err = SealedArchive::create_within(cave.path(), &key, Some(spool.path()), whole - 1)
            .err()
            .unwrap();
        assert!(
            matches!(err, BackupError::TooLarge { size } if size == whole),
            "{err:?}"
        );
        let message = err.to_string();
        assert!(message.contains("too large to back up"), "{message}");
        assert!(message.contains("GiB"), "{message}");
    }

    #[test]
    fn past_the_limit_nothing_more_is_written() {
        let mut sink = CiphertextSink {
            inner: Vec::new(),
            hasher: Sha256::new(),
            size: 0,
            limit: 10,
        };
        sink.write_all(b"0123456789").unwrap();
        sink.write_all(b"overflow").unwrap();
        assert_eq!(sink.inner, b"0123456789");
        assert_eq!(sink.size, 18);
    }

    #[test]
    fn the_size_of_a_refused_archive_reads_in_gib() {
        let err = BackupError::TooLarge {
            size: 3 * GIB + GIB / 2,
        };
        assert_eq!(
            err.to_string(),
            "The cave is too large to back up: its encrypted archive is 3.50 GiB, \
             and the backup server takes at most 1 GiB"
        );
    }

    /// Takes the container's header, then reports a full disk.
    #[derive(Default)]
    struct FullDisk {
        written: usize,
    }

    impl Write for FullDisk {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.written > 0 {
                return Err(io::ErrorKind::StorageFull.into());
            }
            self.written += buf.len();
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_full_temporary_folder_fails_naming_the_space_problem() {
        let cave = cave_with_noise(256 * 1024);
        let err = seal_into(cave.path(), &fast_key(PASSPHRASE), FullDisk::default(), GIB)
            .err()
            .unwrap();
        assert!(matches!(err, BackupError::NoTempSpace), "{err:?}");
        assert!(err.to_string().contains("free space"), "{err}");
    }

    #[test]
    fn an_empty_cave_seals_into_an_archive_with_no_entries() {
        let cave = tempfile::tempdir().unwrap();
        let archive = sealed(cave.path());
        assert!(archive.size() > 0);
        let mut bytes = Vec::new();
        archive.into_file().read_to_end(&mut bytes).unwrap();
        assert!(archive_paths(&bytes).is_empty());
    }
}
