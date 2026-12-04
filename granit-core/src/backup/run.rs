//! The backup and restore flows a host runs, as [`CoreState`] methods.
//!
//! A host takes an [`OperationTicket`] from [`CoreState::backup_guard`]
//! (backups and restores never overlap: a backup snapshotting a
//! half-restored cave, or a restore swapping directories mid-pack, would
//! corrupt either result), then runs [`CoreState::backup_now`] or
//! [`CoreState::restore_backup`] on a tokio runtime with a progress
//! callback, and reports the outcome its own way (GPUI entity updates in the
//! app). Opening a restored cave is the host's open-cave path, so
//! `restore_backup` returns the cave to open instead of opening it.
//!
//! Credentials are the open cave's `backup` config, or an explicit
//! [`BackupConfig`] for a disaster restore with no cave open (never saved).
//! The passphrase is only passed through to key derivation: it is never
//! stored and never logged.
//!
//! Neither direction holds the archive in memory. A backup packs,
//! compresses and encrypts the cave in one pass into a temporary file of
//! ciphertext in a folder the host names (`super::sealed`), reported as
//! [`BackupStage::Packing`]. Only a whole archive within the server's limit
//! is announced, with its size and SHA-256 ([`BackupStage::Uploading`]),
//! and the file is then streamed as the upload's body. A restore streams
//! the download into a temporary file in the same folder and checks its
//! size and SHA-256 against the snapshot's record
//! ([`RestoreStage::Downloading`]), opens it with the cached key or the
//! passphrase, which checks the key against the first chunk
//! ([`RestoreStage::Decrypting`]), then decrypts, decompresses and unpacks
//! the rest in one pass into a staging folder and moves the result into
//! place (`super::fetched`, `super::restore`; [`RestoreStage::Unpacking`]).
//!
//! The backend is reached through the [`BackupApi`] trait, so the tests run
//! the same flows against an in-memory fake.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use granit_api::{BackupInfo, CreateBackupRequest};
use granit_types::{BackupConfig, BackupStage, RestoreStage, RestoreTarget, Secret};
use uuid::Uuid;

use super::client::{BackupApi, BackupApiClient};
use super::crypto::CachedKey;
use super::fetched::ArchiveDownload;
use super::restore::StagedRestore;
use super::sealed::SealedArchive;
use super::{granit_dir, restore, spool, BackupError};
use crate::CoreState;

/// Keeps backups and restores from overlapping. One lives in [`CoreState`].
#[derive(Default)]
pub struct OperationGuard(Arc<AtomicBool>);

impl OperationGuard {
    /// Claim the guard for one backup or restore, which runs while the
    /// ticket lives. Fails with [`BackupError::AlreadyRunning`] while
    /// another ticket is out.
    pub fn start(&self) -> Result<OperationTicket, BackupError> {
        if self.0.swap(true, Ordering::SeqCst) {
            return Err(BackupError::AlreadyRunning);
        }
        Ok(OperationTicket(self.0.clone()))
    }

    /// Whether a backup or restore is running.
    pub fn is_running(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Proof that the [`OperationGuard`] is held; releases it when dropped.
#[must_use = "the guard is released as soon as the ticket is dropped"]
pub struct OperationTicket(Arc<AtomicBool>);

impl Drop for OperationTicket {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// What to restore, where, and with what. Its `Debug` shows neither the
/// passphrase nor the API key: both are [`Secret`]s.
#[derive(Debug, Clone)]
pub struct RestoreRequest {
    /// The snapshot.
    pub id: Uuid,
    pub target: RestoreTarget,
    /// The snapshot's passphrase, when the cave's cached key does not fit
    /// it (always, with no cave open).
    pub passphrase: Option<Secret>,
    /// Credentials for a disaster restore; `None` uses the open cave's.
    pub credentials: Option<BackupConfig>,
}

/// A finished restore.
#[derive(Debug, PartialEq, Eq)]
pub struct Restored {
    /// The restored cave, for the host to open.
    pub cave: PathBuf,
    /// Where an in-place restore kept the previous contents.
    pub pre_restore: Option<PathBuf>,
}

/// A failed restore.
#[derive(Debug)]
pub struct RestoreFailure {
    pub error: BackupError,
    /// The cave the host should open again: an in-place restore closes the
    /// cave before swapping directories, and a failed swap leaves the
    /// original directory intact.
    pub reopen: Option<PathBuf>,
}

impl From<BackupError> for RestoreFailure {
    fn from(error: BackupError) -> Self {
        Self {
            error,
            reopen: None,
        }
    }
}

/// Run blocking work (packing, Argon2, unpacking) off the async runtime.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, BackupError> + Send + 'static,
) -> Result<T, BackupError> {
    tokio::task::spawn_blocking(work).await?
}

/// The name a cave's snapshots carry ([`BackupInfo::cave_name`]): its folder
/// name, as [`CoreState::backup_now`] sends it. Snapshots have no other
/// identity, so two caves with the same folder name are not told apart, and
/// a renamed folder no longer matches its older snapshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupCaveName(String);

impl BackupCaveName {
    /// Whether `snapshot` was taken of a cave with this name. Names compare
    /// exactly, case included.
    pub fn matches(&self, snapshot: &BackupInfo) -> bool {
        self.0 == snapshot.cave_name
    }
}

impl From<&Path> for BackupCaveName {
    /// The last component of the cave's path (trailing separators do not
    /// count), or `cave` for a path that has none.
    fn from(cave_path: &Path) -> Self {
        Self(
            cave_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "cave".to_string()),
        )
    }
}

impl std::fmt::Display for BackupCaveName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Pack, encrypt and upload the cave at `cave_path` through `api`, staging
/// the encrypted archive in `spool` (see [`CoreState::backup_now`]).
///
/// Packing, compressing and encrypting are one pass into a temporary file
/// ([`SealedArchive`]), reported as [`BackupStage::Packing`]; the server is
/// told about the snapshot only once the archive is whole and within its
/// limit, and the upload streams the file.
///
/// A free function rather than a [`CoreState`] method: it needs the cave's
/// path and the backend, not the state, which lets the tests back up a cave
/// that no core has open.
async fn backup_cave<A: BackupApi>(
    api: &A,
    cave_path: &Path,
    spool: Option<PathBuf>,
    progress: impl Fn(BackupStage) + Send + Sync,
) -> Result<BackupInfo, BackupError> {
    let granit_dir = granit_dir(cave_path);
    // Check the key before the expensive packing step.
    if !CachedKey::exists(&granit_dir) {
        return Err(BackupError::PassphraseNotSet);
    }

    progress(BackupStage::Packing);
    let root = cave_path.to_path_buf();
    let sealed = blocking(move || {
        let key = CachedKey::load(&granit_dir)?;
        SealedArchive::create(&root, &key, spool.as_deref())
    })
    .await?;

    progress(BackupStage::Uploading);
    let created = api
        .create_backup(&CreateBackupRequest {
            cave_name: BackupCaveName::from(cave_path).to_string(),
            size_bytes: sealed.size(),
            sha256_hex: sealed.sha256_hex().to_string(),
        })
        .await?;
    let size = sealed.size();
    api.upload(
        &created.upload_url,
        &created.upload_headers,
        sealed.into_file(),
        size,
    )
    .await?;
    api.complete_backup(created.backup.id).await
}

impl CoreState {
    /// The guard every backup and restore holds while it runs.
    pub fn backup_guard(&self) -> &OperationGuard {
        &self.backup_guard
    }

