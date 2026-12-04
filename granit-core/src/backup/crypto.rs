//! Passphrase-derived encryption for backup archives, in chunks, so that an
//! archive of any size is encrypted and decrypted with one chunk in memory.
//!
//! Container format: a header, then the archive sealed in chunks.
//!
//! ```text
//! bytes 0..4    magic  b"GRNT"
//! byte  4       format version (1)
//! bytes 5..9    Argon2 memory cost in KiB (u32 LE)
//! bytes 9..13   Argon2 iterations        (u32 LE)
//! bytes 13..17  Argon2 parallelism       (u32 LE)
//! bytes 17..33  Argon2 salt (16 bytes)
//! bytes 33..52  nonce prefix (19 bytes, random per backup)
//! bytes 52..    chunks, each XChaCha20-Poly1305 ciphertext + 16-byte tag
//! ```
//!
//! The chunks follow the STREAM construction (Hoang, Reyhanitabar, Rogaway
//! and Vizár, "Online Authenticated-Encryption and its Nonce-Reuse
//! Misuse-Resistance"), as the `aead` crate's `StreamBE32` implements it:
//!
//! - Every chunk but the last holds exactly 64 KiB of plaintext
//!   ([`CHUNK_LEN`]), so it is 64 KiB + 16 bytes on disk; the last holds
//!   0 to 64 KiB. There is always a last chunk: an empty archive is the
//!   header and one 16-byte chunk.
//! - Chunk `i`'s 24-byte nonce is the prefix, then `i` as a u32 big-endian,
//!   then one flag byte, 1 for the last chunk and 0 for every other. A
//!   chunk moved, dropped, repeated or taken from another backup is sealed
//!   under another nonce, and a container cut after any chunk but the last
//!   has no chunk sealed as last, so each fails to authenticate. The
//!   counter never wraps: sealing chunk 2^32 - 1 fails instead.
//! - The 52-byte header is the associated data of every chunk, so a changed
//!   header fails at the first chunk.
//! - Nothing may follow the last chunk: trailing bytes make it read as a
//!   chunk that does not authenticate.
//!
//! The derived key is a [`CachedKey`], kept in `.granit/backup.key` together
//! with the salt and KDF parameters it was derived with, so archives always
//! record the parameters that actually produced the cached key. A cached
//! key encrypts through an [`EncryptingWriter`]; decrypting starts from a
//! [`ParsedContainer`] (the header read once, its KDF costs bounded), which
//! either the cached key opens, when its salt and parameters are the
//! header's, or a passphrase does, into a [`DecryptingReader`]. Opening
//! authenticates the first chunk, so a wrong key fails there, and the reader
//! hands out no byte of a chunk before that chunk has authenticated.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use argon2::{Algorithm, Argon2, Params, Version};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use chacha20poly1305::aead::stream::{DecryptorBE32, EncryptorBE32};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305};
use rand::RngCore;

use super::BackupError;

const MAGIC: &[u8; 4] = b"GRNT";
const FORMAT_VERSION: u8 = 1;
const SALT_LEN: usize = 16;
/// The XChaCha20 nonce (24 bytes) less the STREAM counter and last flag (5).
const NONCE_PREFIX_LEN: usize = 19;
const KEY_LEN: usize = 32;
const HEADER_LEN: usize = 4 + 1 + 12 + SALT_LEN + NONCE_PREFIX_LEN;
/// Plaintext bytes in every chunk but the last.
const CHUNK_LEN: usize = 64 * 1024;
/// The Poly1305 tag that sealing adds to every chunk.
const TAG_LEN: usize = 16;
/// A full chunk as it is stored.
pub(crate) const SEALED_CHUNK_LEN: usize = CHUNK_LEN + TAG_LEN;

type ChunkEncryptor = EncryptorBE32<XChaCha20Poly1305>;
type ChunkDecryptor = DecryptorBE32<XChaCha20Poly1305>;

/// The shortest passphrase accepted, counted in characters, not bytes.
pub(crate) const MIN_PASSPHRASE_LEN: usize = 8;

/// Name of the cached key file inside `.granit/`. Must never be included in
/// the archive itself.
pub(crate) const KEY_FILE_NAME: &str = "backup.key";
const KEY_FILE_HEADER: &str = "GRANIT-BACKUP-KEY v1";

/// Argon2id cost parameters. Fixed for new backups, but recorded in both the
/// key cache and every archive header, so older archives (and caches) made
/// with different parameters keep working.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KdfParams {
    /// Memory cost in KiB.
    m_kib: u32,
    /// Number of iterations.
    t: u32,
    /// Degree of parallelism (lanes).
    p: u32,
}

const DEFAULT_KDF_PARAMS: KdfParams = KdfParams {
    m_kib: 64 * 1024,
    t: 3,
    p: 4,
};

impl KdfParams {
    /// Archive headers are untrusted until after key derivation. Bound the
    /// work before Argon2 allocates memory, including when using a cached key.
    fn checked(self) -> Result<Params, BackupError> {
        if self.m_kib > 256 * 1024 || self.t > 10 || self.p > 16 {
            return Err(BackupError::UnsupportedKdfParams);
        }
        Params::new(self.m_kib, self.t, self.p, Some(KEY_LEN))
            .map_err(|_| BackupError::UnsupportedKdfParams)
    }
}

/// A cave's derived key, plus the salt and KDF parameters it was derived
/// with, which every archive it encrypts records in its header. Has no
/// `Debug` or `Display`, so the key cannot reach a log.
pub(crate) struct CachedKey {
    key: [u8; KEY_LEN],
    salt: [u8; SALT_LEN],
    params: KdfParams,
}

