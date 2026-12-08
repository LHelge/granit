//! The encrypted archives, as files in the data directory, and the signed
//! URLs the desktop app uploads them to and downloads them from.
//!
//! Each archive is `<DATA_DIR>/archives/<backup id>.grnt`. An upload is
//! streamed into a fresh file in `<DATA_DIR>/tmp/` while it is hashed, never
//! held in memory, and is linked into `archives/` only once its size and
//! SHA-256 equal the announced ones. The link is a hard link, which fails
//! when the archive already exists, so an archive is written once and never
//! replaced, even by two uploads racing. The temporary file is removed on
//! every way out: a mismatch, a write error (a full disk), a dropped request.
//! Whatever a crash left in `tmp/` is removed when the server starts.
//!
//! The desktop app sends no API key with the archive itself, so a URL carries
//! its own credential: an HMAC-SHA-256, under a key kept in
//! `<DATA_DIR>/signing.key`, over the HTTP method, the backup id and the
//! expiry. A URL is therefore good for one method on one backup for
//! [`URL_TTL`]; the size and digest it must match are the catalog's. The key
//! is generated on first start, so URLs survive a restart. A URL's signature
//! is a credential: neither it nor the key is ever logged or put in an error.
//! Checking a signature yields an [`UploadGrant`] or a [`DownloadGrant`], the
//! only values that reach an archive.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::body::Body;
use chrono::{DateTime, SubsecRound, Utc};
use hmac::{Hmac, KeyInit, Mac};
use http_body_util::BodyExt;
use rand::Rng;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::config::{DataDir, PublicOrigin};

/// How long upload and download URLs stay valid.
pub const URL_TTL: Duration = Duration::from_secs(15 * 60);

/// Length of the URL-signing key in bytes.
const KEY_LEN: usize = 32;

type HmacSha256 = Hmac<Sha256>;

/// Errors of the archive store and of the signed URLs.
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    /// The signature is missing, malformed or wrong (a tampered URL).
    #[error("the link is not valid")]
    BadSignature,
    #[error("the link has expired")]
    Expired,
    /// The body grew past the announced size.
    #[error("the archive is larger than announced")]
    TooLarge,
    #[error("the archive does not match the announced size and SHA-256")]
    Mismatch,
    #[error("the archive of this backup is already stored")]
    AlreadyStored,
    /// The client stopped sending before the body was complete.
    #[error("the upload was interrupted")]
    Interrupted,
    #[error("the URL-signing key {} is damaged: it must hold {KEY_LEN} bytes; remove it to have a new one generated", path.display())]
    SigningKey { path: PathBuf },
    #[error("archive storage failed: {0}")]
    Io(#[from] std::io::Error),
}

/// A URL the desktop app sends one request to, valid until `expires_at`.
pub struct SignedUrl {
    pub url: String,
    pub expires_at: DateTime<Utc>,
}

/// The credential of a signed URL, as its query string carries it. Missing
/// or malformed fields are a [`StorageError::BadSignature`], not a rejected
/// query, so every bad link is answered the same way; the archive routes
/// extract it so that a query that does not parse at all (a repeated
/// parameter, say) is a `BadSignature` too.
#[derive(Deserialize)]
pub struct UrlSignature {
    #[serde(default)]
    expires: String,
    #[serde(default)]
    signature: String,
}

/// Permission, from a checked signature, to store the archive of one backup.
pub struct UploadGrant {
    id: Uuid,
}

/// Permission, from a checked signature, to read the archive of one backup.
pub struct DownloadGrant {
    id: Uuid,
}

/// A stored archive opened for reading.
pub struct Archive {
    pub file: tokio::fs::File,
    pub size_bytes: u64,
}

/// What a URL lets its holder do; the HTTP method it is signed for.
#[derive(Clone, Copy)]
enum Access {
    Upload,
    Download,
}

