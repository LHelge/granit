//! The temporary files of ciphertext a backup writes before its upload
//! (`super::sealed`) and a restore downloads into (`super::fetched`).
//!
//! They hold ciphertext only and live in a spool folder the host names (the
//! app's cache folder, created if missing), never in the cave, where the
//! next backup would pack them and anything syncing the cave would copy
//! them. The host's folder is on disk; the system temp folder, the fallback
//! when the host names none or the folder cannot be created, is a RAM-backed
//! tmpfs on many Linux systems, which would put the whole archive back in
//! memory. A file has no name: it is created already unlinked (on Windows,
//! deleted when closed) and, on Unix, readable by its owner only. It is gone
//! once its last handle closes: when the backup or restore is done, when it
//! fails or is dropped, and when the app quits mid-way.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use super::BackupError;

/// A new unnamed, owner-only file in `spool` (created if missing, else the
/// system temp folder). A full disk fails as [`BackupError::NoTempSpace`].
pub(crate) fn temp_file(spool: Option<&Path>) -> Result<File, BackupError> {
    private_temp_file(&spool_dir(spool)).map_err(|err| out_of_space(err.into()))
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

/// A full disk or quota, while a temporary file is written, as the error
/// that says so; every other error as it is. A free function: it maps the
/// result of a whole step (sealing, downloading), which no type owns.
pub(crate) fn out_of_space(err: BackupError) -> BackupError {
    match &err {
        BackupError::Io(io) if is_out_of_space(io) => BackupError::NoTempSpace,
        _ => err,
    }
}

/// Whether `err` says a disk or quota is full.
pub(crate) fn is_out_of_space(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_spool_folder_is_created_and_shows_no_file() {
        let parent = tempfile::tempdir().unwrap();
        let spool = parent.path().join("cache").join("backup");
        let _file = temp_file(Some(&spool)).unwrap();
        assert!(spool.is_dir());
        assert_eq!(
            std::fs::read_dir(&spool).unwrap().count(),
            0,
            "the file has no name in the folder"
        );
    }

    #[test]
    fn a_spool_folder_that_cannot_be_created_falls_back_to_the_temp_folder() {
        let parent = tempfile::tempdir().unwrap();
        let blocker = parent.path().join("not-a-folder");
        std::fs::write(&blocker, "a file").unwrap();
        let spool = blocker.join("backup");
        assert_eq!(spool_dir(Some(&spool)), std::env::temp_dir());
        assert!(temp_file(Some(&spool)).is_ok());
    }

    #[test]
    fn without_a_spool_folder_the_temp_folder_is_used() {
        assert_eq!(spool_dir(None), std::env::temp_dir());
    }

    #[cfg(unix)]
    #[test]
    fn the_temporary_file_is_private_and_has_no_name() {
        use std::os::unix::fs::MetadataExt;
        let spool = tempfile::tempdir().unwrap();
        let meta = temp_file(Some(spool.path())).unwrap().metadata().unwrap();
        assert_eq!(meta.mode() & 0o777, 0o600);
        assert_eq!(meta.nlink(), 0, "no folder holds it: closing it removes it");
    }

    #[test]
    fn a_full_disk_is_named_as_such() {
        let full = BackupError::Io(io::ErrorKind::StorageFull.into());
        assert!(matches!(out_of_space(full), BackupError::NoTempSpace));
        let other = BackupError::Io(io::ErrorKind::PermissionDenied.into());
        assert!(matches!(out_of_space(other), BackupError::Io(_)));
    }
}
