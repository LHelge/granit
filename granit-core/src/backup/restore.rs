//! Filesystem side of restore: unpack a decrypted archive into a fresh
//! directory, or swap it in place of the current cave.
//!
//! The in-place path never modifies the original cave directory: the
//! archive is unpacked into a temporary sibling first, and only two
//! renames swap it into place, so a failure at any earlier step (disk
//! full included) leaves the cave untouched.

use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::crypto::{CachedKey, ParsedContainer};
use super::{archive, granit_dir, BackupError};

/// Check the downloaded container against the record's digest, then decrypt
/// it: silently with the cave's cached key when it fits the archive header,
/// with the passphrase otherwise. With neither, the caller must prompt
/// ([`BackupError::PassphraseRequired`]).
pub(crate) fn verify_and_decrypt(
    container: &[u8],
    expected_sha256_hex: &str,
    cached: Option<&CachedKey>,
    passphrase: Option<&str>,
) -> Result<Vec<u8>, BackupError> {
    if hex::encode(Sha256::digest(container)) != expected_sha256_hex {
        return Err(BackupError::ChecksumMismatch);
    }
    let parsed = ParsedContainer::read(container)?;
    let mut reader = match (cached.filter(|key| parsed.fits(key)), passphrase) {
        (Some(key), _) => parsed.open_with_key(key)?,
        (None, Some(passphrase)) => parsed.open_with_passphrase(passphrase)?,
        (None, None) => return Err(BackupError::PassphraseRequired),
    };
    let mut plaintext = Vec::new();
    reader.read_to_end(&mut plaintext)?;
    Ok(plaintext)
}

/// Unpack into `target`, which must be a nonexistent path or an empty
/// directory. Creates the directory (and parents) as needed.
pub(crate) fn restore_to_new_dir(plaintext: &[u8], target: &Path) -> Result<(), BackupError> {
    if target.exists() {
        if !target.is_dir() {
            return Err(BackupError::TargetNotEmpty);
        }
        if std::fs::read_dir(target)?.next().is_some() {
            return Err(BackupError::TargetNotEmpty);
        }
    } else {
        std::fs::create_dir_all(target)?;
    }
    archive::unpack_cave(plaintext, target)
}

