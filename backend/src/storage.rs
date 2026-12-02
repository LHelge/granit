//! Object storage for backup archives, behind S3.
//!
//! [`Storage`] signs the URLs the desktop app uploads to and downloads from,
//! checks that an announced upload arrived intact, and deletes archives. The
//! API speaks the catalog's terms (an object key, a byte size, a lowercase hex
//! SHA-256); converting the digest to the base64 S3 wants, and reading S3's
//! verified checksum back, stay inside this module.
//!
//! An upload URL is bound to the exact ciphertext: its signature covers the
//! length, the SHA-256 and an `If-None-Match: *` write condition, so the store
//! refuses other bytes and never overwrites an archive.

use std::collections::BTreeMap;
use std::time::Duration;

use aws_sdk_s3::config::{BehaviorVersion, Credentials, Region};
use aws_sdk_s3::error::{DisplayErrorContext, SdkError};
use aws_sdk_s3::presigning::{PresigningConfig, PresigningConfigError};
use aws_sdk_s3::types::ChecksumMode;
use base64::Engine;
use chrono::{DateTime, Utc};

use crate::config::S3Config;

/// How long presigned upload and download URLs stay valid.
const PRESIGN_URL_TTL: Duration = Duration::from_secs(15 * 60);

/// Errors of the object store and of the digests handed to it.
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    /// The client's digest is not a lowercase hex SHA-256; a client error.
    #[error("sha256_hex must be 64 lowercase hexadecimal characters")]
    InvalidDigest,
    #[error("cannot sign an object storage URL: {0}")]
    Presigning(#[from] PresigningConfigError),
    /// Its message holds the whole source chain (a transport failure reads
    /// "dispatch failure: … connection refused", not "unhandled error"),
    /// because the server log is the only place this detail goes.
    #[error("object storage request failed: {}", DisplayErrorContext(.0.as_ref()))]
    S3(#[source] Box<aws_sdk_s3::Error>),
}

impl From<aws_sdk_s3::Error> for StorageError {
    fn from(err: aws_sdk_s3::Error) -> Self {
        Self::S3(Box::new(err))
    }
}

impl<E, R> From<SdkError<E, R>> for StorageError
where
    aws_sdk_s3::Error: From<SdkError<E, R>>,
{
    fn from(err: SdkError<E, R>) -> Self {
        aws_sdk_s3::Error::from(err).into()
    }
}

/// A presigned upload: the client PUTs the archive to `url` with exactly
/// these `headers` before `expires_at`, or the store refuses it.
pub struct SignedUpload {
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub expires_at: DateTime<Utc>,
}

/// A presigned download of one archive, valid until `expires_at`.
pub struct SignedDownload {
    pub url: String,
    pub expires_at: DateTime<Utc>,
}

/// What the store reports about an object: its size and the SHA-256 it
/// verified on upload, base64-encoded as S3 returns it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct StoredObject {
    size_bytes: i64,
    checksum_sha256: Option<String>,
}

/// S3 expects base64, while the API and catalog use canonical lowercase hex.
fn checksum_sha256(sha256_hex: &str) -> Result<String, StorageError> {
    if sha256_hex.len() != 64
        || !sha256_hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(StorageError::InvalidDigest);
    }
    let digest = hex::decode(sha256_hex).map_err(|_| StorageError::InvalidDigest)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(digest))
}

/// Object storage access for backup archives.
///
/// Wraps two S3 clients built from the same credentials: `internal` talks to
/// the store directly (docker-internal endpoint) for bucket bootstrap and
/// object verification, while `presign` signs URLs against the public origin
/// so the resulting links are reachable from the desktop app.
pub struct Storage {
    bucket: String,
    inner: StorageInner,
}

enum StorageInner {
    S3 {
        internal: aws_sdk_s3::Client,
        presign: aws_sdk_s3::Client,
    },
    /// Test stand-in: presigns deterministic URLs and reports a configurable
    /// object, so handler tests need no live object store.
    #[cfg(test)]
    Stub {
        object: std::sync::Mutex<Option<StoredObject>>,
    },
}

fn s3_client(cfg: &S3Config, endpoint: &str) -> aws_sdk_s3::Client {
    let credentials = Credentials::new(
        cfg.access_key.clone(),
        cfg.secret_key.clone(),
        None,
        None,
        "granit-server",
    );
    let config = aws_sdk_s3::Config::builder()
        .behavior_version(BehaviorVersion::latest())
        .region(Region::new("us-east-1"))
        .endpoint_url(endpoint)
        .credentials_provider(credentials)
        // RustFS serves buckets path-style, like MinIO.
        .force_path_style(true)
        .build();
    aws_sdk_s3::Client::from_conf(config)
}