impl Access {
    fn method(self) -> &'static str {
        match self {
            Access::Upload => "PUT",
            Access::Download => "GET",
        }
    }
}

/// The URL-signing key. No `Debug` of its value.
struct SigningKey(HmacSha256);

impl std::fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SigningKey([redacted])")
    }
}

impl SigningKey {
    /// Read the key at `path`, or generate one there when there is none,
    /// writing it first in `tmp`.
    async fn load_or_create(path: &Path, tmp: &Path) -> Result<Self, StorageError> {
        let bytes = match tokio::fs::read(path).await {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == ErrorKind::NotFound => Self::create(path, tmp).await?,
            Err(err) => return Err(err.into()),
        };
        if bytes.len() != KEY_LEN {
            return Err(StorageError::SigningKey {
                path: path.to_path_buf(),
            });
        }
        let mac = HmacSha256::new_from_slice(&bytes).map_err(|_| StorageError::SigningKey {
            path: path.to_path_buf(),
        })?;
        Ok(Self(mac))
    }

    /// Write a fresh random key, readable by the server's user only. It is
    /// written whole in `tmp` and then linked to `path`, so a crash never
    /// leaves a short key behind, and an existing key is never replaced: if
    /// one appeared meanwhile, that one is read and used.
    async fn create(path: &Path, tmp: &Path) -> Result<Vec<u8>, StorageError> {
        let mut key = vec![0u8; KEY_LEN];
        rand::rng().fill_bytes(&mut key);
        let temp = TempFile {
            path: tmp.join(format!("{}.key", Uuid::new_v4())),
        };
        let mut options = tokio::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&temp.path).await?;
        file.write_all(&key).await?;
        file.flush().await?;
        file.sync_all().await?;
        drop(file);
        match tokio::fs::hard_link(&temp.path, path).await {
            Ok(()) => {
                tracing::info!("generated a new URL-signing key");
                Ok(key)
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => Ok(tokio::fs::read(path).await?),
            Err(err) => Err(err.into()),
        }
    }

    fn mac(&self, access: Access, id: Uuid, expires: i64) -> HmacSha256 {
        let mut mac = self.0.clone();
        mac.update(format!("{}\n{id}\n{expires}", access.method()).as_bytes());
        mac
    }
}

/// A file in `tmp/` that is removed when this guard drops, so that no way
/// out of an upload, a dropped request included, leaves it behind.
struct TempFile {
    path: PathBuf,
}

impl Drop for TempFile {
    fn drop(&mut self) {
        // Synchronous: `Drop` cannot await, and unlinking one file is quick.
        if let Err(err) = std::fs::remove_file(&self.path) {
            if err.kind() != ErrorKind::NotFound {
                tracing::warn!("cannot remove the temporary upload file: {err}");
            }
        }
    }
}

/// The archives in the data directory.
#[derive(Debug)]
pub struct Storage {
    archives: PathBuf,
    tmp: PathBuf,
    origin: PublicOrigin,
    key: SigningKey,
}

impl Storage {
    /// Open the archive store in `data_dir`, which must exist: create its
    /// `archives/` and `tmp/` directories when missing, empty `tmp/` of what
    /// an earlier run left, and load or generate the signing key. URLs are
    /// built on `origin`.
    pub async fn open(data_dir: &DataDir, origin: PublicOrigin) -> Result<Self, StorageError> {
        let archives = data_dir.archives_path();
        let tmp = data_dir.tmp_path();
        for dir in [&archives, &tmp] {
            match tokio::fs::create_dir(dir).await {
                Err(err) if err.kind() != ErrorKind::AlreadyExists => return Err(err.into()),
                _ => {}
            }
        }
        let mut leftovers = tokio::fs::read_dir(&tmp).await?;
        let mut removed = 0usize;
        while let Some(entry) = leftovers.next_entry().await? {
            if entry.file_type().await?.is_dir() {
                tokio::fs::remove_dir_all(entry.path()).await?;
            } else {
                tokio::fs::remove_file(entry.path()).await?;
            }
            removed += 1;
        }
        if removed > 0 {
            tracing::info!("removed {removed} unfinished upload(s) left from an earlier run");
        }
        let key = SigningKey::load_or_create(&data_dir.signing_key_path(), &tmp).await?;
        Ok(Self {
            archives,
            tmp,
            origin,
            key,
        })
    }

