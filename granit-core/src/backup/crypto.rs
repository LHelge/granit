//! Passphrase-derived encryption for backup archives.
//!
//! Container format (all header fields unencrypted, header doubles as AEAD
//! associated data so it cannot be tampered with):
//!
//! ```text
//! bytes 0..4    magic  b"GRNT"
//! byte  4       format version (1)
//! bytes 5..9    Argon2 memory cost in KiB (u32 LE)
//! bytes 9..13   Argon2 iterations        (u32 LE)
//! bytes 13..17  Argon2 parallelism       (u32 LE)
//! bytes 17..33  Argon2 salt (16 bytes)
//! bytes 33..57  XChaCha20 nonce (24 bytes, random per backup)
//! bytes 57..    XChaCha20-Poly1305 ciphertext
//! ```
//!
//! The derived key is a [`CachedKey`], kept in `.granit/backup.key` together
//! with the salt and KDF parameters it was derived with, so archives always
//! record the parameters that actually produced the cached key. A cached
//! key encrypts; decrypting starts from a [`ParsedContainer`] (the header
//! read once, its KDF costs bounded), which either the cached key opens,
//! when its salt and parameters are the header's, or a passphrase does.

use std::path::{Path, PathBuf};
use std::str::FromStr;

use argon2::{Algorithm, Argon2, Params, Version};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use rand::RngCore;

use super::BackupError;

const MAGIC: &[u8; 4] = b"GRNT";
const FORMAT_VERSION: u8 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const KEY_LEN: usize = 32;
const HEADER_LEN: usize = 4 + 1 + 12 + SALT_LEN + NONCE_LEN;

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

    fn header(&self, nonce: &[u8; NONCE_LEN]) -> Vec<u8> {
        let mut header = Vec::with_capacity(HEADER_LEN);
        header.extend_from_slice(MAGIC);
        header.push(FORMAT_VERSION);
        header.extend_from_slice(&self.params.m_kib.to_le_bytes());
        header.extend_from_slice(&self.params.t.to_le_bytes());
        header.extend_from_slice(&self.params.p.to_le_bytes());
        header.extend_from_slice(&self.salt);
        header.extend_from_slice(nonce);
        header
    }

    /// Encrypt `plaintext` into a self-describing container (header +
    /// ciphertext).
    pub(crate) fn encrypt(&self, plaintext: &[u8]) -> Result<Vec<u8>, BackupError> {
        let mut nonce = [0u8; NONCE_LEN];
        rand::rng().fill_bytes(&mut nonce);
        let header = self.header(&nonce);

        let cipher = XChaCha20Poly1305::new((&self.key).into());
        let ciphertext = cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: plaintext,
                    aad: &header,
                },
            )
            .map_err(|_| BackupError::Encrypt)?;

        let mut container = header;
        container.extend_from_slice(&ciphertext);
        Ok(container)
    }

    /// Decrypt `container` with this key, or `None` when the key was derived
    /// with another salt or other KDF parameters than the header records (it
    /// cannot open the archive; the passphrase is needed).
    pub(crate) fn decrypt(
        &self,
        container: &ParsedContainer,
    ) -> Result<Option<Vec<u8>>, BackupError> {
        if container.salt != self.salt || container.params != self.params {
            return Ok(None);
        }
        container.open(&self.key).map(Some)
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

/// A container whose header has been read and whose KDF costs are within
/// bounds: the only thing that can be decrypted, by a [`CachedKey`] that
/// fits it or by the passphrase.
pub(crate) struct ParsedContainer<'a> {
    params: KdfParams,
    salt: [u8; SALT_LEN],
    nonce: &'a [u8],
    header: &'a [u8],
    ciphertext: &'a [u8],
}

impl<'a> TryFrom<&'a [u8]> for ParsedContainer<'a> {
    type Error = BackupError;

    /// Split a container into header fields and ciphertext. Fails as
    /// [`BackupError::Decrypt`] when it is not a container, and as
    /// [`BackupError::UnsupportedKdfParams`] when its costs are out of
    /// bounds.
    fn try_from(container: &'a [u8]) -> Result<Self, Self::Error> {
        if container.len() < HEADER_LEN || &container[..4] != MAGIC {
            return Err(BackupError::Decrypt);
        }
        if container[4] != FORMAT_VERSION {
            return Err(BackupError::Decrypt);
        }
        // In bounds after the length check above; a slice of the wrong length
        // reads as a container that does not decrypt.
        let read_u32 = |offset: usize| {
            container[offset..offset + 4]
                .try_into()
                .map(u32::from_le_bytes)
                .map_err(|_| BackupError::Decrypt)
        };
        let params = KdfParams {
            m_kib: read_u32(5)?,
            t: read_u32(9)?,
            p: read_u32(13)?,
        };
        params.checked()?;
        Ok(ParsedContainer {
            params,
            salt: container[17..17 + SALT_LEN]
                .try_into()
                .map_err(|_| BackupError::Decrypt)?,
            nonce: &container[17 + SALT_LEN..HEADER_LEN],
            header: &container[..HEADER_LEN],
            ciphertext: &container[HEADER_LEN..],
        })
    }
}