impl Storage {
    pub fn new(cfg: &S3Config) -> Self {
        Self {
            bucket: cfg.bucket.clone(),
            inner: StorageInner::S3 {
                internal: s3_client(cfg, &cfg.endpoint),
                presign: s3_client(cfg, &cfg.public_endpoint),
            },
        }
    }

    #[cfg(test)]
    pub fn stub() -> Self {
        Self {
            bucket: "granit-backups".to_string(),
            inner: StorageInner::Stub {
                object: std::sync::Mutex::new(None),
            },
        }
    }

    /// Make the stub report, for any key, an object of `size_bytes` whose
    /// verified SHA-256 is `sha256_hex` (`None`: the store reports none).
    #[cfg(test)]
    pub fn stub_store(&self, size_bytes: i64, sha256_hex: Option<&str>) {
        let stored = StoredObject {
            size_bytes,
            checksum_sha256: sha256_hex.map(|hex| checksum_sha256(hex).unwrap()),
        };
        self.stub_set(Some(stored));
    }

    /// Make the stub report that no object exists.
    #[cfg(test)]
    pub fn stub_clear(&self) {
        self.stub_set(None);
    }

    #[cfg(test)]
    fn stub_set(&self, stored: Option<StoredObject>) {
        if let StorageInner::Stub { object } = &self.inner {
            *object.lock().unwrap() = stored;
        }
    }

    /// Create the bucket if it does not exist yet. Idempotent.
    pub async fn ensure_bucket(&self) -> Result<(), StorageError> {
        match &self.inner {
            StorageInner::S3 { internal, .. } => {
                match internal.create_bucket().bucket(&self.bucket).send().await {
                    Ok(_) => Ok(()),
                    Err(err) => {
                        let service_err = err.into_service_error();
                        if service_err.is_bucket_already_owned_by_you()
                            || service_err.is_bucket_already_exists()
                        {
                            Ok(())
                        } else {
                            Err(aws_sdk_s3::Error::from(service_err).into())
                        }
                    }
                }
            }
            #[cfg(test)]
            StorageInner::Stub { .. } => Ok(()),
        }
    }

    /// Presign a write-once PUT of `key` bound to the exact announced
    /// ciphertext. Refuses a digest that is not lowercase hex SHA-256.
    pub async fn presign_put(
        &self,
        key: &str,
        size_bytes: i64,
        sha256_hex: &str,
    ) -> Result<SignedUpload, StorageError> {
        let checksum = checksum_sha256(sha256_hex)?;
        let expires_at = Utc::now() + PRESIGN_URL_TTL;
        match &self.inner {
            StorageInner::S3 { presign, .. } => {
                let presigning = PresigningConfig::expires_in(PRESIGN_URL_TTL)?;
                let request = presign
                    .put_object()
                    .bucket(&self.bucket)
                    .key(key)
                    .content_length(size_bytes)
                    .checksum_sha256(checksum)
                    .if_none_match("*")
                    .presigned(presigning)
                    .await?;
                Ok(SignedUpload {
                    url: request.uri().to_string(),
                    headers: request
                        .headers()
                        .filter(|(name, _)| !name.eq_ignore_ascii_case("host"))
                        .map(|(name, value)| (name.to_string(), value.to_string()))
                        .collect(),
                    expires_at,
                })
            }
            #[cfg(test)]
            StorageInner::Stub { .. } => Ok(SignedUpload {
                url: format!("http://stub.local/{}/{key}?sig=test", self.bucket),
                headers: BTreeMap::from([
                    ("content-length".into(), size_bytes.to_string()),
                    ("x-amz-checksum-sha256".into(), checksum),
                    ("if-none-match".into(), "*".into()),
                ]),
                expires_at,
            }),
        }
    }

    /// Presign a GET of `key`.
    pub async fn presign_get(&self, key: &str) -> Result<SignedDownload, StorageError> {
        let expires_at = Utc::now() + PRESIGN_URL_TTL;
        match &self.inner {
            StorageInner::S3 { presign, .. } => {
                let presigning = PresigningConfig::expires_in(PRESIGN_URL_TTL)?;
                let request = presign
                    .get_object()
                    .bucket(&self.bucket)
                    .key(key)
                    .presigned(presigning)
                    .await?;
                Ok(SignedDownload {
                    url: request.uri().to_string(),
                    expires_at,
                })
            }
            #[cfg(test)]
            StorageInner::Stub { .. } => Ok(SignedDownload {
                url: format!("http://stub.local/{}/{key}?sig=test", self.bucket),
                expires_at,
            }),
        }
    }