impl CachedKey {
    /// Where the key is cached in a cave's `.granit` folder.
    pub(crate) fn path(granit_dir: &Path) -> PathBuf {
        granit_dir.join(KEY_FILE_NAME)
    }

    /// Whether a key is cached in `granit_dir`.
    pub(crate) fn exists(granit_dir: &Path) -> bool {
        Self::path(granit_dir).is_file()
    }

    fn derive(
        passphrase: &str,
        salt: [u8; SALT_LEN],
        params: KdfParams,
    ) -> Result<Self, BackupError> {
        let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params.checked()?);
        let mut key = [0u8; KEY_LEN];
        argon
            .hash_password_into(passphrase.as_bytes(), &salt, &mut key)
            .map_err(|_| BackupError::Encrypt)?;
        Ok(Self { key, salt, params })
    }

    /// Derive a key from `passphrase` with a fresh salt. Deliberately slow
    /// (Argon2id): call off the main thread.
    pub(crate) fn from_passphrase(passphrase: &str) -> Result<Self, BackupError> {
        if passphrase.chars().count() < MIN_PASSPHRASE_LEN {
            return Err(BackupError::WeakPassphrase);
        }
        let mut salt = [0u8; SALT_LEN];
        rand::rng().fill_bytes(&mut salt);
        Self::derive(passphrase, salt, DEFAULT_KDF_PARAMS)
    }

    /// Cache the key in `granit_dir/backup.key`, readable by the owner only.
    /// Replacing an existing key file is fine: older archives carry their
    /// own salt and parameters in the header.
    pub(crate) fn save(&self, granit_dir: &Path) -> Result<(), BackupError> {
        use std::io::Write;
        let options = atomic_write_file::OpenOptions::new();
        #[cfg(unix)]
        let options = {
            use atomic_write_file::unix::OpenOptionsExt;
            use std::os::unix::fs::OpenOptionsExt as _;
            // Restrict the temporary inode before writing any key bytes. Do not
            // inherit permissions from an older, potentially permissive cache.
            let mut options = options;
            options.mode(0o600).preserve_mode(false);
            options
        };
        let mut file = options.open(Self::path(granit_dir))?;
        file.write_all(self.key_file_contents().as_bytes())?;
        file.commit()?;
        Ok(())
    }

    /// The key file's text, which [`FromStr`] reads back. Deliberately not
    /// `Display`, so the key cannot reach a log through `{}`.
    fn key_file_contents(&self) -> String {
        format!(
            "{KEY_FILE_HEADER}\nargon2id m={} t={} p={}\nsalt {}\nkey {}\n",
            self.params.m_kib,
            self.params.t,
            self.params.p,
            BASE64.encode(self.salt),
            BASE64.encode(self.key),
        )
    }

    /// Load the cached key. A missing file means no passphrase has been set
    /// ([`BackupError::PassphraseNotSet`]); a present-but-unreadable file is
    /// an error and is never silently replaced: regenerating the key would
    /// orphan every existing backup.
    pub(crate) fn load(granit_dir: &Path) -> Result<Self, BackupError> {
        let path = Self::path(granit_dir);
        if !path.is_file() {
            return Err(BackupError::PassphraseNotSet);
        }
        std::fs::read_to_string(&path)?.parse()
    }

    /// The container header for an archive this key encrypts.
    fn header(&self, nonce_prefix: &[u8; NONCE_PREFIX_LEN]) -> [u8; HEADER_LEN] {
        let mut header = [0u8; HEADER_LEN];
        header[..4].copy_from_slice(MAGIC);
        header[4] = FORMAT_VERSION;
        header[5..9].copy_from_slice(&self.params.m_kib.to_le_bytes());
        header[9..13].copy_from_slice(&self.params.t.to_le_bytes());
        header[13..17].copy_from_slice(&self.params.p.to_le_bytes());
        header[17..17 + SALT_LEN].copy_from_slice(&self.salt);
        header[17 + SALT_LEN..].copy_from_slice(nonce_prefix);
        header
    }

    /// Encrypt `plaintext` into a whole container in memory.
    #[cfg(test)]
    pub(crate) fn encrypt(&self, plaintext: &[u8]) -> Result<Vec<u8>, BackupError> {
        let mut writer = EncryptingWriter::new(self, Vec::new())?;
        writer.write_all(plaintext)?;
        writer.finish()
    }
}

impl FromStr for CachedKey {
    type Err = BackupError;

    /// Read a key file's text, as [`CachedKey::save`] writes it.
    fn from_str(contents: &str) -> Result<Self, Self::Err> {
        let invalid = |what: &str| BackupError::InvalidKeyFile(what.to_string());
        let mut lines = contents.lines();
        if lines.next() != Some(KEY_FILE_HEADER) {
            return Err(invalid("unrecognized header"));
        }

        let mut params: Option<KdfParams> = None;
        let mut salt: Option<[u8; SALT_LEN]> = None;
        let mut key: Option<[u8; KEY_LEN]> = None;
        for line in lines {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(rest) = line.strip_prefix("argon2id ") {
                let mut m = None;
                let mut t = None;
                let mut p = None;
                for part in rest.split_whitespace() {
                    let (name, value) = part
                        .split_once('=')
                        .ok_or_else(|| invalid("bad kdf line"))?;
                    let value: u32 = value.parse().map_err(|_| invalid("bad kdf value"))?;
                    match name {
                        "m" => m = Some(value),
                        "t" => t = Some(value),
                        "p" => p = Some(value),
                        _ => return Err(invalid("unknown kdf parameter")),
                    }
                }
                params = Some(KdfParams {
                    m_kib: m.ok_or_else(|| invalid("missing m"))?,
                    t: t.ok_or_else(|| invalid("missing t"))?,
                    p: p.ok_or_else(|| invalid("missing p"))?,
                });
            } else if let Some(rest) = line.strip_prefix("salt ") {
                let bytes = BASE64.decode(rest).map_err(|_| invalid("bad salt"))?;
                salt = Some(bytes.try_into().map_err(|_| invalid("bad salt length"))?);
            } else if let Some(rest) = line.strip_prefix("key ") {
                let bytes = BASE64.decode(rest).map_err(|_| invalid("bad key"))?;
                key = Some(bytes.try_into().map_err(|_| invalid("bad key length"))?);
            } else {
                return Err(invalid("unrecognized line"));
            }
        }
        let params = params.ok_or_else(|| invalid("missing kdf parameters"))?;
        params.checked()?;
        Ok(CachedKey {
            key: key.ok_or_else(|| invalid("missing key"))?,
            salt: salt.ok_or_else(|| invalid("missing salt"))?,
            params,
        })
    }
}