impl ParsedContainer<'_> {
    /// Decrypt using only the passphrase: the salt and KDF parameters come
    /// from the header, so this works on a machine that has never seen the
    /// cave. Deliberately slow (Argon2id).
    pub(crate) fn decrypt_with_passphrase(&self, passphrase: &str) -> Result<Vec<u8>, BackupError> {
        let derived = CachedKey::derive(passphrase, self.salt, self.params)?;
        self.open(&derived.key)
    }

    fn open(&self, key: &[u8; KEY_LEN]) -> Result<Vec<u8>, BackupError> {
        XChaCha20Poly1305::new(key.into())
            .decrypt(
                XNonce::from_slice(self.nonce),
                Payload {
                    msg: self.ciphertext,
                    aad: self.header,
                },
            )
            .map_err(|_| BackupError::Decrypt)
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
                ParsedContainer::try_from(container.as_slice()),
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

    #[test]
    fn encrypt_decrypt_round_trip_needs_only_the_passphrase() {
        let cached = fast_key(PASSPHRASE);
        let container = cached.encrypt(b"cave contents").unwrap();
        assert_eq!(&container[..4], MAGIC);
        let parsed = ParsedContainer::try_from(container.as_slice()).unwrap();
        let plain = parsed.decrypt_with_passphrase(PASSPHRASE).unwrap();
        assert_eq!(plain, b"cave contents");
    }

    #[test]
    fn the_cached_key_decrypts_a_container_it_made() {
        let cached = fast_key(PASSPHRASE);
        let container = cached.encrypt(b"cave contents").unwrap();
        let parsed = ParsedContainer::try_from(container.as_slice()).unwrap();
        assert_eq!(
            cached.decrypt(&parsed).unwrap().as_deref(),
            Some(b"cave contents".as_slice())
        );
    }

    #[test]
    fn a_key_cached_under_another_salt_does_not_fit() {
        let container = fast_key(PASSPHRASE).encrypt(b"cave contents").unwrap();
        let parsed = ParsedContainer::try_from(container.as_slice()).unwrap();
        let other = fast_key_with_salt(PASSPHRASE, [9u8; SALT_LEN]);
        assert!(other.decrypt(&parsed).unwrap().is_none());
    }

    #[test]
    fn packed_cave_survives_encrypt_decrypt_restore() {
        let cave = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(cave.path().join(".granit")).unwrap();
        std::fs::write(cave.path().join("note.md"), "# A note\n").unwrap();
        std::fs::write(cave.path().join(".granit/config.yml"), "theme: default\n").unwrap();

        let cached = fast_key(PASSPHRASE);
        let packed = super::super::archive::pack_cave(cave.path()).unwrap();
        let container = cached.encrypt(&packed).unwrap();

        // Fresh-machine path: passphrase only, restore into a new directory.
        let plaintext = ParsedContainer::try_from(container.as_slice())
            .unwrap()
            .decrypt_with_passphrase(PASSPHRASE)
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
    fn truncated_container_is_rejected() {
        assert!(matches!(
            ParsedContainer::try_from(b"GRNT".as_slice()),
            Err(BackupError::Decrypt)
        ));
    }

    #[test]
    fn wrong_passphrase_is_rejected() {
        let container = fast_key(PASSPHRASE).encrypt(b"cave contents").unwrap();
        let parsed = ParsedContainer::try_from(container.as_slice()).unwrap();
        assert!(matches!(
            parsed.decrypt_with_passphrase("wrong passphrase!"),
            Err(BackupError::Decrypt)
        ));
    }

    #[test]
    fn tampered_ciphertext_is_rejected() {
        let mut container = fast_key(PASSPHRASE).encrypt(b"cave contents").unwrap();
        let last = container.len() - 1;
        container[last] ^= 1;
        let parsed = ParsedContainer::try_from(container.as_slice()).unwrap();
        assert!(matches!(
            parsed.decrypt_with_passphrase(PASSPHRASE),
            Err(BackupError::Decrypt)
        ));
    }

    #[test]
    fn a_tampered_header_is_rejected() {
        let mut container = fast_key(PASSPHRASE).encrypt(b"cave contents").unwrap();
        // The header is covered as AEAD associated data.
        container[5] ^= 1;
        let parsed = ParsedContainer::try_from(container.as_slice()).unwrap();
        assert!(matches!(
            parsed.decrypt_with_passphrase(PASSPHRASE),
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