    /// Delete the object at `key`. Deleting a missing object is not an
    /// error — S3 DeleteObject is idempotent, and a dangling row whose
    /// upload never happened must still be removable.
    pub async fn delete_object(&self, key: &str) -> Result<(), StorageError> {
        match &self.inner {
            StorageInner::S3 { internal, .. } => {
                internal
                    .delete_object()
                    .bucket(&self.bucket)
                    .key(key)
                    .send()
                    .await?;
                Ok(())
            }
            #[cfg(test)]
            StorageInner::Stub { .. } => Ok(()),
        }
    }

    /// Whether the store holds an object at `key` of exactly `size_bytes`
    /// whose SHA-256, verified by the store, is `sha256_hex`. A missing
    /// object, or one the store reports no checksum for, is `false`.
    pub async fn holds(
        &self,
        key: &str,
        size_bytes: i64,
        sha256_hex: &str,
    ) -> Result<bool, StorageError> {
        let expected = StoredObject {
            size_bytes,
            checksum_sha256: Some(checksum_sha256(sha256_hex)?),
        };
        Ok(self.head_object(key).await? == Some(expected))
    }

    /// Verified object checksum and size, or `None` if it does not exist.
    async fn head_object(&self, key: &str) -> Result<Option<StoredObject>, StorageError> {
        match &self.inner {
            StorageInner::S3 { internal, .. } => {
                match internal
                    .head_object()
                    .checksum_mode(ChecksumMode::Enabled)
                    .bucket(&self.bucket)
                    .key(key)
                    .send()
                    .await
                {
                    Ok(head) => Ok(head.content_length().map(|len| StoredObject {
                        size_bytes: len.max(0),
                        checksum_sha256: head.checksum_sha256().map(str::to_string),
                    })),
                    Err(err) => {
                        let service_err = err.into_service_error();
                        if service_err.is_not_found() {
                            Ok(None)
                        } else {
                            Err(aws_sdk_s3::Error::from(service_err).into())
                        }
                    }
                }
            }
            #[cfg(test)]
            StorageInner::Stub { object } => Ok(object.lock().unwrap().clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "abababababababababababababababababababababababababababababababab";

    /// Run against a dedicated local RustFS instance; never a production bucket.
    #[tokio::test]
    #[ignore = "requires an isolated S3 server and GRANIT_TEST_S3_ENDPOINT"]
    async fn object_store_enforces_upload_constraints() {
        use sha2::{Digest, Sha256};
        let endpoint = std::env::var("GRANIT_TEST_S3_ENDPOINT").expect("test S3 endpoint");
        let storage = Storage::new(&S3Config {
            endpoint: endpoint.clone(),
            public_endpoint: endpoint,
            bucket: format!("granit-audit-{}", uuid::Uuid::new_v4()),
            access_key: std::env::var("GRANIT_TEST_S3_ACCESS_KEY").expect("test S3 access key"),
            secret_key: std::env::var("GRANIT_TEST_S3_SECRET_KEY").expect("test S3 secret key"),
        });
        storage.ensure_bucket().await.unwrap();
        let body = b"encrypted test archive";
        let sha256_hex = hex::encode(Sha256::digest(body));
        let upload = storage
            .presign_put("snapshot.grnt", body.len() as i64, &sha256_hex)
            .await
            .unwrap();
        let http = reqwest::Client::new();
        let put = |payload: Vec<u8>| {
            let mut request = http.put(&upload.url).body(payload);
            for (name, value) in &upload.headers {
                request = request.header(name, value);
            }
            request
        };
        // A matching length with different bytes must fail before creating an object.
        let bad = put(vec![b'x'; body.len()]).send().await.unwrap();
        assert!(bad.status().is_client_error(), "{}", bad.status());
        assert_eq!(storage.head_object("snapshot.grnt").await.unwrap(), None);
        // Removing the condition invalidates the signature.
        let mut unsigned = http.put(&upload.url).body(body.to_vec());
        for (name, value) in &upload.headers {
            if name != "if-none-match" {
                unsigned = unsigned.header(name, value);
            }
        }
        assert!(unsigned.send().await.unwrap().status().is_client_error());
        let oversized = vec![b'x'; body.len() + 1];
        let oversized_len = oversized.len();
        let wrong_size = put(oversized)
            .header("content-length", oversized_len)
            .send()
            .await
            .unwrap();
        assert!(wrong_size.status().is_client_error());
        let response = put(body.to_vec()).send().await.unwrap();
        assert!(
            response.status().is_success(),
            "{}: {}",
            response.status(),
            response.text().await.unwrap()
        );
        assert!(storage
            .holds("snapshot.grnt", body.len() as i64, &sha256_hex)
            .await
            .unwrap());
        // Even replaying the identical upload must not overwrite the object.
        assert_eq!(
            put(body.to_vec()).send().await.unwrap().status(),
            reqwest::StatusCode::PRECONDITION_FAILED
        );
        storage.delete_object("snapshot.grnt").await.unwrap();
        if let StorageInner::S3 { internal, .. } = &storage.inner {
            internal
                .delete_bucket()
                .bucket(&storage.bucket)
                .send()
                .await
                .unwrap();
        }
    }

    #[tokio::test]
    async fn upload_signature_covers_size_checksum_and_write_condition() {
        let storage = Storage::new(&S3Config {
            endpoint: "http://localhost:9000".into(),
            public_endpoint: "https://storage.example.test".into(),
            bucket: "granit-backups".into(),
            access_key: "test-access-key".into(),
            secret_key: "test-secret-key".into(),
        });
        let upload = storage
            .presign_put("backups/test.grnt", 1234, DIGEST)
            .await
            .unwrap();
        assert_eq!(upload.headers["content-length"], "1234");
        assert_eq!(upload.headers["if-none-match"], "*");
        assert!(upload.url.contains("content-length"), "size must be signed");
        assert!(
            upload.url.contains("if-none-match"),
            "write condition must be signed"
        );
        // The SDK may place the checksum in a signed header or in the signed
        // query string; either must remain bound to the request.
        assert!(upload.url.contains("x-amz-checksum-sha256"));
        if let Some(header) = upload.headers.get("x-amz-checksum-sha256") {
            assert_eq!(header, &checksum_sha256(DIGEST).unwrap());
        }
    }

    #[test]
    fn a_hex_digest_is_sent_to_s3_as_base64() {
        assert_eq!(
            checksum_sha256(DIGEST).unwrap(),
            "q6urq6urq6urq6urq6urq6urq6urq6urq6urq6urq6s="
        );
    }

    #[test]
    fn an_uppercase_digest_is_refused() {
        assert!(matches!(
            checksum_sha256(&DIGEST.to_uppercase()),
            Err(StorageError::InvalidDigest)
        ));
    }

    #[test]
    fn a_short_digest_is_refused() {
        assert!(matches!(
            checksum_sha256("abab"),
            Err(StorageError::InvalidDigest)
        ));
    }

    #[test]
    fn an_s3_failure_names_its_underlying_cause() {
        let cause =
            std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "connection refused");
        let sdk_error =
            SdkError::<aws_sdk_s3::operation::put_object::PutObjectError, ()>::timeout_error(cause);
        let message = StorageError::from(sdk_error).to_string();
        assert!(message.contains("connection refused"), "{message}");
    }

    #[tokio::test]
    async fn presigning_an_upload_with_an_invalid_digest_is_refused() {
        let result = Storage::stub().presign_put("key", 1234, "invalid").await;
        assert!(matches!(result, Err(StorageError::InvalidDigest)));
    }

    #[tokio::test]
    async fn holds_requires_the_announced_size() {
        let storage = Storage::stub();
        storage.stub_store(999, Some(DIGEST));
        assert!(!storage.holds("key", 1234, DIGEST).await.unwrap());
    }

    #[tokio::test]
    async fn holds_requires_the_announced_checksum() {
        let storage = Storage::stub();
        storage.stub_store(1234, Some(&"cd".repeat(32)));
        assert!(!storage.holds("key", 1234, DIGEST).await.unwrap());
    }

    #[tokio::test]
    async fn holds_refuses_an_object_without_a_verified_checksum() {
        let storage = Storage::stub();
        storage.stub_store(1234, None);
        assert!(!storage.holds("key", 1234, DIGEST).await.unwrap());
    }

    #[tokio::test]
    async fn holds_is_false_for_a_missing_object() {
        let storage = Storage::stub();
        assert!(!storage.holds("key", 1234, DIGEST).await.unwrap());
    }

    #[tokio::test]
    async fn holds_accepts_the_announced_object() {
        let storage = Storage::stub();
        storage.stub_store(1234, Some(DIGEST));
        assert!(storage.holds("key", 1234, DIGEST).await.unwrap());
    }
}