/// Encrypts what is written to it into a container on `W`: the header at
/// once, then a chunk each time a full one is buffered and more follows.
///
/// [`Self::finish`] seals the last chunk and must be called: a writer
/// dropped without it leaves a container that is refused as truncated.
/// After an error the container is unusable: every later call fails the
/// same way.
pub(crate) struct EncryptingWriter<W: Write> {
    inner: W,
    encryptor: ChunkEncryptor,
    header: [u8; HEADER_LEN],
    /// Plaintext of the chunk being filled, sealed in place.
    chunk: Vec<u8>,
    /// Set once sealing or writing a chunk has failed.
    failed: Option<Failure>,
}

/// What made an [`EncryptingWriter`] or a [`DecryptingReader`] fail, kept
/// so that every later call reports the same kind of failure.
#[derive(Debug, Clone, Copy)]
enum Failure {
    /// The inner writer or reader failed.
    Io(io::ErrorKind),
    /// A chunk failed to seal or to authenticate.
    Crypto,
}

impl From<&BackupError> for Failure {
    fn from(err: &BackupError) -> Self {
        match err {
            BackupError::Io(err) => Failure::Io(err.kind()),
            _ => Failure::Crypto,
        }
    }
}

impl Failure {
    /// The error of a call after the failure; `crypto` is what a failed
    /// seal or open reports.
    fn repeated(self, crypto: BackupError) -> BackupError {
        match self {
            Failure::Io(kind) => BackupError::Io(io::Error::new(
                kind,
                "an earlier read or write of the backup archive failed",
            )),
            Failure::Crypto => crypto,
        }
    }
}

impl<W: Write> EncryptingWriter<W> {
    /// Start a container on `inner`, encrypted with `key` under a fresh
    /// nonce prefix, and write its header.
    pub(crate) fn new(key: &CachedKey, mut inner: W) -> Result<Self, BackupError> {
        let mut nonce_prefix = [0u8; NONCE_PREFIX_LEN];
        rand::rng().fill_bytes(&mut nonce_prefix);
        let header = key.header(&nonce_prefix);
        inner.write_all(&header)?;
        let cipher = XChaCha20Poly1305::new((&key.key).into());
        Ok(Self {
            inner,
            encryptor: ChunkEncryptor::from_aead(cipher, (&nonce_prefix).into()),
            header,
            chunk: Vec::with_capacity(SEALED_CHUNK_LEN),
            failed: None,
        })
    }

    /// Seal the full buffered chunk, which is known not to be the last.
    /// The buffer is empty afterwards, whether or not it worked.
    fn seal_next(&mut self) -> Result<(), BackupError> {
        let sealed = self
            .encryptor
            .encrypt_next_in_place(&self.header, &mut self.chunk)
            .map_err(|_| BackupError::Encrypt)
            .and_then(|()| Ok(self.inner.write_all(&self.chunk)?));
        self.chunk.clear();
        if let Err(err) = &sealed {
            self.failed = Some(Failure::from(err));
        }
        sealed
    }

    /// Seal what is buffered as the last chunk, flush, and hand back the
    /// inner writer, which then holds a whole container.
    pub(crate) fn finish(self) -> Result<W, BackupError> {
        let Self {
            mut inner,
            encryptor,
            header,
            mut chunk,
            failed,
        } = self;
        if let Some(failure) = failed {
            return Err(failure.repeated(BackupError::Encrypt));
        }
        encryptor
            .encrypt_last_in_place(&header, &mut chunk)
            .map_err(|_| BackupError::Encrypt)?;
        inner.write_all(&chunk)?;
        inner.flush()?;
        Ok(inner)
    }
}

impl<W: Write> Write for EncryptingWriter<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if let Some(failure) = self.failed {
            return Err(failure.repeated(BackupError::Encrypt).into());
        }
        if data.is_empty() {
            return Ok(0);
        }
        // A full chunk is sealed only once more data shows it is not the
        // last one.
        if self.chunk.len() == CHUNK_LEN {
            self.seal_next()?;
        }
        let taken = data.len().min(CHUNK_LEN - self.chunk.len());
        self.chunk.extend_from_slice(&data[..taken]);
        Ok(taken)
    }

    /// Flushes the inner writer. The buffered chunk stays buffered: only
    /// [`EncryptingWriter::finish`] may seal a chunk that is not full.
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// A container whose header has been read from `R` and whose KDF costs are
/// within bounds: the only thing that can be decrypted, by a [`CachedKey`]
/// that fits it or by the passphrase.
pub(crate) struct ParsedContainer<R: Read> {
    params: KdfParams,
    salt: [u8; SALT_LEN],
    nonce_prefix: [u8; NONCE_PREFIX_LEN],
    header: [u8; HEADER_LEN],
    /// Positioned at the first chunk.
    inner: R,
}

