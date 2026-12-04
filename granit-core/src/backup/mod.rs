//! Cave backup: pack the cave into a compressed, encrypted archive and
//! upload it to the self-hosted backup backend (see `backend/`).
//!
//! The encryption key is derived from a user passphrase with Argon2id.
//! Salt and KDF parameters travel unencrypted in every archive header, so
//! restoring on a fresh machine needs only the passphrase and the archive;
//! the derived key is cached in `.granit/backup.key` so routine backups
//! never prompt. The passphrase itself is never stored and never leaves
//! the machine.
//!
//! A host sees only the flows, as [`CoreState`](crate::CoreState) methods
//! (`backup_now`, `restore_backup`, `list_backups`, `delete_backup`,
//! `set_backup_passphrase`, `has_backup_key`, `backup_cave_name`), the
//! [`OperationGuard`] that keeps backups and restores from overlapping, the
//! request and result types, and [`BackupCaveName`], which tells the open
//! cave's snapshots from other caves' on the same backend. Packing
//! (`archive`), encryption (`crypto`), the encrypted archive in a temporary
//! file to upload (`sealed`) or downloaded into one (`fetched`), the
//! temporary files themselves (`spool`), unpacking into place (`restore`),
//! the backend client (`client`) and the flows themselves (`run`) are
//! private steps behind them.

mod archive;
mod client;
mod crypto;
mod fetched;
mod restore;
mod run;
mod sealed;
mod spool;

use std::path::{Path, PathBuf};

pub use granit_api::{BackupInfo, BackupState};
pub use run::{
    BackupCaveName, OperationGuard, OperationTicket, RestoreFailure, RestoreRequest, Restored,
};

/// The cave's own folder, relative to its root.
const GRANIT_DIR: &str = ".granit";

/// The `.granit` folder of the cave at `cave_root`.
fn granit_dir(cave_root: &Path) -> PathBuf {
    cave_root.join(GRANIT_DIR)
}

/// Errors from packing, encrypting, or uploading a backup.
#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("No cave is open")]
    NoCave,
    #[error("Backup is not configured — set the backend URL and API key in settings")]
    NotConfigured,
    #[error("No backup passphrase is set — set one in settings")]
    PassphraseNotSet,
    #[error("The passphrase must be at least {min} characters", min = crypto::MIN_PASSPHRASE_LEN)]
    WeakPassphrase,
    #[error("A backup or restore is already running")]
    AlreadyRunning,
    #[error("This archive needs its passphrase — the cave's cached key does not match")]
    PassphraseRequired,
    #[error("Downloaded archive is corrupted — its checksum does not match the record")]
    ChecksumMismatch,
    #[error("The target folder is not empty")]
    TargetNotEmpty,
    #[error("Snapshot not found on the backend")]
    SnapshotNotFound,
    #[error("Another cave was opened during the restore — nothing was replaced")]
    CaveChanged,
    #[error("Invalid backup key file: {0}")]
    InvalidKeyFile(String),
    #[error("Unsupported backup key derivation parameters")]
    UnsupportedKdfParams,
    #[error("Cannot restore {} in place: it has no parent folder to stage the restore in", .0.display())]
    NoStagingDir(PathBuf),
    #[error("Cannot restore: a folder from an earlier restore is in the way at {}", .0.display())]
    StagingExists(PathBuf),
    #[error("{} changed while the cave was being backed up — try again", .0.display())]
    ChangedDuringBackup(PathBuf),
    #[error(
        "The cave is too large to back up: its encrypted archive is {:.2} GiB, and the backup server takes at most {} GiB",
        *.size as f64 / sealed::GIB as f64,
        sealed::MAX_ARCHIVE_BYTES / sealed::GIB
    )]
    TooLarge { size: u64 },
    #[error("Not enough free space in the temporary folder for the backup archive")]
    NoTempSpace,
    #[error("Not enough free space to unpack the snapshot")]
    NoRestoreSpace,
    #[error("The upload stopped making progress — check the connection to the backup server and try again")]
    UploadStalled,
    #[error("The download stopped making progress — check the connection to the backup server and try again")]
    DownloadStalled,
    #[error("I/O error: {0}")]
    Io(#[source] std::io::Error),
    #[error("The backup task failed: {0}")]
    Task(#[from] tokio::task::JoinError),
    #[error("Encryption failed")]
    Encrypt,
    #[error("Decryption failed — wrong passphrase or corrupted archive")]
    Decrypt,
    #[error("Backend request failed: {0}")]
    Http(#[from] HttpError),
    #[error("Backend error ({status}): {message}")]
    Api { status: u16, message: String },
}

/// An I/O error, or the backup error a backup step raised through
/// `std::io::Read` or `Write` (the encrypting writer and decrypting reader
/// do), unwrapped again, so that a tampered archive read through a reader
/// still reports [`BackupError::Decrypt`].
impl From<std::io::Error> for BackupError {
    fn from(err: std::io::Error) -> Self {
        err.downcast::<BackupError>()
            .unwrap_or_else(BackupError::Io)
    }
}

/// For a backup step behind `std::io::Read` or `Write`; [`From`] the other
/// way unwraps it again. A corrupt archive reads as invalid data.
impl From<BackupError> for std::io::Error {
    fn from(err: BackupError) -> Self {
        match err {
            BackupError::Io(err) => err,
            BackupError::Decrypt => std::io::Error::new(std::io::ErrorKind::InvalidData, err),
            other => std::io::Error::other(other),
        }
    }
}

/// So that `?` works on reqwest's errors: the URL is dropped on the way
/// (see [`HttpError`]).
impl From<reqwest::Error> for BackupError {
    fn from(err: reqwest::Error) -> Self {
        BackupError::Http(err.into())
    }
}

pub use http::HttpError;

/// In a module of its own so that nothing else, in this module or its
/// children, can build an [`HttpError`] around a reqwest error that still
/// holds its URL.
mod http {
    /// A failed request to the backup server, without the request URL:
    /// reqwest's `Display` and `Debug` quote it, and a signed upload or
    /// download URL carries its signature as a credential. Built
    /// only through `From<reqwest::Error>`, which drops the URL.
    #[derive(Debug, thiserror::Error)]
    #[error(transparent)]
    pub struct HttpError(reqwest::Error);

    impl From<reqwest::Error> for HttpError {
        fn from(err: reqwest::Error) -> Self {
            Self(err.without_url())
        }
    }
}

impl serde::Serialize for BackupError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}