    /// A URL the archive of backup `id` can be PUT to.
    pub fn upload_url(&self, id: Uuid) -> SignedUrl {
        self.signed_url(Access::Upload, id)
    }

    /// A URL the archive of backup `id` can be fetched from with a GET.
    pub fn download_url(&self, id: Uuid) -> SignedUrl {
        self.signed_url(Access::Download, id)
    }

    fn signed_url(&self, access: Access, id: Uuid) -> SignedUrl {
        // Whole seconds, so the expiry handed out is the one that is signed.
        let expires_at = (Utc::now() + URL_TTL).trunc_subsecs(0);
        let expires = expires_at.timestamp();
        let signature = hex::encode(self.key.mac(access, id, expires).finalize().into_bytes());
        SignedUrl {
            url: format!(
                "{}/api/v1/backups/{id}/archive?expires={expires}&signature={signature}",
                self.origin.as_str()
            ),
            expires_at,
        }
    }

    /// Check a URL for uploading the archive of backup `id`.
    pub fn authorize_upload(
        &self,
        id: Uuid,
        signature: &UrlSignature,
    ) -> Result<UploadGrant, StorageError> {
        self.verify(Access::Upload, id, signature)?;
        Ok(UploadGrant { id })
    }

    /// Check a URL for downloading the archive of backup `id`.
    pub fn authorize_download(
        &self,
        id: Uuid,
        signature: &UrlSignature,
    ) -> Result<DownloadGrant, StorageError> {
        self.verify(Access::Download, id, signature)?;
        Ok(DownloadGrant { id })
    }

    /// The signature first, in constant time, then the expiry, so only a
    /// genuine link is ever told it has expired.
    fn verify(&self, access: Access, id: Uuid, given: &UrlSignature) -> Result<(), StorageError> {
        let expires: i64 = given
            .expires
            .parse()
            .map_err(|_| StorageError::BadSignature)?;
        let signature = hex::decode(&given.signature).map_err(|_| StorageError::BadSignature)?;
        self.key
            .mac(access, id, expires)
            .verify_slice(&signature)
            .map_err(|_| StorageError::BadSignature)?;
        if expires < Utc::now().timestamp() {
            return Err(StorageError::Expired);
        }
        Ok(())
    }

    fn archive_path(&self, id: Uuid) -> PathBuf {
        self.archives.join(format!("{id}.grnt"))
    }

    /// Whether the archive of backup `id` is stored.
    pub async fn has_archive(&self, id: Uuid) -> Result<bool, StorageError> {
        Ok(tokio::fs::try_exists(self.archive_path(id)).await?)
    }

    /// Whether the archive of backup `id` is stored with `size_bytes` bytes.
    /// The size is all there is to check: an archive is only ever stored
    /// after its SHA-256 matched, and is never replaced.
    pub async fn holds(&self, id: Uuid, size_bytes: u64) -> Result<bool, StorageError> {
        match tokio::fs::metadata(self.archive_path(id)).await {
            Ok(meta) => Ok(meta.is_file() && meta.len() == size_bytes),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
            Err(err) => Err(err.into()),
        }
    }