impl<R: Read> ParsedContainer<R> {
    /// Read a container's header from `inner`. Fails as
    /// [`BackupError::Decrypt`] when it is not a container, and as
    /// [`BackupError::UnsupportedKdfParams`] when its costs are out of
    /// bounds.
    pub(crate) fn read(mut inner: R) -> Result<Self, BackupError> {
        let mut header = [0u8; HEADER_LEN];
        inner.read_exact(&mut header).map_err(|err| {
            if err.kind() == io::ErrorKind::UnexpectedEof {
                BackupError::Decrypt
            } else {
                err.into()
            }
        })?;
        if &header[..4] != MAGIC || header[4] != FORMAT_VERSION {
            return Err(BackupError::Decrypt);
        }
        let read_u32 = |offset: usize| {
            u32::from_le_bytes([
                header[offset],
                header[offset + 1],
                header[offset + 2],
                header[offset + 3],
            ])
        };
        let params = KdfParams {
            m_kib: read_u32(5),
            t: read_u32(9),
            p: read_u32(13),
        };
        params.checked()?;
        let mut salt = [0u8; SALT_LEN];
        salt.copy_from_slice(&header[17..17 + SALT_LEN]);
        let mut nonce_prefix = [0u8; NONCE_PREFIX_LEN];
        nonce_prefix.copy_from_slice(&header[17 + SALT_LEN..]);
        Ok(Self {
            params,
            salt,
            nonce_prefix,
            header,
            inner,
        })
    }

    /// Whether `key` was derived with the salt and KDF parameters the header
    /// records, so that it can open the container without the passphrase.
    pub(crate) fn fits(&self, key: &CachedKey) -> bool {
        self.salt == key.salt && self.params == key.params
    }

    /// Open with a cached key; [`BackupError::PassphraseRequired`] when it
    /// does not [fit](Self::fits).
    pub(crate) fn open_with_key(self, key: &CachedKey) -> Result<DecryptingReader<R>, BackupError> {
        if !self.fits(key) {
            return Err(BackupError::PassphraseRequired);
        }
        self.open(&key.key)
    }

    /// Open using only the passphrase: the salt and KDF parameters come from
    /// the header, so this works on a machine that has never seen the cave.
    /// Deliberately slow (Argon2id).
    pub(crate) fn open_with_passphrase(
        self,
        passphrase: &str,
    ) -> Result<DecryptingReader<R>, BackupError> {
        let derived = CachedKey::derive(passphrase, self.salt, self.params)?;
        self.open(&derived.key)
    }

    /// Authenticate the first chunk, so that a wrong key fails here, before
    /// the caller reads anything.
    fn open(self, key: &[u8; KEY_LEN]) -> Result<DecryptingReader<R>, BackupError> {
        let cipher = XChaCha20Poly1305::new(key.into());
        let mut reader = DecryptingReader {
            inner: self.inner,
            state: ReaderState::Open(ChunkDecryptor::from_aead(
                cipher,
                (&self.nonce_prefix).into(),
            )),
            header: self.header,
            chunk: Vec::with_capacity(SEALED_CHUNK_LEN + 1),
            position: 0,
            carry: None,
        };
        reader.next_chunk()?;
        Ok(reader)
    }
}

/// Where a [`DecryptingReader`] stands.
enum ReaderState {
    /// More chunks follow the one in the buffer.
    Open(ChunkDecryptor),
    /// The last chunk has authenticated; reading ends after the buffer.
    Done,
    /// A chunk failed to authenticate, or reading it failed: every read
    /// from now on fails the same way.
    Failed(Failure),
}

/// Decrypts a container read from `R`, one chunk at a time; made by
/// opening a [`ParsedContainer`]. Yields the archive's bytes and then end
/// of file only after the last chunk has authenticated; a truncated,
/// reordered or tampered container is an error with kind
/// [`io::ErrorKind::InvalidData`] that converts back to
/// [`BackupError::Decrypt`]. A failure of the inner reader stays an I/O
/// error, on that read and every later one.
pub(crate) struct DecryptingReader<R: Read> {
    inner: R,
    state: ReaderState,
    header: [u8; HEADER_LEN],
    /// The current chunk: sealed while it is read in, then its plaintext.
    chunk: Vec<u8>,
    /// How much of the plaintext in `chunk` has been handed out.
    position: usize,
    /// The byte read past a full chunk to learn that another one follows.
    carry: Option<u8>,
}

impl<R: Read> DecryptingReader<R> {
    /// Read and authenticate the next chunk into the buffer.
    fn next_chunk(&mut self) -> Result<(), BackupError> {
        // Failed until this chunk has authenticated.
        let decryptor =
            match std::mem::replace(&mut self.state, ReaderState::Failed(Failure::Crypto)) {
                ReaderState::Open(decryptor) => decryptor,
                finished => {
                    self.state = finished;
                    return Ok(());
                }
            };
        self.chunk.clear();
        self.position = 0;
        self.chunk.extend(self.carry.take());
        // A full chunk is the last one only if nothing follows it: read one
        // byte past it to know.
        let wanted = (SEALED_CHUNK_LEN + 1 - self.chunk.len()) as u64;
        let read = (&mut self.inner).take(wanted).read_to_end(&mut self.chunk);
        let opened = read.map_err(BackupError::from).and_then(|_| {
            if self.chunk.len() > SEALED_CHUNK_LEN {
                self.carry = self.chunk.pop();
                let mut decryptor = decryptor;
                decryptor
                    .decrypt_next_in_place(&self.header, &mut self.chunk)
                    .map_err(|_| BackupError::Decrypt)?;
                Ok(ReaderState::Open(decryptor))
            } else {
                decryptor
                    .decrypt_last_in_place(&self.header, &mut self.chunk)
                    .map_err(|_| BackupError::Decrypt)?;
                Ok(ReaderState::Done)
            }
        });
        match opened {
            Ok(state) => {
                self.state = state;
                Ok(())
            }
            Err(err) => {
                // Nothing of a chunk that did not authenticate is handed out.
                self.chunk.clear();
                self.state = ReaderState::Failed(Failure::from(&err));
                Err(err)
            }
        }
    }
}