    /// The backend credentials to use: an explicit override (disaster
    /// restore with no cave open) or the open cave's config.
    fn backup_credentials(
        &self,
        credentials: Option<BackupConfig>,
    ) -> Result<BackupConfig, BackupError> {
        let config = match credentials {
            Some(given) => given,
            None => self.lock_config().backup.clone(),
        };
        if !config.is_configured() {
            return Err(BackupError::NotConfigured);
        }
        Ok(config)
    }

    /// The name the open cave's snapshots carry, to tell them from other
    /// caves' snapshots on the same backend; `None` with no cave open.
    pub fn backup_cave_name(&self) -> Option<BackupCaveName> {
        self.active_cave_path()
            .map(|path| BackupCaveName::from(path.as_path()))
    }

    /// Whether the open cave has a cached backup key (a passphrase is set).
    pub fn has_backup_key(&self) -> bool {
        self.active_cave_path()
            .is_some_and(|path| CachedKey::exists(&granit_dir(&path)))
    }

    /// Derive the open cave's backup key from `passphrase` and cache it in
    /// `.granit/backup.key`, replacing an earlier one (older snapshots keep
    /// restoring with their own passphrase). Argon2id is deliberately slow;
    /// it runs on a blocking thread.
    pub async fn set_backup_passphrase(&self, passphrase: Secret) -> Result<(), BackupError> {
        let granit_dir = granit_dir(&self.active_cave_path().ok_or(BackupError::NoCave)?);
        blocking(move || CachedKey::from_passphrase(passphrase.expose())?.save(&granit_dir)).await
    }

    /// Every snapshot on the backend, with the open cave's credentials or
    /// the given ones (disaster restore).
    pub async fn list_backups(
        &self,
        credentials: Option<BackupConfig>,
    ) -> Result<Vec<BackupInfo>, BackupError> {
        let config = self.backup_credentials(credentials)?;
        BackupApiClient::try_from(&config)?.list_backups().await
    }

    /// Delete one snapshot (object and record) with the open cave's
    /// credentials. Pending snapshots may be deleted too: that is how
    /// abandoned uploads are cleaned up.
    pub async fn delete_backup(&self, id: Uuid) -> Result<(), BackupError> {
        let config = self.backup_credentials(None)?;
        BackupApiClient::try_from(&config)?.delete_backup(id).await
    }

    /// Take a snapshot of the open cave and upload it, with its saved
    /// credentials and cached key.
    ///
    /// The encrypted archive is staged in a nameless temporary file in
    /// `spool`, a disk-backed folder outside the cave (the app's cache
    /// folder), created if missing. `None`, or a folder that cannot be
    /// created, uses the system temp folder, which may be in memory.
    pub async fn backup_now(
        &self,
        _ticket: &OperationTicket,
        spool: Option<PathBuf>,
        progress: impl Fn(BackupStage) + Send + Sync,
    ) -> Result<BackupInfo, BackupError> {
        let cave_path = self.active_cave_path().ok_or(BackupError::NoCave)?;
        let config = self.backup_credentials(None)?;
        let client = BackupApiClient::try_from(&config)?;
        backup_cave(&client, &cave_path, spool, progress).await
    }

    /// Download, verify, decrypt and unpack one snapshot, into a new
    /// directory or over the open cave. The host then opens
    /// [`Restored::cave`].
    ///
    /// The cave's cached key decrypts silently when it fits the archive;
    /// otherwise the passphrase is needed ([`BackupError::PassphraseRequired`]
    /// without one, so the host can ask for it). An in-place restore unpacks
    /// and authenticates the whole archive beside the cave while it stays
    /// open, and only then closes the cave (and resets the agent) and swaps
    /// directories, so a bad archive closes nothing. Edits saved while the
    /// archive unpacks stay in the old cave, which becomes the pre-restore
    /// copy; the cave's backup key is carried over after it closes, so a
    /// passphrase changed meanwhile comes along.
    ///
    /// The encrypted archive is downloaded into a nameless temporary file
    /// in `spool`, as [`Self::backup_now`] stages its archive. The target
    /// only changes once the whole archive has been decrypted and unpacked
    /// beside it.
    pub async fn restore_backup(
        &self,
        _ticket: &OperationTicket,
        request: RestoreRequest,
        spool: Option<PathBuf>,
        progress: impl Fn(RestoreStage) + Send + Sync,
    ) -> Result<Restored, RestoreFailure> {
        let config = self.backup_credentials(request.credentials)?;
        let client = BackupApiClient::try_from(&config)?;
        self.restore_through(
            &client,
            request.id,
            request.target,
            request.passphrase,
            spool,
            progress,
        )
        .await
    }