/// Replace the cave at `cave_root` with the archive contents.
///
/// Unpacks into a hidden temporary sibling, carries over
/// `.granit/backup.key` (excluded from archives by design), then renames
/// the old cave to `<name>.pre-restore-<timestamp>` and moves the new tree
/// into place. Returns the pre-restore path — the old contents are left
/// there as the user's escape hatch.
pub(crate) fn restore_in_place(plaintext: &[u8], cave_root: &Path) -> Result<PathBuf, BackupError> {
    let no_staging_dir = || BackupError::NoStagingDir(cave_root.to_path_buf());
    let parent = cave_root.parent().ok_or_else(no_staging_dir)?;
    let name = cave_root
        .file_name()
        .ok_or_else(no_staging_dir)?
        .to_string_lossy()
        .into_owned();

    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let temp = parent.join(format!(".{name}.restore-tmp-{stamp}"));
    let pre_restore = parent.join(format!("{name}.pre-restore-{stamp}"));
    if temp.exists() || pre_restore.exists() {
        let in_the_way = if temp.exists() { temp } else { pre_restore };
        return Err(BackupError::StagingExists(in_the_way));
    }

    let staged = (|| -> Result<(), BackupError> {
        std::fs::create_dir(&temp)?;
        archive::unpack_cave(plaintext, &temp)?;
        let key_file = CachedKey::path(&granit_dir(cave_root));
        if key_file.is_file() {
            let target_granit = granit_dir(&temp);
            std::fs::create_dir_all(&target_granit)?;
            std::fs::copy(&key_file, CachedKey::path(&target_granit))?;
        }
        Ok(())
    })();
    if let Err(err) = staged {
        let _ = std::fs::remove_dir_all(&temp);
        return Err(err);
    }

    std::fs::rename(cave_root, &pre_restore)?;
    if let Err(err) = std::fs::rename(&temp, cave_root) {
        // Put the original cave back so a failed swap loses nothing.
        let _ = std::fs::rename(&pre_restore, cave_root);
        let _ = std::fs::remove_dir_all(&temp);
        return Err(err.into());
    }
    Ok(pre_restore)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::archive::pack_cave;
    use crate::backup::crypto::{fast_key, fast_key_with_salt};

    const PASSPHRASE: &str = "correct horse battery";

    fn packed_fixture() -> (tempfile::TempDir, Vec<u8>) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".granit")).unwrap();
        std::fs::create_dir_all(root.join("empty-folder")).unwrap();
        std::fs::write(root.join("note.md"), "# A note\n").unwrap();
        std::fs::write(root.join(".granit/config.yml"), "theme: default\n").unwrap();
        let archive = pack_cave(root, Vec::new()).unwrap();
        (dir, archive)
    }

    /// A container made with [`fast_key`], and its digest.
    fn encrypted_fixture() -> (Vec<u8>, String) {
        let container = fast_key(PASSPHRASE).encrypt(b"cave contents").unwrap();
        let sha = hex::encode(Sha256::digest(&container));
        (container, sha)
    }

    /// A key cached under another salt than the fixture's container.
    fn mismatched_key() -> CachedKey {
        fast_key_with_salt(PASSPHRASE, [9u8; 16])
    }

    #[test]
    fn bytes_that_do_not_match_the_digest_are_refused_before_decrypting() {
        let (_, sha) = encrypted_fixture();
        assert!(matches!(
            verify_and_decrypt(b"tampered", &sha, Some(&fast_key(PASSPHRASE)), None),
            Err(BackupError::ChecksumMismatch)
        ));
    }

    #[test]
    fn a_fitting_cached_key_decrypts_without_the_passphrase() {
        let (container, sha) = encrypted_fixture();
        assert_eq!(
            verify_and_decrypt(&container, &sha, Some(&fast_key(PASSPHRASE)), None).unwrap(),
            b"cave contents"
        );
    }

    #[test]
    fn a_cached_key_that_does_not_fit_asks_for_the_passphrase() {
        let (container, sha) = encrypted_fixture();
        assert!(matches!(
            verify_and_decrypt(&container, &sha, Some(&mismatched_key()), None),
            Err(BackupError::PassphraseRequired)
        ));
    }

    #[test]
    fn a_cached_key_that_does_not_fit_falls_back_to_the_passphrase() {
        let (container, sha) = encrypted_fixture();
        assert_eq!(
            verify_and_decrypt(&container, &sha, Some(&mismatched_key()), Some(PASSPHRASE))
                .unwrap(),
            b"cave contents"
        );
    }

    #[test]
    fn with_no_cached_key_and_no_passphrase_the_caller_must_prompt() {
        let (container, sha) = encrypted_fixture();
        assert!(matches!(
            verify_and_decrypt(&container, &sha, None, None),
            Err(BackupError::PassphraseRequired)
        ));
    }

    #[test]
    fn with_no_cached_key_a_wrong_passphrase_fails_to_decrypt() {
        let (container, sha) = encrypted_fixture();
        assert!(matches!(
            verify_and_decrypt(&container, &sha, None, Some("wrong passphrase!")),
            Err(BackupError::Decrypt)
        ));
    }

    /// Append an entry whose name is written into the header as is, since
    /// `tar::Builder` refuses `..` and absolute names.
    fn append_raw<W: std::io::Write>(builder: &mut tar::Builder<W>, name: &[u8], data: &[u8]) {
        let mut header = tar::Header::new_gnu();
        header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name);
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append(&header, data).unwrap();
    }

    /// A tar.zst archive that tries to write into `outside` three ways: a
    /// `..` entry, an absolute path, and a file through a symlink.
    fn hostile_archive(outside: &Path) -> Vec<u8> {
        let mut builder = tar::Builder::new(zstd::Encoder::new(Vec::new(), 3).unwrap());
        append_raw(&mut builder, b"../outside/dotdot", b"bad");
        let absolute = outside.join("absolute");
        append_raw(&mut builder, absolute.to_string_lossy().as_bytes(), b"bad");
        let mut link = tar::Header::new_gnu();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_size(0);
        link.set_mode(0o777);
        builder.append_link(&mut link, "link", outside).unwrap();
        append_raw(&mut builder, b"link/through-link", b"bad");
        builder.into_inner().unwrap().finish().unwrap()
    }

    /// A parent folder holding an empty `outside` folder beside the target.
    fn hostile_fixture() -> (tempfile::TempDir, PathBuf, Vec<u8>) {
        let parent = tempfile::tempdir().unwrap();
        let outside = parent.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        let archive = hostile_archive(&outside);
        (parent, outside, archive)
    }

    fn assert_empty(dir: &Path) {
        let entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert!(
            entries.is_empty(),
            "written outside the target: {entries:?}"
        );
    }

    #[test]
    fn a_hostile_archive_writes_nothing_outside_a_new_folder() {
        let (parent, outside, archive) = hostile_fixture();
        let target = parent.path().join("restored");
        // It may fail part-way; what matters is where it wrote.
        let _ = restore_to_new_dir(&archive, &target);
        assert_empty(&outside);
        assert!(!parent.path().join("dotdot").exists());
    }

    #[test]
    fn a_hostile_archive_writes_nothing_outside_the_cave_in_place() {
        let (parent, outside, archive) = hostile_fixture();
        let cave = parent.path().join("cave");
        std::fs::create_dir(&cave).unwrap();
        let _ = restore_in_place(&archive, &cave);
        assert_empty(&outside);
        assert!(!parent.path().join("dotdot").exists());
    }

    #[test]
    fn restores_into_nonexistent_and_empty_dirs() {
        let (_src, archive) = packed_fixture();

        let parent = tempfile::tempdir().unwrap();
        let fresh = parent.path().join("restored");
        restore_to_new_dir(&archive, &fresh).unwrap();
        assert_eq!(
            std::fs::read_to_string(fresh.join("note.md")).unwrap(),
            "# A note\n"
        );
        assert!(fresh.join("empty-folder").is_dir());

        let empty = tempfile::tempdir().unwrap();
        restore_to_new_dir(&archive, empty.path()).unwrap();
        assert!(empty.path().join("note.md").is_file());
    }

    #[test]
    fn refuses_nonempty_target() {
        let (_src, archive) = packed_fixture();
        let target = tempfile::tempdir().unwrap();
        std::fs::write(target.path().join("existing.txt"), "keep me").unwrap();
        assert!(matches!(
            restore_to_new_dir(&archive, target.path()),
            Err(BackupError::TargetNotEmpty)
        ));
        // The existing contents are untouched.
        assert_eq!(
            std::fs::read_to_string(target.path().join("existing.txt")).unwrap(),
            "keep me"
        );
    }

    #[test]
    fn in_place_swap_preserves_key_and_old_contents() {
        let (_src, archive) = packed_fixture();

        let parent = tempfile::tempdir().unwrap();
        let cave = parent.path().join("my-cave");
        std::fs::create_dir_all(cave.join(".granit")).unwrap();
        std::fs::write(cave.join("old-note.md"), "# Old\n").unwrap();
        std::fs::write(cave.join(".granit/backup.key"), "KEYFILE").unwrap();

        let pre_restore = restore_in_place(&archive, &cave).unwrap();

        // New contents are in place, with the key carried over.
        assert_eq!(
            std::fs::read_to_string(cave.join("note.md")).unwrap(),
            "# A note\n"
        );
        assert!(!cave.join("old-note.md").exists());
        assert_eq!(
            std::fs::read_to_string(cave.join(".granit/backup.key")).unwrap(),
            "KEYFILE"
        );

        // The old cave survives untouched at the returned path.
        assert!(pre_restore.starts_with(parent.path()));
        assert_eq!(
            std::fs::read_to_string(pre_restore.join("old-note.md")).unwrap(),
            "# Old\n"
        );
        assert_eq!(
            std::fs::read_to_string(pre_restore.join(".granit/backup.key")).unwrap(),
            "KEYFILE"
        );
    }

    #[test]
    fn in_place_restore_of_a_cave_without_a_parent_folder_is_refused() {
        let (_src, archive) = packed_fixture();
        let root = Path::new("/");
        let err = restore_in_place(&archive, root).unwrap_err();
        assert!(
            matches!(&err, BackupError::NoStagingDir(path) if path == root),
            "{err:?}"
        );
    }

    #[test]
    fn corrupt_archive_leaves_cave_untouched() {
        let parent = tempfile::tempdir().unwrap();
        let cave = parent.path().join("my-cave");
        std::fs::create_dir_all(&cave).unwrap();
        std::fs::write(cave.join("old-note.md"), "# Old\n").unwrap();

        assert!(restore_in_place(b"not a zstd stream", &cave).is_err());

        assert_eq!(
            std::fs::read_to_string(cave.join("old-note.md")).unwrap(),
            "# Old\n"
        );
        // No staging or pre-restore leftovers.
        let siblings: Vec<_> = std::fs::read_dir(parent.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(siblings, vec![std::ffi::OsString::from("my-cave")]);
    }
}