    /// Store `body` as the archive of the granted backup, if it is exactly
    /// `size_bytes` long and its SHA-256 is `sha256_hex`. The body is read
    /// frame by frame, so it may arrive in any number of pieces; reading
    /// stops as soon as it grows past `size_bytes`. On any failure nothing
    /// is stored. An archive that is already stored is never replaced
    /// ([`StorageError::AlreadyStored`]).
    pub async fn receive(
        &self,
        grant: UploadGrant,
        size_bytes: u64,
        sha256_hex: &str,
        mut body: Body,
    ) -> Result<(), StorageError> {
        let temp = TempFile {
            path: self.tmp.join(format!("{}.part", Uuid::new_v4())),
        };
        let mut file = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp.path)
            .await?;
        let mut hasher = Sha256::new();
        let mut received: u64 = 0;
        while let Some(frame) = body.frame().await {
            let frame = frame.map_err(|_| StorageError::Interrupted)?;
            // Trailers carry nothing an archive needs.
            let Ok(data) = frame.into_data() else {
                continue;
            };
            received += data.len() as u64;
            if received > size_bytes {
                return Err(StorageError::TooLarge);
            }
            // Hashed inline: a frame is a few KiB, cheaper to hash than to
            // hand to the blocking pool.
            hasher.update(&data);
            file.write_all(&data).await?;
        }
        if received != size_bytes || hex::encode(hasher.finalize()) != sha256_hex {
            return Err(StorageError::Mismatch);
        }
        file.flush().await?;
        file.sync_all().await?;
        drop(file);
        match tokio::fs::hard_link(&temp.path, self.archive_path(grant.id)).await {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => Err(StorageError::AlreadyStored),
            Err(err) => Err(err.into()),
        }
    }

    /// Open the archive of the granted backup, or `None` when it is not
    /// stored.
    pub async fn open_archive(
        &self,
        grant: DownloadGrant,
    ) -> Result<Option<Archive>, StorageError> {
        let file = match tokio::fs::File::open(self.archive_path(grant.id)).await {
            Ok(file) => file,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        let size_bytes = file.metadata().await?.len();
        Ok(Some(Archive { file, size_bytes }))
    }

    /// Remove the archive of backup `id`. A missing archive is not an error:
    /// a pending backup whose upload never arrived has none.
    pub async fn delete(&self, id: Uuid) -> Result<(), StorageError> {
        match tokio::fs::remove_file(self.archive_path(id)).await {
            Err(err) if err.kind() != ErrorKind::NotFound => Err(err.into()),
            _ => Ok(()),
        }
    }

    /// An archive store in a fresh temporary data directory, for tests; the
    /// directory goes when the guard drops.
    #[cfg(test)]
    pub async fn open_temp() -> (tempfile::TempDir, Self) {
        let dir = tempfile::tempdir().unwrap();
        let storage = Self::open(
            &DataDir::from(dir.path().to_path_buf()),
            "https://backup.example.test".parse().unwrap(),
        )
        .await
        .unwrap();
        (dir, storage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &[u8] = b"encrypted test archive";

    fn digest(bytes: &[u8]) -> String {
        hex::encode(Sha256::digest(bytes))
    }

    /// The credential of a signed URL, as the router would extract it.
    fn signature_of(url: &str) -> UrlSignature {
        let mut signature = UrlSignature {
            expires: String::new(),
            signature: String::new(),
        };
        for (name, value) in url::Url::parse(url).unwrap().query_pairs() {
            match name.as_ref() {
                "expires" => signature.expires = value.into_owned(),
                "signature" => signature.signature = value.into_owned(),
                _ => {}
            }
        }
        signature
    }

    fn upload_grant(storage: &Storage, id: Uuid) -> UploadGrant {
        let url = storage.upload_url(id);
        storage
            .authorize_upload(id, &signature_of(&url.url))
            .unwrap()
    }

    fn tmp_entries(dir: &tempfile::TempDir) -> usize {
        std::fs::read_dir(dir.path().join("tmp")).unwrap().count()
    }

    #[tokio::test]
    async fn urls_are_built_on_the_public_origin() {
        let (_dir, storage) = Storage::open_temp().await;
        let id = Uuid::new_v4();
        let url = storage.upload_url(id);
        assert!(url.url.starts_with(&format!(
            "https://backup.example.test/api/v1/backups/{id}/archive?expires="
        )));
        assert!(url.expires_at > Utc::now() + URL_TTL - chrono::Duration::seconds(5));
        assert!(url.expires_at <= Utc::now() + URL_TTL);
    }

    #[tokio::test]
    async fn an_upload_url_is_accepted_for_its_backup() {
        let (_dir, storage) = Storage::open_temp().await;
        let id = Uuid::new_v4();
        let url = storage.upload_url(id);
        assert!(storage
            .authorize_upload(id, &signature_of(&url.url))
            .is_ok());
    }

    #[tokio::test]
    async fn an_upload_url_does_not_download() {
        let (_dir, storage) = Storage::open_temp().await;
        let id = Uuid::new_v4();
        let url = storage.upload_url(id);
        assert!(matches!(
            storage.authorize_download(id, &signature_of(&url.url)),
            Err(StorageError::BadSignature)
        ));
    }

    #[tokio::test]
    async fn a_url_does_not_reach_another_backup() {
        let (_dir, storage) = Storage::open_temp().await;
        let url = storage.download_url(Uuid::new_v4());
        assert!(matches!(
            storage.authorize_download(Uuid::new_v4(), &signature_of(&url.url)),
            Err(StorageError::BadSignature)
        ));
    }

    #[tokio::test]
    async fn a_url_with_a_moved_expiry_is_refused() {
        let (_dir, storage) = Storage::open_temp().await;
        let id = Uuid::new_v4();
        let mut signature = signature_of(&storage.download_url(id).url);
        let expires: i64 = signature.expires.parse().unwrap();
        signature.expires = (expires + 3600).to_string();
        assert!(matches!(
            storage.authorize_download(id, &signature),
            Err(StorageError::BadSignature)
        ));
    }

    #[tokio::test]
    async fn a_url_without_a_signature_is_refused() {
        let (_dir, storage) = Storage::open_temp().await;
        let signature = UrlSignature {
            expires: String::new(),
            signature: String::new(),
        };
        assert!(matches!(
            storage.authorize_download(Uuid::new_v4(), &signature),
            Err(StorageError::BadSignature)
        ));
    }

    #[tokio::test]
    async fn an_expired_url_is_refused() {
        let (_dir, storage) = Storage::open_temp().await;
        let id = Uuid::new_v4();
        let expires = Utc::now().timestamp() - 1;
        let signature = UrlSignature {
            expires: expires.to_string(),
            signature: hex::encode(
                storage
                    .key
                    .mac(Access::Download, id, expires)
                    .finalize()
                    .into_bytes(),
            ),
        };
        assert!(matches!(
            storage.authorize_download(id, &signature),
            Err(StorageError::Expired)
        ));
    }

    #[tokio::test]
    async fn urls_stay_valid_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = DataDir::from(dir.path().to_path_buf());
        let origin: PublicOrigin = "https://backup.example.test".parse().unwrap();
        let id = Uuid::new_v4();
        let url = Storage::open(&data_dir, origin.clone())
            .await
            .unwrap()
            .download_url(id);
        let reopened = Storage::open(&data_dir, origin).await.unwrap();
        assert!(reopened
            .authorize_download(id, &signature_of(&url.url))
            .is_ok());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_signing_key_is_readable_by_its_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, _storage) = Storage::open_temp().await;
        let mode = std::fs::metadata(dir.path().join("signing.key"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[tokio::test]
    async fn a_new_signing_key_leaves_nothing_in_tmp() {
        let (dir, _storage) = Storage::open_temp().await;
        assert_eq!(
            std::fs::read(dir.path().join("signing.key")).unwrap().len(),
            KEY_LEN
        );
        assert_eq!(tmp_entries(&dir), 0);
    }

    #[tokio::test]
    async fn creating_a_key_keeps_one_that_appeared_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("signing.key");
        let existing = [7u8; KEY_LEN];
        std::fs::write(&path, existing).unwrap();
        let key = SigningKey::create(&path, dir.path()).await.unwrap();
        assert_eq!(key, existing);
        assert_eq!(std::fs::read(&path).unwrap(), existing);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn a_damaged_signing_key_stops_the_start() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("signing.key"), b"short").unwrap();
        let result = Storage::open(
            &DataDir::from(dir.path().to_path_buf()),
            "https://backup.example.test".parse().unwrap(),
        )
        .await;
        assert!(matches!(result, Err(StorageError::SigningKey { .. })));
    }

    #[tokio::test]
    async fn leftover_temporary_files_are_removed_at_start() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("tmp")).unwrap();
        std::fs::write(dir.path().join("tmp/crashed.part"), b"half").unwrap();
        Storage::open(
            &DataDir::from(dir.path().to_path_buf()),
            "https://backup.example.test".parse().unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(tmp_entries(&dir), 0);
    }

    #[tokio::test]
    async fn a_matching_body_is_stored() {
        let (dir, storage) = Storage::open_temp().await;
        let id = Uuid::new_v4();
        storage
            .receive(
                upload_grant(&storage, id),
                BODY.len() as u64,
                &digest(BODY),
                Body::from(BODY),
            )
            .await
            .unwrap();
        assert!(storage.holds(id, BODY.len() as u64).await.unwrap());
        assert_eq!(
            std::fs::read(dir.path().join(format!("archives/{id}.grnt"))).unwrap(),
            BODY
        );
        assert_eq!(tmp_entries(&dir), 0);
    }

    #[tokio::test]
    async fn a_body_in_many_pieces_is_stored() {
        let (_dir, storage) = Storage::open_temp().await;
        let id = Uuid::new_v4();
        // Frames of at most 3 bytes.
        let body = Body::from_stream(tokio_util::io::ReaderStream::with_capacity(BODY, 3));
        storage
            .receive(
                upload_grant(&storage, id),
                BODY.len() as u64,
                &digest(BODY),
                body,
            )
            .await
            .unwrap();
        assert!(storage.holds(id, BODY.len() as u64).await.unwrap());
    }

    #[tokio::test]
    async fn a_body_with_other_bytes_is_refused_and_leaves_nothing() {
        let (dir, storage) = Storage::open_temp().await;
        let id = Uuid::new_v4();
        let other = vec![b'x'; BODY.len()];
        let result = storage
            .receive(
                upload_grant(&storage, id),
                BODY.len() as u64,
                &digest(BODY),
                Body::from(other),
            )
            .await;
        assert!(matches!(result, Err(StorageError::Mismatch)));
        assert!(!storage.has_archive(id).await.unwrap());
        assert_eq!(tmp_entries(&dir), 0);
    }

    #[tokio::test]
    async fn a_short_body_is_refused() {
        let (_dir, storage) = Storage::open_temp().await;
        let id = Uuid::new_v4();
        let result = storage
            .receive(
                upload_grant(&storage, id),
                BODY.len() as u64 + 1,
                &digest(BODY),
                Body::from(BODY),
            )
            .await;
        assert!(matches!(result, Err(StorageError::Mismatch)));
        assert!(!storage.has_archive(id).await.unwrap());
    }

    #[tokio::test]
    async fn a_body_longer_than_announced_is_refused_and_leaves_nothing() {
        let (dir, storage) = Storage::open_temp().await;
        let id = Uuid::new_v4();
        let result = storage
            .receive(
                upload_grant(&storage, id),
                BODY.len() as u64 - 1,
                &digest(BODY),
                Body::from(BODY),
            )
            .await;
        assert!(matches!(result, Err(StorageError::TooLarge)));
        assert!(!storage.has_archive(id).await.unwrap());
        assert_eq!(tmp_entries(&dir), 0);
    }

    #[tokio::test]
    async fn a_failing_body_is_an_interrupted_upload_and_leaves_nothing() {
        let (dir, storage) = Storage::open_temp().await;
        let id = Uuid::new_v4();
        // Fails once more than 5 bytes came through.
        let body = Body::new(http_body_util::Limited::new(Body::from(BODY), 5));
        let result = storage
            .receive(
                upload_grant(&storage, id),
                BODY.len() as u64,
                &digest(BODY),
                body,
            )
            .await;
        assert!(matches!(result, Err(StorageError::Interrupted)));
        assert!(!storage.has_archive(id).await.unwrap());
        assert_eq!(tmp_entries(&dir), 0);
    }

    #[tokio::test]
    async fn a_dropped_upload_leaves_nothing() {
        let (dir, storage) = Storage::open_temp().await;
        let storage = std::sync::Arc::new(storage);
        let id = Uuid::new_v4();
        let grant = upload_grant(&storage, id);
        let (mut writer, reader) = tokio::io::duplex(64);
        let body = Body::from_stream(tokio_util::io::ReaderStream::new(reader));
        let task = tokio::spawn({
            let storage = storage.clone();
            async move {
                storage
                    .receive(grant, BODY.len() as u64, &digest(BODY), body)
                    .await
            }
        });
        writer.write_all(&BODY[..5]).await.unwrap();
        // The upload is underway once its temporary file exists.
        while tmp_entries(&dir) == 0 {
            tokio::task::yield_now().await;
        }
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert!(!storage.has_archive(id).await.unwrap());
        assert_eq!(tmp_entries(&dir), 0);
    }

    #[tokio::test]
    async fn a_stored_archive_is_never_replaced() {
        let (dir, storage) = Storage::open_temp().await;
        let id = Uuid::new_v4();
        let size = BODY.len() as u64;
        storage
            .receive(
                upload_grant(&storage, id),
                size,
                &digest(BODY),
                Body::from(BODY),
            )
            .await
            .unwrap();
        let again = storage
            .receive(
                upload_grant(&storage, id),
                size,
                &digest(BODY),
                Body::from(BODY),
            )
            .await;
        assert!(matches!(again, Err(StorageError::AlreadyStored)));
        assert_eq!(tmp_entries(&dir), 0);
    }

    #[tokio::test]
    async fn holds_is_false_for_a_missing_archive() {
        let (_dir, storage) = Storage::open_temp().await;
        assert!(!storage.holds(Uuid::new_v4(), 1).await.unwrap());
    }

    #[tokio::test]
    async fn holds_requires_the_announced_size() {
        let (_dir, storage) = Storage::open_temp().await;
        let id = Uuid::new_v4();
        let size = BODY.len() as u64;
        storage
            .receive(
                upload_grant(&storage, id),
                size,
                &digest(BODY),
                Body::from(BODY),
            )
            .await
            .unwrap();
        assert!(!storage.holds(id, size + 1).await.unwrap());
    }

    #[tokio::test]
    async fn deleting_removes_the_archive_and_a_missing_one_is_fine() {
        let (_dir, storage) = Storage::open_temp().await;
        let id = Uuid::new_v4();
        let size = BODY.len() as u64;
        storage
            .receive(
                upload_grant(&storage, id),
                size,
                &digest(BODY),
                Body::from(BODY),
            )
            .await
            .unwrap();
        storage.delete(id).await.unwrap();
        assert!(!storage.has_archive(id).await.unwrap());
        storage.delete(id).await.unwrap();
    }

    #[tokio::test]
    async fn a_missing_archive_opens_as_none() {
        let (_dir, storage) = Storage::open_temp().await;
        let id = Uuid::new_v4();
        let url = storage.download_url(id);
        let grant = storage
            .authorize_download(id, &signature_of(&url.url))
            .unwrap();
        assert!(storage.open_archive(grant).await.unwrap().is_none());
    }
}