    /// [`Self::restore_backup`] through `api`.
    async fn restore_through<A: BackupApi>(
        &self,
        api: &A,
        id: Uuid,
        target: RestoreTarget,
        passphrase: Option<Secret>,
        spool: Option<PathBuf>,
        progress: impl Fn(RestoreStage) + Send + Sync,
    ) -> Result<Restored, RestoreFailure> {
        // The in-place target needs an open cave before any work starts.
        let cave_path = self.active_cave_path();
        if matches!(target, RestoreTarget::CurrentCave) && cave_path.is_none() {
            return Err(BackupError::NoCave.into());
        }

        progress(RestoreStage::Downloading);
        // The download endpoint validates existence and state (404/409); the
        // list provides the recorded size and digest to verify the bytes
        // against.
        let download = api.download_backup(id).await?;
        let record = api
            .list_backups()
            .await?
            .into_iter()
            .find(|backup| backup.id == id)
            .ok_or(BackupError::SnapshotNotFound)?;
        let mut file = blocking(move || ArchiveDownload::create(&record, spool.as_deref())).await?;
        api.download(&download.download_url, &mut file)
            .await
            .map_err(spool::out_of_space)?;
        let fetched = file.finish().await?;

        progress(RestoreStage::Decrypting);
        let cached_key = cave_path
            .as_deref()
            .map(granit_dir)
            .filter(|dir| CachedKey::exists(dir));
        let opened = blocking(move || {
            let cached = cached_key.map(|dir| CachedKey::load(&dir)).transpose()?;
            fetched.open(cached.as_ref(), passphrase.as_ref().map(Secret::expose))
        })
        .await?;

        progress(RestoreStage::Unpacking);
        match target {
            RestoreTarget::NewDirectory { path } => {
                let target_dir = PathBuf::from(path);
                let unpack_to = target_dir.clone();
                blocking(move || restore::restore_to_new_dir(opened, &unpack_to)).await?;
                Ok(Restored {
                    cave: target_dir,
                    pre_restore: None,
                })
            }
            RestoreTarget::CurrentCave => {
                // Checked before the download too, so that it fails early.
                let cave_path = cave_path.ok_or(BackupError::NoCave)?;
                // Unpacked whole and authenticated beside the cave, which
                // stays open: a bad archive or a full disk fails here, with
                // nothing closed.
                let stage_root = cave_path.clone();
                let staged = blocking(move || restore::stage_in_place(opened, &stage_root)).await?;
                self.swap_in(staged, cave_path).await
            }
        }
    }

