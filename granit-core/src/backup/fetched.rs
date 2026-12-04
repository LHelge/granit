//! A snapshot's encrypted archive downloaded into a temporary file, which a
//! restore checks, opens and unpacks.
//!
//! The steps are types, so they cannot run out of order:
//!
//! 1. [`ArchiveDownload`] is the temporary file being written: the download
//!    streams the response body into it (it is a tokio `AsyncWrite`), and it
//!    counts and hashes what it takes. It refuses a byte past the size the
//!    snapshot's record gives, so a server that sends too much cannot fill
//!    the disk.
//! 2. [`ArchiveDownload::finish`] checks the size and SHA-256 against the
//!    record, before any decryption, into a [`FetchedArchive`]: the only
//!    thing a container is read from.
//! 3. [`FetchedArchive::open`] reads the container's header and opens it,
//!    with the cave's cached key when it fits, else the passphrase; opening
//!    authenticates the first chunk, so a wrong passphrase fails here,
//!    before anything is written to the restore target.
//! 4. [`OpenedArchive::unpack_into`] streams the rest through the
//!    decrypting reader, zstd and tar into a folder (`super::archive`),
//!    with one chunk and the decompressor's window in memory. The archive
//!    has authenticated only once this returns, so `super::restore` unpacks
//!    into a staging folder and moves the result into place afterwards.
//!
//! The file holds ciphertext only and has no name (`super::spool`, which
//! also says where it goes); it is gone once the restore is done or fails.

use std::fs::File;
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::task::{ready, Context, Poll};

use granit_api::BackupInfo;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncSeekExt, AsyncWrite, AsyncWriteExt};

use super::crypto::{CachedKey, DecryptingReader, ParsedContainer};
use super::spool::{self, out_of_space};
use super::{archive, BackupError};

/// A snapshot's encrypted archive being downloaded into an unnamed
/// temporary file, counted and hashed as it is written.
pub(crate) struct ArchiveDownload {
    file: tokio::fs::File,
    hasher: Sha256,
    size: u64,
    expected_size: u64,
    expected_sha256_hex: String,
}

impl ArchiveDownload {
    /// A temporary file in `spool` (see [`spool::temp_file`]) for the
    /// archive `record` describes. Blocking: run it off the async runtime.
    pub(crate) fn create(record: &BackupInfo, spool: Option<&Path>) -> Result<Self, BackupError> {
        let file = spool::temp_file(spool)?;
        Ok(Self {
            file: tokio::fs::File::from_std(file),
            hasher: Sha256::new(),
            size: 0,
            expected_size: record.size_bytes,
            expected_sha256_hex: record.sha256_hex.clone(),
        })
    }

    /// The whole archive, once what was written is on disk and matches the
    /// record's size and SHA-256 ([`BackupError::ChecksumMismatch`]
    /// otherwise).
    pub(crate) async fn finish(mut self) -> Result<FetchedArchive, BackupError> {
        self.file
            .flush()
            .await
            .map_err(|err| out_of_space(err.into()))?;
        if self.size != self.expected_size
            || hex::encode(self.hasher.finalize()) != self.expected_sha256_hex
        {
            return Err(BackupError::ChecksumMismatch);
        }
        self.file.rewind().await?;
        Ok(FetchedArchive {
            file: self.file.into_std().await,
        })
    }
}

impl AsyncWrite for ArchiveDownload {
    /// Refuses, as [`BackupError::ChecksumMismatch`], what would make the
    /// file longer than the record says.
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if this.size + buf.len() as u64 > this.expected_size {
            return Poll::Ready(Err(BackupError::ChecksumMismatch.into()));
        }
        let written = ready!(Pin::new(&mut this.file).poll_write(cx, buf))?;
        this.hasher.update(&buf[..written]);
        this.size += written as u64;
        Poll::Ready(Ok(written))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().file).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().file).poll_shutdown(cx)
    }
}

/// A downloaded archive whose size and SHA-256 match its record, in its
/// temporary file, positioned at its start.
pub(crate) struct FetchedArchive {
    file: File,
}

impl FetchedArchive {
    /// Read the container's header and open it: silently with the cave's
    /// cached key when it fits the header, with the passphrase otherwise.
    /// With neither, the caller must prompt
    /// ([`BackupError::PassphraseRequired`]); a wrong passphrase is
    /// [`BackupError::Decrypt`]. Blocking (Argon2id with a passphrase): run
    /// it off the async runtime.
    pub(crate) fn open(
        self,
        cached: Option<&CachedKey>,
        passphrase: Option<&str>,
    ) -> Result<OpenedArchive, BackupError> {
        let parsed = ParsedContainer::read(self.file)?;
        let reader = match (cached.filter(|key| parsed.fits(key)), passphrase) {
            (Some(key), _) => parsed.open_with_key(key)?,
            (None, Some(passphrase)) => parsed.open_with_passphrase(passphrase)?,
            (None, None) => return Err(BackupError::PassphraseRequired),
        };
        Ok(OpenedArchive { reader })
    }
}

/// An archive whose key fitted and whose first chunk authenticated: the
/// only thing that can be unpacked.
pub(crate) struct OpenedArchive {
    reader: DecryptingReader<File>,
}