impl<R: Read> Read for DecryptingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.position == self.chunk.len() {
            match self.state {
                ReaderState::Open(_) => self.next_chunk()?,
                ReaderState::Done => return Ok(0),
                ReaderState::Failed(failure) => {
                    return Err(failure.repeated(BackupError::Decrypt).into())
                }
            }
        }
        let available = &self.chunk[self.position..];
        let n = available.len().min(buf.len());
        buf[..n].copy_from_slice(&available[..n]);
        self.position += n;
        Ok(n)
    }
}

/// A cheap test-only key with the given salt: tiny Argon2 parameters so
/// tests don't burn 64 MiB × 3 iterations per derive.
#[cfg(test)]
pub(crate) fn fast_key_with_salt(passphrase: &str, salt: [u8; SALT_LEN]) -> CachedKey {
    let params = KdfParams {
        m_kib: 8,
        t: 1,
        p: 1,
    };
    CachedKey::derive(passphrase, salt, params).unwrap()
}

/// [`fast_key_with_salt`] with a fixed salt. Shared with the restore tests.
#[cfg(test)]
pub(crate) fn fast_key(passphrase: &str) -> CachedKey {
    fast_key_with_salt(passphrase, [7u8; SALT_LEN])
}

/// Cache a [`fast_key`] in `granit_dir`, as setting a passphrase would.
#[cfg(test)]
pub(crate) fn write_fast_key_file(granit_dir: &Path, passphrase: &str) -> CachedKey {
    let cached = fast_key(passphrase);
    std::fs::create_dir_all(granit_dir).unwrap();
    cached.save(granit_dir).unwrap();
    cached
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSPHRASE: &str = "correct horse battery";

    #[test]
    fn untrusted_kdf_costs_are_rejected_before_derivation() {
        let cached = fast_key(PASSPHRASE);
        for (offset, cost) in [(5, u32::MAX), (9, u32::MAX), (13, u32::MAX), (9, 0)] {
            let mut container = cached.encrypt(b"payload").unwrap();
            container[offset..offset + 4].copy_from_slice(&cost.to_le_bytes());
            assert!(matches!(
                ParsedContainer::read(container.as_slice()),
                Err(BackupError::UnsupportedKdfParams)
            ));
        }
    }

    #[test]
    fn the_default_kdf_costs_are_within_bounds() {
        assert!(DEFAULT_KDF_PARAMS.checked().is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn key_file_is_private_on_creation_and_replacement() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = CachedKey::path(dir.path());
        fast_key(PASSPHRASE).save(dir.path()).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        fast_key("another long passphrase")
            .save(dir.path())
            .unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    /// Decrypt a whole container with the [`fast_key`] that made it.
    fn decrypt(container: &[u8]) -> Result<Vec<u8>, BackupError> {
        let mut reader = ParsedContainer::read(container)?.open_with_key(&fast_key(PASSPHRASE))?;
        let mut plaintext = Vec::new();
        reader.read_to_end(&mut plaintext)?;
        Ok(plaintext)
    }

    /// `len` bytes that differ from chunk to chunk.
    fn sample(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i % 251) as u8).collect()
    }

    /// A container of `len` sample bytes, and its sealed chunks.
    fn chunked(len: usize) -> (Vec<u8>, Vec<Vec<u8>>) {
        let container = fast_key(PASSPHRASE).encrypt(&sample(len)).unwrap();
        let chunks = container[HEADER_LEN..]
            .chunks(SEALED_CHUNK_LEN)
            .map(<[u8]>::to_vec)
            .collect();
        (container, chunks)
    }

    /// `container`'s header followed by `chunks`.
    fn reassembled(container: &[u8], chunks: &[&Vec<u8>]) -> Vec<u8> {
        let mut out = container[..HEADER_LEN].to_vec();
        for chunk in chunks {
            out.extend_from_slice(chunk);
        }
        out
    }

    fn assert_refused(container: &[u8]) {
        let result = decrypt(container);
        assert!(
            matches!(result, Err(BackupError::Decrypt)),
            "expected a decryption failure, got {:?}",
            result.map(|plaintext| plaintext.len())
        );
    }

    /// Round trip `len` bytes, and check the container holds as many chunks
    /// as the format says.
    fn assert_round_trip(len: usize) {
        let plaintext = sample(len);
        let container = fast_key(PASSPHRASE).encrypt(&plaintext).unwrap();
        let chunks = len.div_ceil(CHUNK_LEN).max(1);
        assert_eq!(container.len(), HEADER_LEN + len + chunks * TAG_LEN);
        assert_eq!(decrypt(&container).unwrap(), plaintext);
    }

    #[test]
    fn an_empty_archive_is_the_header_and_one_empty_chunk() {
        assert_round_trip(0);
    }

    #[test]
    fn an_archive_one_byte_under_a_chunk_round_trips() {
        assert_round_trip(CHUNK_LEN - 1);
    }

    #[test]
    fn an_archive_of_exactly_one_chunk_round_trips() {
        assert_round_trip(CHUNK_LEN);
    }

    #[test]
    fn an_archive_one_byte_over_a_chunk_round_trips() {
        assert_round_trip(CHUNK_LEN + 1);
    }

    #[test]
    fn an_archive_of_several_chunks_round_trips() {
        assert_round_trip(3 * CHUNK_LEN + 17);
    }

    #[test]
    fn small_writes_are_sealed_in_full_chunks() {
        let plaintext = sample(2 * CHUNK_LEN + 3);
        let mut writer = EncryptingWriter::new(&fast_key(PASSPHRASE), Vec::new()).unwrap();
        for piece in plaintext.chunks(1000) {
            writer.write_all(piece).unwrap();
        }
        let container = writer.finish().unwrap();
        assert_eq!(container.len(), HEADER_LEN + plaintext.len() + 3 * TAG_LEN);
        assert_eq!(decrypt(&container).unwrap(), plaintext);
    }

    #[test]
    fn every_backup_gets_its_own_nonce_prefix() {
        let key = fast_key(PASSPHRASE);
        let first = key.encrypt(b"cave contents").unwrap();
        let second = key.encrypt(b"cave contents").unwrap();
        assert_ne!(
            first[17 + SALT_LEN..HEADER_LEN],
            second[17 + SALT_LEN..HEADER_LEN]
        );
        assert_ne!(first, second);
    }

    #[test]
    fn encrypt_decrypt_round_trip_needs_only_the_passphrase() {
        let cached = fast_key(PASSPHRASE);
        let container = cached.encrypt(b"cave contents").unwrap();
        assert_eq!(&container[..4], MAGIC);
        let mut reader = ParsedContainer::read(container.as_slice())
            .unwrap()
            .open_with_passphrase(PASSPHRASE)
            .unwrap();
        let mut plain = Vec::new();
        reader.read_to_end(&mut plain).unwrap();
        assert_eq!(plain, b"cave contents");
    }

    #[test]
    fn the_cached_key_fits_a_container_it_made() {
        let container = fast_key(PASSPHRASE).encrypt(b"cave contents").unwrap();
        let parsed = ParsedContainer::read(container.as_slice()).unwrap();
        assert!(parsed.fits(&fast_key(PASSPHRASE)));
        assert_eq!(decrypt(&container).unwrap(), b"cave contents");
    }

    #[test]
    fn a_key_cached_under_another_salt_does_not_fit() {
        let container = fast_key(PASSPHRASE).encrypt(b"cave contents").unwrap();
        let parsed = ParsedContainer::read(container.as_slice()).unwrap();
        let other = fast_key_with_salt(PASSPHRASE, [9u8; SALT_LEN]);
        assert!(!parsed.fits(&other));
        assert!(matches!(
            parsed.open_with_key(&other),
            Err(BackupError::PassphraseRequired)
        ));
    }

    #[test]
    fn a_container_cut_after_a_chunk_that_is_not_the_last_is_refused() {
        let (container, chunks) = chunked(2 * CHUNK_LEN + 10);
        assert_eq!(chunks.len(), 3);
        assert_refused(&reassembled(&container, &[&chunks[0]]));
        assert_refused(&reassembled(&container, &[&chunks[0], &chunks[1]]));
    }

    #[test]
    fn a_container_cut_after_a_full_last_chunk_is_refused() {
        // Two full chunks: the second is the last, and dropping it leaves a
        // full chunk that is not sealed as last.
        let (container, chunks) = chunked(2 * CHUNK_LEN);
        assert_eq!(chunks.len(), 2);
        assert_refused(&reassembled(&container, &[&chunks[0]]));
    }

    #[test]
    fn a_container_with_no_chunks_is_refused() {
        let (container, _) = chunked(10);
        assert_refused(&container[..HEADER_LEN]);
    }

    #[test]
    fn a_container_cut_inside_a_chunk_is_refused() {
        let (container, _) = chunked(2 * CHUNK_LEN + 10);
        assert_refused(&container[..container.len() - 1]);
        assert_refused(&container[..HEADER_LEN + CHUNK_LEN / 2]);
    }

    #[test]
    fn swapped_chunks_are_refused() {
        let (container, chunks) = chunked(2 * CHUNK_LEN + 10);
        assert_refused(&reassembled(
            &container,
            &[&chunks[1], &chunks[0], &chunks[2]],
        ));
    }

    #[test]
    fn a_repeated_chunk_is_refused() {
        let (container, chunks) = chunked(2 * CHUNK_LEN + 10);
        assert_refused(&reassembled(
            &container,
            &[&chunks[0], &chunks[0], &chunks[1], &chunks[2]],
        ));
    }

    #[test]
    fn a_dropped_middle_chunk_is_refused() {
        let (container, chunks) = chunked(2 * CHUNK_LEN + 10);
        assert_refused(&reassembled(&container, &[&chunks[0], &chunks[2]]));
    }

    #[test]
    fn trailing_bytes_after_the_last_chunk_are_refused() {
        let (mut container, _) = chunked(CHUNK_LEN + 10);
        container.push(0);
        assert_refused(&container);
    }

    #[test]
    fn trailing_bytes_after_a_full_last_chunk_are_refused() {
        let (mut container, _) = chunked(CHUNK_LEN);
        container.push(0);
        assert_refused(&container);
    }

    #[test]
    fn a_chunk_from_another_backup_is_refused() {
        let (container, chunks) = chunked(2 * CHUNK_LEN + 10);
        let (_, others) = chunked(2 * CHUNK_LEN + 10);
        assert_refused(&reassembled(
            &container,
            &[&chunks[0], &others[1], &chunks[2]],
        ));
    }

    #[test]
    fn a_flipped_bit_in_the_header_is_refused_at_the_first_chunk() {
        let (mut container, _) = chunked(10);
        // A nonce prefix byte: the header still parses and the key fits.
        container[HEADER_LEN - 1] ^= 1;
        let parsed = ParsedContainer::read(container.as_slice()).unwrap();
        assert!(matches!(
            parsed.open_with_key(&fast_key(PASSPHRASE)),
            Err(BackupError::Decrypt)
        ));
    }

    #[test]
    fn a_flipped_bit_in_a_chunk_is_refused() {
        let (mut container, _) = chunked(2 * CHUNK_LEN + 10);
        container[HEADER_LEN + SEALED_CHUNK_LEN + 100] ^= 1;
        assert_refused(&container);
    }

    #[test]
    fn a_flipped_bit_in_a_tag_is_refused() {
        let (mut container, _) = chunked(2 * CHUNK_LEN + 10);
        container[HEADER_LEN + SEALED_CHUNK_LEN - 1] ^= 1;
        assert_refused(&container);
    }

    #[test]
    fn no_byte_of_a_chunk_is_handed_out_before_it_authenticates() {
        let len = 2 * CHUNK_LEN + 10;
        let (mut container, _) = chunked(len);
        // Tamper with the second chunk only.
        container[HEADER_LEN + SEALED_CHUNK_LEN + 100] ^= 1;
        let mut reader = ParsedContainer::read(container.as_slice())
            .unwrap()
            .open_with_key(&fast_key(PASSPHRASE))
            .unwrap();
        let mut out = Vec::new();
        let mut buf = [0u8; 4096];
        let err = loop {
            match reader.read(&mut buf) {
                Ok(0) => panic!("a tampered container read to its end"),
                Ok(n) => out.extend_from_slice(&buf[..n]),
                Err(err) => break err,
            }
        };
        assert_eq!(out, sample(len)[..CHUNK_LEN]);
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(matches!(BackupError::from(err), BackupError::Decrypt));
        // And it stays failed rather than reading as the end.
        let again = reader.read(&mut buf).unwrap_err();
        assert!(matches!(BackupError::from(again), BackupError::Decrypt));
    }

    #[test]
    fn the_header_is_authenticated_as_associated_data() {
        let (container, _) = chunked(10);
        let mut parsed = ParsedContainer::read(container.as_slice()).unwrap();
        // Same key and nonce prefix; only the associated data differs.
        parsed.header[4] ^= 1;
        assert!(matches!(
            parsed.open_with_key(&fast_key(PASSPHRASE)),
            Err(BackupError::Decrypt)
        ));
    }

    /// Reads `data`, then fails with `ConnectionReset` after `fail_at`
    /// bytes, on that read and every later one.
    struct BrokenReader<'a> {
        data: &'a [u8],
        fail_at: usize,
    }

    impl Read for BrokenReader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.fail_at == 0 {
                return Err(io::ErrorKind::ConnectionReset.into());
            }
            let n = buf.len().min(self.fail_at).min(self.data.len());
            buf[..n].copy_from_slice(&self.data[..n]);
            self.data = &self.data[n..];
            self.fail_at -= n;
            Ok(n)
        }
    }

    #[test]
    fn a_failing_inner_reader_stays_an_io_error() {
        let len = 2 * CHUNK_LEN + 10;
        let (container, _) = chunked(len);
        let broken = BrokenReader {
            data: &container,
            fail_at: HEADER_LEN + SEALED_CHUNK_LEN + 100,
        };
        let mut reader = ParsedContainer::read(broken)
            .unwrap()
            .open_with_key(&fast_key(PASSPHRASE))
            .unwrap();
        let mut out = vec![0u8; CHUNK_LEN];
        reader.read_exact(&mut out).unwrap();
        assert_eq!(out, sample(len)[..CHUNK_LEN]);
        let mut buf = [0u8; 16];
        for _ in 0..2 {
            let err = reader.read(&mut buf).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::ConnectionReset);
            assert!(matches!(BackupError::from(err), BackupError::Io(_)));
        }
    }

    /// Takes the header, fails the first chunk with `StorageFull`, and then
    /// takes everything again.
    #[derive(Default)]
    struct FailsOnce {
        written: Vec<u8>,
        failed: bool,
    }

    impl Write for FailsOnce {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if !self.written.is_empty() && !self.failed {
                self.failed = true;
                return Err(io::ErrorKind::StorageFull.into());
            }
            self.written.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_writer_whose_inner_writer_failed_keeps_failing() {
        let mut writer =
            EncryptingWriter::new(&fast_key(PASSPHRASE), FailsOnce::default()).unwrap();
        let err = writer.write_all(&sample(CHUNK_LEN + 1)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::StorageFull);
        // The inner writer would take more now; the container is still dead.
        let err = writer.write_all(&sample(CHUNK_LEN + 1)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::StorageFull);
        assert!(matches!(
            writer.finish(),
            Err(BackupError::Io(err)) if err.kind() == io::ErrorKind::StorageFull
        ));
    }

    #[test]
    fn a_wrong_passphrase_fails_on_opening_before_any_read() {
        let (container, _) = chunked(2 * CHUNK_LEN + 10);
        let parsed = ParsedContainer::read(container.as_slice()).unwrap();
        assert!(matches!(
            parsed.open_with_passphrase("wrong passphrase!"),
            Err(BackupError::Decrypt)
        ));
    }

    #[test]
    fn a_container_in_the_unchunked_layout_is_refused() {
        // The layout before chunking: one seal over the whole archive, under
        // a 24-byte nonce, after a 57-byte header.
        use chacha20poly1305::aead::{Aead, Payload};
        use chacha20poly1305::XNonce;
        let key = fast_key(PASSPHRASE);
        let mut header = key.header(&[5u8; NONCE_PREFIX_LEN]).to_vec();
        header.extend_from_slice(&[5u8; 5]);
        let nonce = header[17 + SALT_LEN..].to_vec();
        let ciphertext = XChaCha20Poly1305::new((&key.key).into())
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: b"cave contents",
                    aad: &header,
                },
            )
            .unwrap();
        let mut container = header;
        container.extend_from_slice(&ciphertext);
        assert_refused(&container);
    }

    #[test]
    fn packed_cave_survives_encrypt_decrypt_restore() {
        let cave = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(cave.path().join(".granit")).unwrap();
        std::fs::write(cave.path().join("note.md"), "# A note\n").unwrap();
        std::fs::write(cave.path().join(".granit/config.yml"), "theme: default\n").unwrap();

        let cached = fast_key(PASSPHRASE);
        let packed = super::super::archive::pack_cave(cave.path(), Vec::new()).unwrap();
        let container = cached.encrypt(&packed).unwrap();

        // Fresh-machine path: passphrase only, restore into a new directory.
        let mut plaintext = Vec::new();
        ParsedContainer::read(container.as_slice())
            .unwrap()
            .open_with_passphrase(PASSPHRASE)
            .unwrap()
            .read_to_end(&mut plaintext)
            .unwrap();
        let target = tempfile::tempdir().unwrap();
        let restored = target.path().join("restored");
        super::super::restore::restore_to_new_dir(&plaintext, &restored).unwrap();
        assert_eq!(
            std::fs::read_to_string(restored.join("note.md")).unwrap(),
            "# A note\n"
        );
        assert_eq!(
            std::fs::read_to_string(restored.join(".granit/config.yml")).unwrap(),
            "theme: default\n"
        );
    }

    #[test]
    fn a_container_shorter_than_its_header_is_rejected() {
        assert!(matches!(
            ParsedContainer::read(b"GRNT".as_slice()),
            Err(BackupError::Decrypt)
        ));
    }

    #[test]
    fn a_tampered_kdf_cost_is_rejected_with_the_passphrase() {
        let mut container = fast_key(PASSPHRASE).encrypt(b"cave contents").unwrap();
        // Still in bounds, so it parses, but derives another key.
        container[5] ^= 1;
        let parsed = ParsedContainer::read(container.as_slice()).unwrap();
        assert!(matches!(
            parsed.open_with_passphrase(PASSPHRASE),
            Err(BackupError::Decrypt)
        ));
    }

    #[test]
    fn a_saved_passphrase_key_reloads() {
        let dir = tempfile::tempdir().unwrap();
        CachedKey::from_passphrase("a long enough passphrase")
            .unwrap()
            .save(dir.path())
            .unwrap();
        assert!(CachedKey::exists(dir.path()));

        let cached = CachedKey::load(dir.path()).unwrap();
        assert_eq!(cached.params, DEFAULT_KDF_PARAMS);
        // The cached key must match a fresh derivation from the stored salt.
        let rederived =
            CachedKey::derive("a long enough passphrase", cached.salt, cached.params).unwrap();
        assert_eq!(cached.key, rederived.key);
    }

    #[test]
    fn short_passphrases_are_rejected() {
        assert!(matches!(
            CachedKey::from_passphrase("short"),
            Err(BackupError::WeakPassphrase)
        ));
    }

    #[test]
    fn the_passphrase_length_counts_characters_not_bytes() {
        // Seven characters, fourteen bytes.
        assert!(matches!(
            CachedKey::from_passphrase("ååååååå"),
            Err(BackupError::WeakPassphrase)
        ));
    }

    #[test]
    fn missing_key_file_reports_passphrase_not_set() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            CachedKey::load(dir.path()),
            Err(BackupError::PassphraseNotSet)
        ));
    }

    #[test]
    fn corrupt_key_file_errors_and_is_never_regenerated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(KEY_FILE_NAME);
        std::fs::write(&path, "not a key file").unwrap();
        assert!(matches!(
            CachedKey::load(dir.path()),
            Err(BackupError::InvalidKeyFile(_))
        ));
        // The corrupt file must still be there, untouched.
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not a key file");
    }

    #[test]
    fn key_file_round_trips_through_parser() {
        let cached = fast_key(PASSPHRASE);
        let parsed: CachedKey = cached.key_file_contents().parse().unwrap();
        assert_eq!(parsed.key, cached.key);
        assert_eq!(parsed.salt, cached.salt);
        assert_eq!(parsed.params, cached.params);
    }

    #[test]
    fn a_key_file_in_the_v1_format_loads() {
        // Written out by hand, so a change to the writer cannot silently
        // change the format existing caves have on disk.
        let contents = format!(
            "GRANIT-BACKUP-KEY v1\nargon2id m=8 t=1 p=1\nsalt {}\nkey {}\n",
            BASE64.encode([7u8; SALT_LEN]),
            BASE64.encode([3u8; KEY_LEN]),
        );
        let parsed: CachedKey = contents.parse().unwrap();
        assert_eq!(parsed.key, [3u8; KEY_LEN]);
        assert_eq!(parsed.salt, [7u8; SALT_LEN]);
        assert_eq!(
            parsed.params,
            KdfParams {
                m_kib: 8,
                t: 1,
                p: 1
            }
        );
        assert_eq!(parsed.key_file_contents(), contents);
    }
}