    /// Close the open cave and swap the staged restore in for it. Only a
    /// failure of the swap itself leaves the cave closed, and asks the host
    /// to reopen it ([`RestoreFailure::reopen`]).
    async fn swap_in(
        &self,
        staged: StagedRestore,
        cave_path: PathBuf,
    ) -> Result<Restored, RestoreFailure> {
        // The host may have opened another cave meanwhile: never close (or
        // replace) a cave other than the one the restore was asked for.
        let closed = {
            let mut open = self.lock_cave();
            let asked_for = open.as_ref().map(|cave| cave.path()) == Some(cave_path.as_path());
            if asked_for {
                *open = None;
            }
            asked_for
        };
        if !closed {
            blocking(move || {
                staged.discard();
                Ok(())
            })
            .await?;
            return Err(BackupError::CaveChanged.into());
        }
        // The closed cave's staged agent edits go with it.
        self.pending_edits().clear();
        self.reset_agent();
        match blocking(move || staged.swap()).await {
            Ok(pre_restore) => {
                log::info!("pre-restore cave kept at {}", pre_restore.display());
                Ok(Restored {
                    cave: cave_path,
                    pre_restore: Some(pre_restore),
                })
            }
            Err(error) => Err(RestoreFailure {
                error,
                reopen: Some(cave_path),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::ffi::OsString;
    use std::fs::File;
    use std::io::{Read, Seek, Write};

    use chrono::Utc;
    use granit_api::{BackupState, CreateBackupResponse, DownloadBackupResponse};
    use granit_types::AppConfig;
    use parking_lot::Mutex;
    use sha2::{Digest, Sha256};
    use tokio::io::{AsyncWrite, AsyncWriteExt};

    use super::*;
    use crate::backup::archive::pack_cave;
    use crate::backup::crypto;
    use crate::cave::Cave;

    const PASSPHRASE: &str = "correct horse battery";

    fn secret(value: &str) -> Secret {
        Secret::from(value.to_string())
    }

    /// An in-memory backend: records and the uploaded objects by URL.
    #[derive(Default)]
    struct FakeApi {
        records: Mutex<Vec<BackupInfo>>,
        objects: Mutex<BTreeMap<String, Vec<u8>>>,
        /// Runs once when an archive is downloaded (the host acting
        /// meanwhile).
        on_download: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    }

    fn object_url(id: Uuid) -> String {
        format!("fake://objects/{id}")
    }

    impl BackupApi for FakeApi {
        async fn create_backup(
            &self,
            request: &CreateBackupRequest,
        ) -> Result<CreateBackupResponse, BackupError> {
            let mut records = self.records.lock();
            let backup = BackupInfo {
                id: Uuid::from_u128(records.len() as u128 + 1),
                cave_name: request.cave_name.clone(),
                size_bytes: request.size_bytes,
                sha256_hex: request.sha256_hex.clone(),
                state: BackupState::Pending,
                created_at: Utc::now(),
                completed_at: None,
            };
            records.push(backup.clone());
            Ok(CreateBackupResponse {
                upload_url: object_url(backup.id),
                upload_headers: BTreeMap::new(),
                upload_expires_at: Utc::now(),
                backup,
            })
        }

        async fn upload(
            &self,
            signed_url: &str,
            _headers: &BTreeMap<String, String>,
            archive: File,
            len: u64,
        ) -> Result<(), BackupError> {
            let mut body = Vec::new();
            archive.take(len).read_to_end(&mut body)?;
            assert_eq!(body.len() as u64, len, "the file holds the whole archive");
            self.objects.lock().insert(signed_url.to_string(), body);
            Ok(())
        }

        async fn complete_backup(&self, id: Uuid) -> Result<BackupInfo, BackupError> {
            let mut records = self.records.lock();
            let record = records
                .iter_mut()
                .find(|record| record.id == id)
                .ok_or(BackupError::SnapshotNotFound)?;
            let uploaded = self.objects.lock().get(&object_url(id)).cloned();
            match uploaded {
                Some(bytes) if hex::encode(Sha256::digest(&bytes)) == record.sha256_hex => {
                    record.state = BackupState::Complete;
                    record.completed_at = Some(Utc::now());
                    Ok(record.clone())
                }
                _ => Err(BackupError::Api {
                    status: 409,
                    message: "upload does not match".into(),
                }),
            }
        }

        async fn list_backups(&self) -> Result<Vec<BackupInfo>, BackupError> {
            Ok(self.records.lock().iter().rev().cloned().collect())
        }

        async fn delete_backup(&self, id: Uuid) -> Result<(), BackupError> {
            self.records.lock().retain(|record| record.id != id);
            self.objects.lock().remove(&object_url(id));
            Ok(())
        }

        async fn download_backup(&self, id: Uuid) -> Result<DownloadBackupResponse, BackupError> {
            let records = self.records.lock();
            match records.iter().find(|record| record.id == id) {
                Some(record) if record.state == BackupState::Complete => {
                    Ok(DownloadBackupResponse {
                        download_url: object_url(id),
                        download_expires_at: Utc::now(),
                    })
                }
                Some(_) => Err(BackupError::Api {
                    status: 409,
                    message: "pending".into(),
                }),
                None => Err(BackupError::Api {
                    status: 404,
                    message: "not found".into(),
                }),
            }
        }

        async fn download<W: AsyncWrite + Unpin + Send>(
            &self,
            signed_url: &str,
            out: &mut W,
        ) -> Result<(), BackupError> {
            let hook = self.on_download.lock().take();
            if let Some(hook) = hook {
                hook();
            }
            let body = self
                .objects
                .lock()
                .get(signed_url)
                .cloned()
                .ok_or(BackupError::Api {
                    status: 404,
                    message: "no object".into(),
                })?;
            // In pieces, as a response body arrives.
            for piece in body.chunks(16 * 1024) {
                out.write_all(piece).await?;
            }
            out.flush().await?;
            Ok(())
        }
    }

    /// Change the stored archive of snapshot `id` with `tamper`; with
    /// `rerecord`, also its record's size and digest, as a backend that was
    /// tampered with would.
    fn tamper_with(api: &FakeApi, id: Uuid, rerecord: bool, tamper: impl FnOnce(&mut Vec<u8>)) {
        let mut objects = api.objects.lock();
        let object = objects.get_mut(&object_url(id)).unwrap();
        tamper(object);
        if rerecord {
            let mut records = api.records.lock();
            let record = records.iter_mut().find(|record| record.id == id).unwrap();
            record.size_bytes = object.len() as u64;
            record.sha256_hex = hex::encode(Sha256::digest(&object));
        }
    }

    /// A cave with one note and a cached key, open in a fresh core.
    fn open_cave(parent: &Path, name: &str, body: &str) -> (PathBuf, CoreState) {
        let root = parent.join(name);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("note.md"), body).unwrap();
        crypto::write_fast_key_file(&granit_dir(&root), PASSPHRASE);
        let state = CoreState::new(AppConfig::default());
        state.set_cave(Some(Cave::open(root.clone()).unwrap()));
        (root, state)
    }

    fn stages<T: Copy + Send>() -> (Arc<Mutex<Vec<T>>>, impl Fn(T) + Send + Sync) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let record = {
            let seen = seen.clone();
            move |stage| seen.lock().push(stage)
        };
        (seen, record)
    }

    /// `len` random bytes, which zstd cannot shrink.
    fn noise(len: usize) -> Vec<u8> {
        use rand::RngCore;
        let mut bytes = vec![0u8; len];
        rand::rng().fill_bytes(&mut bytes);
        bytes
    }

    /// The names in `dir`, sorted.
    fn names_in(dir: &Path) -> Vec<OsString> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn the_guard_admits_one_operation_at_a_time() {
        let state = CoreState::new(AppConfig::default());
        let ticket = state.backup_guard().start().unwrap();
        assert!(state.backup_guard().is_running());
        assert!(matches!(
            state.backup_guard().start(),
            Err(BackupError::AlreadyRunning)
        ));
        drop(ticket);
        assert!(!state.backup_guard().is_running());
        let _again = state.backup_guard().start().unwrap();
    }

    #[tokio::test]
    async fn blocking_work_that_panics_fails_as_a_task_error() {
        let result = blocking(|| -> Result<(), BackupError> { panic!("boom") }).await;
        assert!(matches!(result, Err(BackupError::Task(_))), "{result:?}");
    }

    #[tokio::test]
    async fn a_backup_restores_into_a_new_folder() {
        let parent = tempfile::tempdir().unwrap();
        let (root, state) = open_cave(parent.path(), "my-cave", "# Kept\n");
        let api = FakeApi::default();

        let (seen, progress) = stages();
        let info = backup_cave(&api, &root, None, progress).await.unwrap();
        assert_eq!(info.cave_name, "my-cave");
        assert_eq!(info.state, BackupState::Complete);
        assert_eq!(
            *seen.lock(),
            vec![BackupStage::Packing, BackupStage::Uploading]
        );

        // The cached key fits, so no passphrase is needed.
        let target = parent.path().join("restored");
        let (seen, progress) = stages();
        let restored = state
            .restore_through(
                &api,
                info.id,
                RestoreTarget::NewDirectory {
                    path: target.display().to_string(),
                },
                None,
                None,
                progress,
            )
            .await
            .unwrap();
        assert_eq!(
            restored,
            Restored {
                cave: target.clone(),
                pre_restore: None
            }
        );
        assert_eq!(
            *seen.lock(),
            vec![
                RestoreStage::Downloading,
                RestoreStage::Decrypting,
                RestoreStage::Unpacking
            ]
        );
        assert_eq!(
            std::fs::read_to_string(target.join("note.md")).unwrap(),
            "# Kept\n"
        );
        assert!(
            !target.join(".granit/backup.key").exists(),
            "the key never travels in an archive"
        );
        assert_eq!(state.active_cave_path(), Some(root), "the cave stays open");
    }

    #[tokio::test]
    async fn a_cave_of_many_chunks_restores_byte_for_byte() {
        use rand::RngCore;
        let parent = tempfile::tempdir().unwrap();
        let (root, state) = open_cave(parent.path(), "large", "# Large\n");
        // Noise does not compress, so the archive spans dozens of chunks.
        let mut image = vec![0u8; 2 * 1024 * 1024 + 123];
        rand::rng().fill_bytes(&mut image);
        std::fs::create_dir_all(root.join("attachments")).unwrap();
        std::fs::write(root.join("attachments/photo.png"), &image).unwrap();
        let api = FakeApi::default();

        let spool = parent.path().join("cache").join("backup");
        let info = backup_cave(&api, &root, Some(spool.clone()), |_| {})
            .await
            .unwrap();
        assert!(info.size_bytes > 2 * 1024 * 1024, "{}", info.size_bytes);
        assert_eq!(
            std::fs::read_dir(&spool).unwrap().count(),
            0,
            "the spool folder was made and nothing is left in it"
        );

        let target = parent.path().join("restored");
        state
            .restore_through(
                &api,
                info.id,
                into_new_folder(&target),
                None,
                Some(spool.clone()),
                |_| {},
            )
            .await
            .unwrap();
        assert_eq!(
            std::fs::read(target.join("attachments/photo.png")).unwrap(),
            image
        );
        assert_eq!(
            std::fs::read_to_string(target.join("note.md")).unwrap(),
            "# Large\n"
        );
        assert_eq!(std::fs::read_dir(&spool).unwrap().count(), 0);
        assert_eq!(
            names_in(&target),
            [".granit", "attachments", "note.md"].map(OsString::from),
            "no staging folder is left in the restored cave"
        );
    }

    #[tokio::test]
    async fn a_cave_of_many_chunks_restores_in_place_byte_for_byte() {
        let parent = tempfile::tempdir().unwrap();
        let (root, state) = open_cave(parent.path(), "large", "# Large\n");
        let image = noise(2 * 1024 * 1024 + 123);
        std::fs::create_dir_all(root.join("attachments")).unwrap();
        std::fs::write(root.join("attachments/photo.png"), &image).unwrap();
        let api = FakeApi::default();
        let spool = parent.path().join("spool");
        let info = backup_cave(&api, &root, Some(spool.clone()), |_| {})
            .await
            .unwrap();
        std::fs::write(root.join("attachments/photo.png"), b"overwritten").unwrap();
        std::fs::write(root.join("note.md"), "# Edited\n").unwrap();

        let restored = state
            .restore_through(
                &api,
                info.id,
                RestoreTarget::CurrentCave,
                None,
                Some(spool.clone()),
                |_| {},
            )
            .await
            .unwrap();
        assert_eq!(
            std::fs::read(root.join("attachments/photo.png")).unwrap(),
            image
        );
        assert_eq!(
            std::fs::read_to_string(root.join("note.md")).unwrap(),
            "# Large\n"
        );
        let pre_restore = restored.pre_restore.unwrap();
        assert_eq!(
            std::fs::read_to_string(pre_restore.join("note.md")).unwrap(),
            "# Edited\n"
        );
        assert_eq!(std::fs::read_dir(&spool).unwrap().count(), 0);
        let mut siblings = names_in(parent.path());
        siblings.retain(|name| name != "spool");
        assert_eq!(
            siblings,
            vec![
                OsString::from("large"),
                pre_restore.file_name().unwrap().to_os_string()
            ],
            "no staging folder is left beside the cave"
        );
    }

    #[tokio::test]
    async fn a_cave_holding_only_excluded_files_still_backs_up() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("bare");
        // Only the key file, which never goes into an archive.
        crypto::write_fast_key_file(&granit_dir(&root), PASSPHRASE);
        let api = FakeApi::default();
        let info = backup_cave(&api, &root, None, |_| {}).await.unwrap();
        assert_eq!(info.state, BackupState::Complete);

        let state = CoreState::new(AppConfig::default());
        let target = parent.path().join("restored");
        state
            .restore_through(
                &api,
                info.id,
                into_new_folder(&target),
                Some(secret(PASSPHRASE)),
                None,
                |_| {},
            )
            .await
            .unwrap();
        // The `.granit` folder itself is archived, without the key.
        let restored: Vec<_> = std::fs::read_dir(target.join(".granit")).unwrap().collect();
        assert!(restored.is_empty(), "{restored:?}");
    }

    /// A snapshot on a fake backend, and a fresh core with no cave open (so
    /// no cached key) to restore it with.
    async fn snapshot_on_a_fresh_machine(parent: &Path) -> (FakeApi, Uuid, CoreState) {
        let (root, _) = open_cave(parent, "lost", "# Lost\n");
        let api = FakeApi::default();
        let info = backup_cave(&api, &root, None, |_| {}).await.unwrap();
        (api, info.id, CoreState::new(AppConfig::default()))
    }

    fn into_new_folder(path: &Path) -> RestoreTarget {
        RestoreTarget::NewDirectory {
            path: path.display().to_string(),
        }
    }

    #[tokio::test]
    async fn a_restore_with_no_cave_open_asks_for_the_passphrase() {
        let parent = tempfile::tempdir().unwrap();
        let (api, id, state) = snapshot_on_a_fresh_machine(parent.path()).await;
        let found = parent.path().join("found");
        let failure = state
            .restore_through(&api, id, into_new_folder(&found), None, None, |_| {})
            .await
            .unwrap_err();
        assert!(matches!(failure.error, BackupError::PassphraseRequired));
        assert_eq!(failure.reopen, None);
        assert!(!found.exists(), "nothing was written to the target");
    }

    #[tokio::test]
    async fn a_restore_with_the_wrong_passphrase_fails_to_decrypt() {
        let parent = tempfile::tempdir().unwrap();
        let (api, id, state) = snapshot_on_a_fresh_machine(parent.path()).await;
        let found = parent.path().join("found");
        let failure = state
            .restore_through(
                &api,
                id,
                into_new_folder(&found),
                Some(secret("not the passphrase")),
                None,
                |_| {},
            )
            .await
            .unwrap_err();
        assert!(matches!(failure.error, BackupError::Decrypt));
        assert!(!found.exists(), "nothing was written to the target");
    }

    #[tokio::test]
    async fn a_restore_with_no_cave_open_succeeds_with_the_passphrase() {
        let parent = tempfile::tempdir().unwrap();
        let (api, id, state) = snapshot_on_a_fresh_machine(parent.path()).await;
        let target = parent.path().join("found");
        let restored = state
            .restore_through(
                &api,
                id,
                into_new_folder(&target),
                Some(secret(PASSPHRASE)),
                None,
                |_| {},
            )
            .await
            .unwrap();
        assert_eq!(restored.cave, target);
        assert_eq!(
            std::fs::read_to_string(target.join("note.md")).unwrap(),
            "# Lost\n"
        );
    }

    #[tokio::test]
    async fn an_in_place_restore_closes_the_cave_and_keeps_the_old_contents() {
        let parent = tempfile::tempdir().unwrap();
        let (root, state) = open_cave(parent.path(), "cave", "# Snapshot\n");
        let api = FakeApi::default();
        let info = backup_cave(&api, &root, None, |_| {}).await.unwrap();
        std::fs::write(root.join("note.md"), "# Edited later\n").unwrap();
        let generation = state.agent_generation();

        let restored = state
            .restore_through(
                &api,
                info.id,
                RestoreTarget::CurrentCave,
                None,
                None,
                |_| {},
            )
            .await
            .unwrap();

        assert_eq!(restored.cave, root);
        assert_eq!(state.active_cave_path(), None, "the host reopens it");
        assert_eq!(state.agent_generation(), generation + 1);
        assert_eq!(
            std::fs::read_to_string(root.join("note.md")).unwrap(),
            "# Snapshot\n"
        );
        assert!(
            root.join(".granit/backup.key").is_file(),
            "key carried over"
        );
        let pre_restore = restored.pre_restore.expect("an in-place restore");
        assert_eq!(
            std::fs::read_to_string(pre_restore.join("note.md")).unwrap(),
            "# Edited later\n"
        );
    }

    #[tokio::test]
    async fn a_failed_swap_asks_the_host_to_reopen_the_cave() {
        let parent = tempfile::tempdir().unwrap();
        let (root, state) = open_cave(parent.path(), "cave", "# Original\n");
        let archive = pack_cave(&root, Vec::new()).unwrap();
        let container = crypto::fast_key(PASSPHRASE).encrypt(&archive).unwrap();
        let opened = crate::backup::fetched::opened(&container, &crypto::fast_key(PASSPHRASE));
        let staged = restore::stage_in_place(opened, &root).unwrap();
        // Something in the way of the folder the cave would be kept in.
        std::fs::create_dir(staged.pre_restore()).unwrap();

        let failure = state.swap_in(staged, root.clone()).await.unwrap_err();

        assert!(matches!(failure.error, BackupError::StagingExists(_)));
        assert_eq!(failure.reopen, Some(root.clone()));
        assert_eq!(state.active_cave_path(), None, "closed for the swap");
        assert_eq!(
            std::fs::read_to_string(root.join("note.md")).unwrap(),
            "# Original\n"
        );
        assert!(
            !names_in(parent.path())
                .iter()
                .any(|name| name.to_string_lossy().contains("restore-tmp")),
            "no staging folder is left"
        );
    }

    #[tokio::test]
    async fn an_archive_that_does_not_unpack_fails_with_the_cave_still_open() {
        let parent = tempfile::tempdir().unwrap();
        let (root, state) = open_cave(parent.path(), "cave", "# Original\n");
        let generation = state.agent_generation();
        // A snapshot that decrypts but is not an archive.
        let api = FakeApi::default();
        let container = crypto::fast_key(PASSPHRASE)
            .encrypt(b"not a zstd stream")
            .unwrap();
        let created = api
            .create_backup(&CreateBackupRequest {
                cave_name: "cave".into(),
                size_bytes: container.len() as u64,
                sha256_hex: hex::encode(Sha256::digest(&container)),
            })
            .await
            .unwrap();
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&container).unwrap();
        file.rewind().unwrap();
        api.upload(
            &created.upload_url,
            &BTreeMap::new(),
            file,
            container.len() as u64,
        )
        .await
        .unwrap();
        api.complete_backup(created.backup.id).await.unwrap();

        let failure = state
            .restore_through(
                &api,
                created.backup.id,
                RestoreTarget::CurrentCave,
                None,
                None,
                |_| {},
            )
            .await
            .unwrap_err();

        assert_eq!(failure.reopen, None, "never closed");
        assert_eq!(state.active_cave_path(), Some(root.clone()));
        assert_eq!(state.agent_generation(), generation, "the agent was kept");
        assert_eq!(
            std::fs::read_to_string(root.join("note.md")).unwrap(),
            "# Original\n"
        );
        assert_eq!(names_in(parent.path()), [OsString::from("cave")]);
    }