impl OpenedArchive {
    /// Unpack into `target`, an existing folder, reading the archive to its
    /// end ([`archive::unpack_cave`]). Only when this returns `Ok` has every
    /// chunk authenticated; on an error `target` may hold part of the
    /// archive, which the caller removes. Blocking.
    pub(crate) fn unpack_into(self, target: &Path) -> Result<(), BackupError> {
        archive::unpack_cave(self.reader, target)
    }
}

/// `container` opened with `key` as a downloaded archive would be.
#[cfg(test)]
pub(crate) fn opened(container: &[u8], key: &CachedKey) -> OpenedArchive {
    use std::io::{Seek, Write};
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(container).unwrap();
    file.rewind().unwrap();
    FetchedArchive { file }
        .open(Some(key), None)
        .unwrap_or_else(|err| panic!("the test container does not open: {err}"))
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use granit_api::BackupState;
    use std::io::Read;
    use uuid::Uuid;

    use super::*;
    use crate::backup::crypto::{fast_key, fast_key_with_salt};

    const PASSPHRASE: &str = "correct horse battery";

    /// A container made with [`fast_key`], and the record that describes it.
    fn encrypted_fixture() -> (Vec<u8>, BackupInfo) {
        let container = fast_key(PASSPHRASE).encrypt(b"cave contents").unwrap();
        let record = BackupInfo {
            id: Uuid::nil(),
            cave_name: "cave".into(),
            size_bytes: container.len() as u64,
            sha256_hex: hex::encode(Sha256::digest(&container)),
            state: BackupState::Complete,
            created_at: Utc::now(),
            completed_at: None,
        };
        (container, record)
    }

    /// `body` downloaded as the archive `record` describes.
    async fn fetch(body: &[u8], record: &BackupInfo) -> Result<FetchedArchive, BackupError> {
        let spool = tempfile::tempdir().unwrap();
        let mut download = ArchiveDownload::create(record, Some(spool.path()))?;
        // In pieces, as a response body arrives.
        for piece in body.chunks(7) {
            download.write_all(piece).await?;
        }
        download.finish().await
    }

    /// The plaintext of an opened archive.
    fn plaintext(opened: OpenedArchive) -> Vec<u8> {
        let mut reader = opened.reader;
        let mut plaintext = Vec::new();
        reader.read_to_end(&mut plaintext).unwrap();
        plaintext
    }

    /// A key cached under another salt than the fixture's container.
    fn mismatched_key() -> CachedKey {
        fast_key_with_salt(PASSPHRASE, [9u8; 16])
    }

    #[tokio::test]
    async fn bytes_that_do_not_match_the_digest_are_refused_before_decrypting() {
        let (mut container, record) = encrypted_fixture();
        let last = container.len() - 1;
        container[last] ^= 1;
        assert!(matches!(
            fetch(&container, &record).await,
            Err(BackupError::ChecksumMismatch)
        ));
    }

    #[tokio::test]
    async fn a_download_shorter_than_its_record_is_refused() {
        let (container, record) = encrypted_fixture();
        assert!(matches!(
            fetch(&container[..container.len() - 1], &record).await,
            Err(BackupError::ChecksumMismatch)
        ));
    }

    #[tokio::test]
    async fn a_download_longer_than_its_record_is_refused_while_it_is_written() {
        let (mut container, record) = encrypted_fixture();
        container.extend_from_slice(&[0; 100]);
        let spool = tempfile::tempdir().unwrap();
        let mut download = ArchiveDownload::create(&record, Some(spool.path())).unwrap();
        let err = download.write_all(&container).await.unwrap_err();
        assert!(matches!(
            BackupError::from(err),
            BackupError::ChecksumMismatch
        ));
    }

    #[tokio::test]
    async fn a_fitting_cached_key_decrypts_without_the_passphrase() {
        let (container, record) = encrypted_fixture();
        let fetched = fetch(&container, &record).await.unwrap();
        let opened = fetched.open(Some(&fast_key(PASSPHRASE)), None).unwrap();
        assert_eq!(plaintext(opened), b"cave contents");
    }

    #[tokio::test]
    async fn a_cached_key_that_does_not_fit_asks_for_the_passphrase() {
        let (container, record) = encrypted_fixture();
        let fetched = fetch(&container, &record).await.unwrap();
        assert!(matches!(
            fetched.open(Some(&mismatched_key()), None),
            Err(BackupError::PassphraseRequired)
        ));
    }

    #[tokio::test]
    async fn a_cached_key_that_does_not_fit_falls_back_to_the_passphrase() {
        let (container, record) = encrypted_fixture();
        let fetched = fetch(&container, &record).await.unwrap();
        let opened = fetched
            .open(Some(&mismatched_key()), Some(PASSPHRASE))
            .unwrap();
        assert_eq!(plaintext(opened), b"cave contents");
    }

    #[tokio::test]
    async fn with_no_cached_key_and_no_passphrase_the_caller_must_prompt() {
        let (container, record) = encrypted_fixture();
        let fetched = fetch(&container, &record).await.unwrap();
        assert!(matches!(
            fetched.open(None, None),
            Err(BackupError::PassphraseRequired)
        ));
    }

    #[tokio::test]
    async fn with_no_cached_key_a_wrong_passphrase_fails_to_decrypt() {
        let (container, record) = encrypted_fixture();
        let fetched = fetch(&container, &record).await.unwrap();
        assert!(matches!(
            fetched.open(None, Some("wrong passphrase!")),
            Err(BackupError::Decrypt)
        ));
    }
}