    #[tokio::test]
    async fn an_in_place_restore_leaves_a_cave_opened_meanwhile_alone() {
        let parent = tempfile::tempdir().unwrap();
        let (root, state) = open_cave(parent.path(), "first", "# First\n");
        let api = FakeApi::default();
        let info = backup_cave(&api, &root, None, |_| {}).await.unwrap();
        std::fs::write(root.join("note.md"), "# First, edited\n").unwrap();

        // While the snapshot downloads, the user opens another cave.
        let state = Arc::new(state);
        let other = parent.path().join("second");
        std::fs::create_dir_all(&other).unwrap();
        *api.on_download.lock() = Some(Box::new({
            let state = state.clone();
            let other = other.clone();
            move || state.set_cave(Some(Cave::open(other).unwrap()))
        }));

        let failure = state
            .restore_through(
                &api,
                info.id,
                RestoreTarget::CurrentCave,
                None,
                None,
                |_| {},
            )
            .await
            .unwrap_err();

        assert!(matches!(failure.error, BackupError::CaveChanged));
        assert_eq!(failure.reopen, None, "nothing to reopen");
        assert_eq!(state.active_cave_path(), Some(other), "still open");
        assert_eq!(
            std::fs::read_to_string(root.join("note.md")).unwrap(),
            "# First, edited\n",
            "the first cave was not replaced"
        );
        assert_eq!(
            names_in(parent.path()),
            ["first", "second"].map(OsString::from),
            "the staged restore was removed"
        );
    }

    #[tokio::test]
    async fn an_in_place_restore_needs_an_open_cave() {
        let state = CoreState::new(AppConfig::default());
        let failure = state
            .restore_through(
                &FakeApi::default(),
                Uuid::nil(),
                RestoreTarget::CurrentCave,
                None,
                None,
                |_| {},
            )
            .await
            .unwrap_err();
        assert!(matches!(failure.error, BackupError::NoCave));
    }

    #[tokio::test]
    async fn a_restore_into_a_non_empty_folder_is_refused() {
        let parent = tempfile::tempdir().unwrap();
        let (root, state) = open_cave(parent.path(), "cave", "# A\n");
        let api = FakeApi::default();
        let info = backup_cave(&api, &root, None, |_| {}).await.unwrap();
        let busy = parent.path().join("busy");
        std::fs::create_dir(&busy).unwrap();
        std::fs::write(busy.join("keep.txt"), "keep").unwrap();

        let failure = state
            .restore_through(&api, info.id, into_new_folder(&busy), None, None, |_| {})
            .await
            .unwrap_err();
        assert!(matches!(failure.error, BackupError::TargetNotEmpty));
        assert_eq!(state.active_cave_path(), Some(root));
    }

    /// A cave of many chunks, open, backed up to a fake backend whose
    /// archive `tamper` then changes (with its record, given `rerecord`).
    async fn tampered_snapshot(
        parent: &Path,
        rerecord: bool,
        tamper: impl FnOnce(&mut Vec<u8>),
    ) -> (PathBuf, CoreState, FakeApi, Uuid) {
        let (root, state) = open_cave(parent, "cave", "# Snapshot\n");
        std::fs::write(root.join("photo.png"), noise(512 * 1024)).unwrap();
        let api = FakeApi::default();
        let info = backup_cave(&api, &root, None, |_| {}).await.unwrap();
        std::fs::write(root.join("note.md"), "# Kept\n").unwrap();
        tamper_with(&api, info.id, rerecord, tamper);
        (root, state, api, info.id)
    }

    /// Drop the last chunk of an archive, cutting it at a chunk boundary.
    fn drop_the_last_chunk(archive: &mut Vec<u8>) {
        let body = archive.len() - crypto::HEADER_LEN;
        let chunks = body.div_ceil(crypto::SEALED_CHUNK_LEN);
        archive.truncate(crypto::HEADER_LEN + (chunks - 1) * crypto::SEALED_CHUNK_LEN);
    }

    /// Flip a bit in a chunk in the middle of an archive.
    fn corrupt_a_middle_chunk(archive: &mut [u8]) {
        let middle = archive.len() / 2;
        archive[middle] ^= 1;
    }

    /// Restore snapshot `id` into a new folder `restored` in `parent`, with
    /// a spool folder there too, and check it fails as `expected` leaving
    /// neither the folder nor anything in the spool folder.
    async fn assert_new_folder_restore_fails(
        parent: &Path,
        state: &CoreState,
        api: &FakeApi,
        id: Uuid,
        expected: fn(&BackupError) -> bool,
    ) {
        let target = parent.join("restored");
        let spool = parent.join("spool");
        let failure = state
            .restore_through(
                api,
                id,
                into_new_folder(&target),
                None,
                Some(spool.clone()),
                |_| {},
            )
            .await
            .unwrap_err();
        assert!(expected(&failure.error), "{:?}", failure.error);
        assert!(!target.exists(), "the new folder is removed again");
        assert_eq!(std::fs::read_dir(&spool).unwrap().count(), 0);
    }

    /// Restore snapshot `id` over the open cave at `root` and check it fails
    /// as `expected` with the cave still open and the agent kept (nothing to
    /// reopen), the cave unchanged, and nothing left beside it or in the
    /// spool folder.
    async fn assert_in_place_restore_fails(
        parent: &Path,
        root: &Path,
        state: &CoreState,
        api: &FakeApi,
        id: Uuid,
        expected: fn(&BackupError) -> bool,
    ) {
        let spool = parent.join("spool");
        let generation = state.agent_generation();
        let failure = state
            .restore_through(
                api,
                id,
                RestoreTarget::CurrentCave,
                None,
                Some(spool.clone()),
                |_| {},
            )
            .await
            .unwrap_err();
        assert!(expected(&failure.error), "{:?}", failure.error);
        assert_eq!(failure.reopen, None, "the cave was never closed");
        assert_eq!(state.active_cave_path().as_deref(), Some(root));
        assert_eq!(state.agent_generation(), generation, "the agent was kept");
        assert_eq!(
            std::fs::read_to_string(root.join("note.md")).unwrap(),
            "# Kept\n"
        );
        assert_eq!(
            names_in(parent),
            [OsString::from("cave"), OsString::from("spool")],
            "no staging folder is left beside the cave"
        );
        assert_eq!(std::fs::read_dir(&spool).unwrap().count(), 0);
    }

    fn is_decrypt(err: &BackupError) -> bool {
        matches!(err, BackupError::Decrypt)
    }

    fn is_checksum_mismatch(err: &BackupError) -> bool {
        matches!(err, BackupError::ChecksumMismatch)
    }

    #[tokio::test]
    async fn a_truncated_archive_restores_no_new_folder() {
        let parent = tempfile::tempdir().unwrap();
        let (_, state, api, id) = tampered_snapshot(parent.path(), true, drop_the_last_chunk).await;
        assert_new_folder_restore_fails(parent.path(), &state, &api, id, is_decrypt).await;
    }

    #[tokio::test]
    async fn a_truncated_archive_leaves_the_cave_in_place() {
        let parent = tempfile::tempdir().unwrap();
        let (root, state, api, id) =
            tampered_snapshot(parent.path(), true, drop_the_last_chunk).await;
        assert_in_place_restore_fails(parent.path(), &root, &state, &api, id, is_decrypt).await;
    }

    #[tokio::test]
    async fn a_corrupt_middle_chunk_restores_no_new_folder() {
        let parent = tempfile::tempdir().unwrap();
        let (_, state, api, id) = tampered_snapshot(parent.path(), true, |archive| {
            corrupt_a_middle_chunk(archive)
        })
        .await;
        assert_new_folder_restore_fails(parent.path(), &state, &api, id, is_decrypt).await;
    }

    #[tokio::test]
    async fn a_corrupt_middle_chunk_leaves_the_cave_in_place() {
        let parent = tempfile::tempdir().unwrap();
        let (root, state, api, id) = tampered_snapshot(parent.path(), true, |archive| {
            corrupt_a_middle_chunk(archive)
        })
        .await;
        assert_in_place_restore_fails(parent.path(), &root, &state, &api, id, is_decrypt).await;
    }

    #[tokio::test]
    async fn an_archive_that_does_not_match_its_digest_restores_no_new_folder() {
        let parent = tempfile::tempdir().unwrap();
        let (_, state, api, id) = tampered_snapshot(parent.path(), false, |archive| {
            corrupt_a_middle_chunk(archive)
        })
        .await;
        assert_new_folder_restore_fails(parent.path(), &state, &api, id, is_checksum_mismatch)
            .await;
    }

    #[tokio::test]
    async fn an_archive_that_does_not_match_its_digest_leaves_the_cave_in_place() {
        let parent = tempfile::tempdir().unwrap();
        let (root, state, api, id) = tampered_snapshot(parent.path(), false, |archive| {
            corrupt_a_middle_chunk(archive)
        })
        .await;
        assert_in_place_restore_fails(parent.path(), &root, &state, &api, id, is_checksum_mismatch)
            .await;
    }

    #[tokio::test]
    async fn an_archive_that_does_not_match_its_digest_never_reaches_the_target() {
        let parent = tempfile::tempdir().unwrap();
        let (_, state, api, id) = tampered_snapshot(parent.path(), false, |archive| {
            corrupt_a_middle_chunk(archive)
        })
        .await;
        let (seen, progress) = stages();
        let target = parent.path().join("restored");
        let failure = state
            .restore_through(&api, id, into_new_folder(&target), None, None, progress)
            .await
            .unwrap_err();
        assert!(is_checksum_mismatch(&failure.error));
        assert_eq!(
            *seen.lock(),
            vec![RestoreStage::Downloading],
            "refused before decrypting"
        );
    }

    #[tokio::test]
    async fn a_backup_without_a_passphrase_is_refused_before_announcing_it() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("bare");
        std::fs::create_dir_all(&root).unwrap();
        let api = FakeApi::default();
        assert!(matches!(
            backup_cave(&api, &root, None, |_| {}).await,
            Err(BackupError::PassphraseNotSet)
        ));
        assert!(api.records.lock().is_empty(), "nothing was announced");
    }

    #[tokio::test]
    async fn a_backup_without_credentials_is_not_configured() {
        let parent = tempfile::tempdir().unwrap();
        let (_, state) = open_cave(parent.path(), "cave", "# A\n");
        let ticket = state.backup_guard().start().unwrap();
        assert!(matches!(
            state.backup_now(&ticket, None, |_| {}).await,
            Err(BackupError::NotConfigured)
        ));
    }

    #[tokio::test]
    async fn a_backup_with_no_cave_open_is_refused() {
        let state = CoreState::new(AppConfig::default());
        let ticket = state.backup_guard().start().unwrap();
        assert!(matches!(
            state.backup_now(&ticket, None, |_| {}).await,
            Err(BackupError::NoCave)
        ));
    }

    #[test]
    fn a_request_never_shows_its_secrets() {
        let request = RestoreRequest {
            id: Uuid::nil(),
            target: RestoreTarget::CurrentCave,
            passphrase: Some(secret(PASSPHRASE)),
            credentials: Some(BackupConfig {
                backend_url: "http://localhost:8080".into(),
                api_key: secret("grnt_secret"),
            }),
        };
        let shown = format!("{request:?}");
        assert!(!shown.contains(PASSPHRASE), "{shown}");
        assert!(!shown.contains("grnt_secret"), "{shown}");
        assert!(shown.contains("CurrentCave"), "{shown}");
    }

    #[test]
    fn no_credentials_anywhere_is_not_configured() {
        let state = CoreState::new(AppConfig::default());
        assert!(matches!(
            state.backup_credentials(None),
            Err(BackupError::NotConfigured)
        ));
    }

    #[test]
    fn given_credentials_are_used_as_given() {
        let state = CoreState::new(AppConfig::default());
        let given = BackupConfig {
            backend_url: "http://localhost:8080".into(),
            api_key: secret("grnt_given"),
        };
        assert_eq!(
            state.backup_credentials(Some(given.clone())).unwrap(),
            given
        );
    }

    #[test]
    fn without_given_credentials_the_cave_config_is_used() {
        let state = CoreState::new(AppConfig::default());
        state.lock_config().backup = BackupConfig {
            backend_url: "http://localhost:8080".into(),
            api_key: secret("grnt_saved"),
        };
        assert_eq!(
            state.backup_credentials(None).unwrap().api_key,
            secret("grnt_saved")
        );
    }

    /// A listed snapshot of a cave named `cave_name`.
    fn snapshot_named(cave_name: &str) -> BackupInfo {
        BackupInfo {
            id: Uuid::nil(),
            cave_name: cave_name.into(),
            size_bytes: 0,
            sha256_hex: String::new(),
            state: BackupState::Complete,
            created_at: Utc::now(),
            completed_at: None,
        }
    }

    #[tokio::test]
    async fn the_open_cave_matches_its_own_snapshots() {
        let parent = tempfile::tempdir().unwrap();
        let (root, state) = open_cave(parent.path(), "notes", "# A\n");
        let api = FakeApi::default();
        let info = backup_cave(&api, &root, None, |_| {}).await.unwrap();
        let name = state.backup_cave_name().unwrap();
        assert!(name.matches(&info));
        assert_eq!(name.to_string(), "notes");
    }

    #[test]
    fn another_caves_snapshot_does_not_match() {
        let parent = tempfile::tempdir().unwrap();
        let (_, state) = open_cave(parent.path(), "notes", "# A\n");
        let name = state.backup_cave_name().unwrap();
        assert!(!name.matches(&snapshot_named("work")));
    }

    #[test]
    fn a_name_that_differs_only_in_case_does_not_match() {
        let name = BackupCaveName::from(Path::new("/home/me/Notes"));
        assert!(!name.matches(&snapshot_named("notes")));
        assert!(name.matches(&snapshot_named("Notes")));
    }

    #[test]
    fn trailing_separators_do_not_change_the_name() {
        let name = BackupCaveName::from(Path::new("/home/me/notes//"));
        assert!(name.matches(&snapshot_named("notes")));
    }

    #[test]
    fn a_snapshot_with_an_empty_cave_name_matches_no_cave() {
        let name = BackupCaveName::from(Path::new("/home/me/notes"));
        assert!(!name.matches(&snapshot_named("")));
        assert!(!BackupCaveName::from(Path::new("/")).matches(&snapshot_named("")));
    }

    #[test]
    fn with_no_cave_open_there_is_no_cave_name() {
        let state = CoreState::new(AppConfig::default());
        assert_eq!(state.backup_cave_name(), None);
    }

    /// A core with an empty cave open, which has no cached key.
    fn core_with_a_keyless_cave(parent: &Path) -> CoreState {
        let root = parent.join("cave");
        std::fs::create_dir_all(root.join(".granit")).unwrap();
        let state = CoreState::new(AppConfig::default());
        state.set_cave(Some(Cave::open(root).unwrap()));
        state
    }

    #[tokio::test]
    async fn setting_a_passphrase_needs_an_open_cave() {
        let state = CoreState::new(AppConfig::default());
        assert!(matches!(
            state.set_backup_passphrase(secret(PASSPHRASE)).await,
            Err(BackupError::NoCave)
        ));
    }

    #[tokio::test]
    async fn a_short_passphrase_caches_no_key() {
        let parent = tempfile::tempdir().unwrap();
        let state = core_with_a_keyless_cave(parent.path());
        assert!(matches!(
            state.set_backup_passphrase(secret("short")).await,
            Err(BackupError::WeakPassphrase)
        ));
        assert!(!state.has_backup_key());
    }

    #[tokio::test]
    async fn setting_a_passphrase_caches_a_key_for_the_open_cave() {
        let parent = tempfile::tempdir().unwrap();
        let state = core_with_a_keyless_cave(parent.path());
        assert!(!state.has_backup_key());
        state
            .set_backup_passphrase(secret(PASSPHRASE))
            .await
            .unwrap();
        assert!(state.has_backup_key());
    }
}
