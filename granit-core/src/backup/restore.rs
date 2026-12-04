//! Filesystem side of restore: unpack an opened archive into a fresh
//! directory, or stage it beside the current cave and swap it in.
//!
//! The archive streams from its temporary file of ciphertext through the
//! decrypting reader, zstd and tar ([`OpenedArchive::unpack_into`]), so
//! unpacking starts before the whole archive has authenticated: a chunk
//! that fails, or a cut-off tail, shows only at the end. So neither path
//! unpacks into its target. Each unpacks into a staging folder, and only
//! once the last chunk has authenticated and the tar stream has ended
//! cleanly is the result moved into place; on any failure (a tampered or
//! cut archive, a full disk) the staging folder is removed and the target
//! is as it was. Plaintext is written only inside the target or its
//! staging folder.
//!
//! - **New folder** ([`restore_to_new_dir`]): the staging folder is a
//!   hidden `.granit-restore-<timestamp>` folder inside the target, which
//!   must be empty, so the result is on the target's own disk (even when
//!   the target is a mount point) and moves into place entry by entry with
//!   renames. A target that did not exist is created, and removed again on
//!   failure. Such a folder left behind by a restore that never finished
//!   (the app was killed) is stale: a target holding nothing else counts as
//!   empty, and the folder is removed first.
//! - **In place**: two steps, so that the caller can keep the cave open
//!   through the long one. [`stage_in_place`] unpacks into a hidden sibling
//!   of the cave, `.<cave>.restore-tmp-<timestamp>`, without touching the
//!   cave, into a [`StagedRestore`], the only thing that can be swapped in;
//!   [`StagedRestore::swap`] then renames the cave to
//!   `<cave>.pre-restore-<timestamp>` and the staging folder into its
//!   place. The original cave directory is never modified. A staging
//!   sibling left behind by a restore that never finished has another
//!   timestamp, so it is not in the way and is left alone: deleting a
//!   folder beside the user's cave that may belong to a restore running in
//!   another Granit is not this module's call.

use std::ffi::OsString;
use std::fs::DirEntry;
use std::path::{Path, PathBuf};

use super::crypto::CachedKey;
use super::fetched::OpenedArchive;
use super::{granit_dir, BackupError};

/// The name of a restore's staging folder inside a new-folder target.
const STAGING_PREFIX: &str = ".granit-restore-";

/// The timestamp in staging and pre-restore folder names.
fn stamp() -> impl std::fmt::Display {
    chrono::Local::now().format("%Y%m%d-%H%M%S")
}

/// Unpack into `target`, which must be a nonexistent path or an empty
/// directory (stale staging folders aside). Creates the directory (and
/// parents) as needed. On failure the target is left empty, and removed if
/// this created it.
pub(crate) fn restore_to_new_dir(archive: OpenedArchive, target: &Path) -> Result<(), BackupError> {
    let created = if target.exists() {
        if !target.is_dir() {
            return Err(BackupError::TargetNotEmpty);
        }
        let mut stale = Vec::new();
        for entry in std::fs::read_dir(target)? {
            let entry = entry?;
            if !is_stale_staging(&entry)? {
                return Err(BackupError::TargetNotEmpty);
            }
            stale.push(entry.path());
        }
        for folder in stale {
            log::info!(
                "Removing a staging folder an unfinished restore left: {}",
                folder.display()
            );
            std::fs::remove_dir_all(folder)?;
        }
        false
    } else {
        std::fs::create_dir_all(target)?;
        true
    };

    let staging = target.join(format!("{STAGING_PREFIX}{}", stamp()));
    let restored = (|| -> Result<(), BackupError> {
        std::fs::create_dir(&staging)?;
        archive.unpack_into(&staging)?;
        move_entries(&staging, target)
    })();
    match restored {
        Ok(()) => {
            if let Err(err) = std::fs::remove_dir(&staging) {
                log::warn!(
                    "Could not remove the empty staging folder {}: {err}",
                    staging.display()
                );
            }
            Ok(())
        }
        Err(err) => {
            let _ = std::fs::remove_dir_all(&staging);
            if created {
                let _ = std::fs::remove_dir(target);
            }
            Err(err)
        }
    }
}

/// Whether `entry` of a new-folder target is a staging folder a restore
/// left behind: a real folder (not a link) with the staging name.
fn is_stale_staging(entry: &DirEntry) -> Result<bool, BackupError> {
    Ok(entry.file_type()?.is_dir()
        && entry
            .file_name()
            .to_string_lossy()
            .starts_with(STAGING_PREFIX))
}

/// Move every entry of `from` into `to`, on the same disk. If one cannot
/// be moved, those already moved go back, so `to` is as it was.
fn move_entries(from: &Path, to: &Path) -> Result<(), BackupError> {
    let names = std::fs::read_dir(from)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<Result<Vec<OsString>, _>>()?;
    for (index, name) in names.iter().enumerate() {
        if let Err(err) = std::fs::rename(from.join(name), to.join(name)) {
            for moved in names[..index].iter().rev() {
                let _ = std::fs::rename(to.join(moved), from.join(moved));
            }
            return Err(err.into());
        }
    }
    Ok(())
}

/// Unpack the archive whole beside the cave at `cave_root`, into a hidden
/// sibling. The cave itself is not touched, so it may stay open meanwhile.
/// On failure nothing is left beside it.
pub(crate) fn stage_in_place(
    archive: OpenedArchive,
    cave_root: &Path,
) -> Result<StagedRestore, BackupError> {
    let no_staging_dir = || BackupError::NoStagingDir(cave_root.to_path_buf());
    let parent = cave_root.parent().ok_or_else(no_staging_dir)?;
    let name = cave_root
        .file_name()
        .ok_or_else(no_staging_dir)?
        .to_string_lossy()
        .into_owned();

    let stamp = stamp();
    let staging = parent.join(format!(".{name}.restore-tmp-{stamp}"));
    let pre_restore = parent.join(format!("{name}.pre-restore-{stamp}"));
    if staging.exists() || pre_restore.exists() {
        let in_the_way = if staging.exists() {
            staging
        } else {
            pre_restore
        };
        return Err(BackupError::StagingExists(in_the_way));
    }

    std::fs::create_dir(&staging)?;
    // From here, dropping it on an error removes the staging folder.
    let staged = StagedRestore {
        cave_root: cave_root.to_path_buf(),
        staging,
        pre_restore,
        swapped: false,
    };
    archive.unpack_into(&staged.staging)?;
    Ok(staged)
}

/// A restored cave unpacked whole and authenticated beside the cave it
/// replaces: the only thing [`swap`](Self::swap) takes. Dropped without
/// being swapped in, its staging folder is removed (blocking: drop it off
/// the async runtime, as [`Self::discard`] says).
pub(crate) struct StagedRestore {
    cave_root: PathBuf,
    staging: PathBuf,
    pre_restore: PathBuf,
    swapped: bool,
}

impl StagedRestore {
    /// Carry the cave's `.granit/backup.key` (excluded from archives by
    /// design) over into the staged tree, then rename the cave to
    /// `<name>.pre-restore-<timestamp>` and the staged tree into its place.
    /// Called once the cave is closed, so the key carried over is the
    /// latest, even one set while the archive was unpacking. Returns the
    /// pre-restore path — the old contents are left there as the user's
    /// escape hatch. On failure the cave is where it was and the staging
    /// folder is removed.
    pub(crate) fn swap(mut self) -> Result<PathBuf, BackupError> {
        if self.pre_restore.exists() {
            return Err(BackupError::StagingExists(self.pre_restore.clone()));
        }
        let key_file = CachedKey::path(&granit_dir(&self.cave_root));
        if key_file.is_file() {
            let staged_granit = granit_dir(&self.staging);
            std::fs::create_dir_all(&staged_granit)?;
            std::fs::copy(&key_file, CachedKey::path(&staged_granit))?;
        }
        std::fs::rename(&self.cave_root, &self.pre_restore)?;
        if let Err(err) = std::fs::rename(&self.staging, &self.cave_root) {
            // Put the original cave back so a failed swap loses nothing.
            let _ = std::fs::rename(&self.pre_restore, &self.cave_root);
            return Err(err.into());
        }
        self.swapped = true;
        Ok(self.pre_restore.clone())
    }

    /// Give the restore up and remove the staging folder. Blocking.
    pub(crate) fn discard(self) {}

    /// Where the cave will be kept, for a test to get in the way of.
    #[cfg(test)]
    pub(crate) fn pre_restore(&self) -> &Path {
        &self.pre_restore
    }
}

impl Drop for StagedRestore {
    fn drop(&mut self) {
        if !self.swapped {
            if let Err(err) = std::fs::remove_dir_all(&self.staging) {
                log::warn!(
                    "Could not remove the restore's staging folder {}: {err}",
                    self.staging.display()
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::archive::pack_cave;
    use crate::backup::crypto::{fast_key, SEALED_CHUNK_LEN};
    use crate::backup::fetched::opened;

    const PASSPHRASE: &str = "correct horse battery";

    /// `plaintext` encrypted with the test key.
    fn sealed(plaintext: &[u8]) -> Vec<u8> {
        fast_key(PASSPHRASE).encrypt(plaintext).unwrap()
    }

    /// `container` opened with the test key, as a downloaded archive.
    fn open(container: &[u8]) -> OpenedArchive {
        opened(container, &fast_key(PASSPHRASE))
    }

    /// Both in-place steps.
    fn restore_in_place(archive: OpenedArchive, cave: &Path) -> Result<PathBuf, BackupError> {
        stage_in_place(archive, cave)?.swap()
    }

    /// A container of a small cave.
    fn packed_fixture() -> (tempfile::TempDir, Vec<u8>) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".granit")).unwrap();
        std::fs::create_dir_all(root.join("empty-folder")).unwrap();
        std::fs::write(root.join("note.md"), "# A note\n").unwrap();
        std::fs::write(root.join(".granit/config.yml"), "theme: default\n").unwrap();
        let archive = pack_cave(root, Vec::new()).unwrap();
        (dir, sealed(&archive))
    }

    /// A container of a cave of incompressible noise spanning many chunks,
    /// whose last file is a note.
    fn large_container() -> Vec<u8> {
        use rand::RngCore;
        let cave = tempfile::tempdir().unwrap();
        let mut noise = vec![0u8; 8 * SEALED_CHUNK_LEN];
        rand::rng().fill_bytes(&mut noise);
        std::fs::write(cave.path().join("a.bin"), noise).unwrap();
        std::fs::write(cave.path().join("z.md"), "# Last\n").unwrap();
        sealed(&pack_cave(cave.path(), Vec::new()).unwrap())
    }

    /// Append an entry whose name (and link name) is written into the
    /// header as is, since `tar::Builder` refuses `..` and absolute names.
    fn append_raw<W: std::io::Write>(
        builder: &mut tar::Builder<W>,
        kind: tar::EntryType,
        name: &[u8],
        link: &[u8],
        data: &[u8],
    ) {
        let mut header = tar::Header::new_gnu();
        let gnu = header.as_gnu_mut().unwrap();
        gnu.name[..name.len()].copy_from_slice(name);
        gnu.linkname[..link.len()].copy_from_slice(link);
        header.set_entry_type(kind);
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append(&header, data).unwrap();
    }

    fn append_file<W: std::io::Write>(builder: &mut tar::Builder<W>, name: &[u8]) {
        append_raw(builder, tar::EntryType::Regular, name, b"", b"bad");
    }

    /// Writes the entries of one attack into an archive.
    type Attack = Box<dyn Fn(&mut tar::Builder<zstd::Encoder<'static, Vec<u8>>>)>;

    /// The ways an archive tries to write into the `outside` folder or over
    /// `secret.txt` in `parent`, beside the target, each an encrypted
    /// tar.zst archive of its own (tar stops at the first entry it refuses,
    /// so one archive would test only its first attack). Relative ones climb
    /// from the depth of either restore's staging folder: the new folder's
    /// is two levels below the parent (`<target>/.granit-restore-*`), the
    /// in-place one's one level (`.<cave>.restore-tmp-*`).
    fn hostile_archives(parent: &Path) -> Vec<(String, Vec<u8>)> {
        use tar::EntryType::{Link, Symlink};
        let outside = parent.join("outside").to_string_lossy().into_owned();
        let secret = parent.join("secret.txt").to_string_lossy().into_owned();
        let mut attacks: Vec<(String, Attack)> = Vec::new();
        for up in ["..", "../.."] {
            attacks.push((
                format!("{up} entry"),
                Box::new(move |b| append_file(b, format!("{up}/outside/dotdot").as_bytes())),
            ));
        }
        let absolute = format!("{outside}/absolute");
        attacks.push((
            "absolute entry".into(),
            Box::new(move |b| append_file(b, absolute.as_bytes())),
        ));
        for target in [outside.clone(), "../outside".into(), "../../outside".into()] {
            attacks.push((
                format!("write through a symlink to {target}"),
                Box::new(move |b| {
                    append_raw(b, Symlink, b"link", target.as_bytes(), b"");
                    append_file(b, b"link/through");
                }),
            ));
        }
        for target in [
            secret.clone(),
            "../secret.txt".into(),
            "../../secret.txt".into(),
        ] {
            attacks.push((
                format!("write over a hard link to {target}"),
                Box::new(move |b| {
                    append_raw(b, Link, b"hard", target.as_bytes(), b"");
                    append_file(b, b"hard");
                }),
            ));
        }
        attacks
            .into_iter()
            .map(|(name, attack)| {
                let mut builder = tar::Builder::new(zstd::Encoder::new(Vec::new(), 3).unwrap());
                attack(&mut builder);
                (
                    name,
                    sealed(&builder.into_inner().unwrap().finish().unwrap()),
                )
            })
            .collect()
    }

    /// A parent folder holding an empty `outside` folder and `secret.txt`.
    fn hostile_parent() -> tempfile::TempDir {
        let parent = tempfile::tempdir().unwrap();
        std::fs::create_dir(parent.path().join("outside")).unwrap();
        std::fs::write(parent.path().join("secret.txt"), "secret").unwrap();
        parent
    }

    /// How many hostile archives there are, to run each in a fresh parent.
    fn hostile_count() -> usize {
        hostile_archives(Path::new("/nowhere")).len()
    }

    /// Nothing was written outside the target: `outside` is empty, the
    /// secret is as it was and has no second name, and the parent holds
    /// only what it held plus `allowed`.
    fn assert_nothing_escaped(parent: &Path, attack: &str, allowed: impl Fn(&str) -> bool) {
        let outside = names_in(&parent.join("outside"));
        assert!(outside.is_empty(), "{attack}: wrote {outside:?}");
        let secret = parent.join("secret.txt");
        assert_eq!(
            std::fs::read_to_string(&secret).unwrap(),
            "secret",
            "{attack}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let links = std::fs::metadata(&secret).unwrap().nlink();
            assert_eq!(links, 1, "{attack}: the secret got another name");
        }
        for name in names_in(parent) {
            let name = name.to_string_lossy();
            assert!(
                name == "outside" || name == "secret.txt" || allowed(&name),
                "{attack}: written beside the target: {name}"
            );
        }
    }

    fn names_in(dir: &Path) -> Vec<OsString> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    }

    fn assert_empty(dir: &Path) {
        let entries = names_in(dir);
        assert!(entries.is_empty(), "left behind: {entries:?}");
    }

    #[test]
    fn a_hostile_archive_writes_nothing_outside_a_new_folder() {
        for index in 0..hostile_count() {
            let parent = hostile_parent();
            let (attack, archive) = hostile_archives(parent.path()).swap_remove(index);
            let target = parent.path().join("restored");
            // It may fail part-way; what matters is where it wrote.
            let result = restore_to_new_dir(open(&archive), &target);
            let attack = format!("{attack} ({result:?})");
            assert_nothing_escaped(parent.path(), &attack, |name| name == "restored");
            if target.exists() {
                assert!(
                    !names_in(&target)
                        .iter()
                        .any(|name| name.to_string_lossy().starts_with(STAGING_PREFIX)),
                    "{attack}: a staging folder is left"
                );
            }
        }
    }

    #[test]
    fn a_hostile_archive_writes_nothing_outside_the_cave_in_place() {
        for index in 0..hostile_count() {
            let parent = hostile_parent();
            let (attack, archive) = hostile_archives(parent.path()).swap_remove(index);
            let cave = parent.path().join("cave");
            std::fs::create_dir(&cave).unwrap();
            let result = restore_in_place(open(&archive), &cave);
            let attack = format!("{attack} ({result:?})");
            assert_nothing_escaped(parent.path(), &attack, |name| {
                name == "cave" || name.starts_with("cave.pre-restore-")
            });
        }
    }

    #[test]
    fn restores_into_a_nonexistent_folder() {
        let (_src, archive) = packed_fixture();
        let parent = tempfile::tempdir().unwrap();
        let fresh = parent.path().join("restored");
        restore_to_new_dir(open(&archive), &fresh).unwrap();
        assert_eq!(
            std::fs::read_to_string(fresh.join("note.md")).unwrap(),
            "# A note\n"
        );
        assert!(fresh.join("empty-folder").is_dir());
        assert_eq!(
            names_in(&fresh),
            [".granit", "empty-folder", "note.md"].map(OsString::from),
            "no staging folder is left behind"
        );
    }

    #[test]
    fn restores_into_an_empty_folder() {
        let (_src, archive) = packed_fixture();
        let empty = tempfile::tempdir().unwrap();
        restore_to_new_dir(open(&archive), empty.path()).unwrap();
        assert!(empty.path().join("note.md").is_file());
        assert_eq!(names_in(empty.path()).len(), 3, "no staging folder");
    }

    #[test]
    fn a_folder_holding_only_a_stale_staging_folder_counts_as_empty() {
        let (_src, archive) = packed_fixture();
        let target = tempfile::tempdir().unwrap();
        let stale = target.path().join(".granit-restore-20000101-000000");
        std::fs::create_dir_all(stale.join("half")).unwrap();
        std::fs::write(stale.join("half/note.md"), "half unpacked").unwrap();

        restore_to_new_dir(open(&archive), target.path()).unwrap();

        assert_eq!(
            names_in(target.path()),
            [".granit", "empty-folder", "note.md"].map(OsString::from),
            "the stale staging folder is gone"
        );
    }

    #[test]
    fn a_stale_staging_folder_beside_other_files_does_not_make_a_folder_empty() {
        let (_src, archive) = packed_fixture();
        let target = tempfile::tempdir().unwrap();
        let stale = target.path().join(".granit-restore-20000101-000000");
        std::fs::create_dir(&stale).unwrap();
        std::fs::write(target.path().join("existing.txt"), "keep me").unwrap();
        assert!(matches!(
            restore_to_new_dir(open(&archive), target.path()),
            Err(BackupError::TargetNotEmpty)
        ));
        assert!(stale.is_dir(), "nothing was removed");
    }

    #[test]
    fn a_file_named_like_a_staging_folder_is_not_stale() {
        let (_src, archive) = packed_fixture();
        let target = tempfile::tempdir().unwrap();
        let file = target.path().join(".granit-restore-notes");
        std::fs::write(&file, "mine").unwrap();
        assert!(matches!(
            restore_to_new_dir(open(&archive), target.path()),
            Err(BackupError::TargetNotEmpty)
        ));
        assert!(file.is_file());
    }

    #[test]
    fn refuses_nonempty_target() {
        let (_src, archive) = packed_fixture();
        let target = tempfile::tempdir().unwrap();
        std::fs::write(target.path().join("existing.txt"), "keep me").unwrap();
        assert!(matches!(
            restore_to_new_dir(open(&archive), target.path()),
            Err(BackupError::TargetNotEmpty)
        ));
        // The existing contents are untouched.
        assert_eq!(
            std::fs::read_to_string(target.path().join("existing.txt")).unwrap(),
            "keep me"
        );
    }

    /// `container` with a bit flipped in a chunk near its middle.
    fn with_a_corrupt_middle_chunk(mut container: Vec<u8>) -> Vec<u8> {
        let middle = container.len() / 2;
        container[middle] ^= 1;
        container
    }

    /// `container` without its last chunk, cut at a chunk boundary.
    fn without_the_last_chunk(container: &[u8]) -> Vec<u8> {
        let header = crate::backup::crypto::HEADER_LEN;
        let chunks = (container.len() - header).div_ceil(SEALED_CHUNK_LEN);
        container[..header + (chunks - 1) * SEALED_CHUNK_LEN].to_vec()
    }

    #[test]
    fn a_corrupt_middle_chunk_leaves_an_empty_target_empty() {
        let container = with_a_corrupt_middle_chunk(large_container());
        let target = tempfile::tempdir().unwrap();
        let err = restore_to_new_dir(open(&container), target.path()).unwrap_err();
        assert!(matches!(err, BackupError::Decrypt), "{err:?}");
        assert_empty(target.path());
    }

    #[test]
    fn a_truncated_archive_removes_the_target_it_created() {
        let container = without_the_last_chunk(&large_container());
        let parent = tempfile::tempdir().unwrap();
        let target = parent.path().join("restored");
        let err = restore_to_new_dir(open(&container), &target).unwrap_err();
        assert!(matches!(err, BackupError::Decrypt), "{err:?}");
        assert_empty(parent.path());
    }

    /// A cave with an old note and a cached key, in a parent of its own.
    fn existing_cave() -> (tempfile::TempDir, PathBuf) {
        let parent = tempfile::tempdir().unwrap();
        let cave = parent.path().join("my-cave");
        std::fs::create_dir_all(cave.join(".granit")).unwrap();
        std::fs::write(cave.join("old-note.md"), "# Old\n").unwrap();
        std::fs::write(cave.join(".granit/backup.key"), "KEYFILE").unwrap();
        (parent, cave)
    }

    /// The cave of [`existing_cave`] is as it was, with nothing beside it.
    fn assert_cave_untouched(parent: &Path, cave: &Path) {
        assert_eq!(
            std::fs::read_to_string(cave.join("old-note.md")).unwrap(),
            "# Old\n"
        );
        assert_eq!(
            names_in(cave),
            [".granit", "old-note.md"].map(OsString::from)
        );
        assert_eq!(names_in(parent), [OsString::from("my-cave")]);
    }

    #[test]
    fn in_place_swap_preserves_key_and_old_contents() {
        let (_src, archive) = packed_fixture();
        let (parent, cave) = existing_cave();

        let pre_restore = restore_in_place(open(&archive), &cave).unwrap();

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
    fn staging_in_place_leaves_the_cave_as_it_is() {
        let (_src, archive) = packed_fixture();
        let (parent, cave) = existing_cave();
        let staged = stage_in_place(open(&archive), &cave).unwrap();
        assert_eq!(
            names_in(&cave),
            [".granit", "old-note.md"].map(OsString::from)
        );
        assert_eq!(names_in(parent.path()).len(), 2, "the cave and its staging");
        staged.discard();
        assert_cave_untouched(parent.path(), &cave);
    }

    #[test]
    fn a_key_set_while_the_archive_unpacked_comes_along_into_the_restored_cave() {
        let (_src, archive) = packed_fixture();
        let (_parent, cave) = existing_cave();
        let staged = stage_in_place(open(&archive), &cave).unwrap();
        // The passphrase changes while the restore runs.
        std::fs::write(cave.join(".granit/backup.key"), "NEWER KEYFILE").unwrap();

        let pre_restore = staged.swap().unwrap();

        assert_eq!(
            std::fs::read_to_string(cave.join(".granit/backup.key")).unwrap(),
            "NEWER KEYFILE"
        );
        assert!(pre_restore.join(".granit/backup.key").is_file());
    }

    #[test]
    fn a_swap_with_its_pre_restore_folder_taken_leaves_the_cave_and_no_staging() {
        let (_src, archive) = packed_fixture();
        let (parent, cave) = existing_cave();
        let staged = stage_in_place(open(&archive), &cave).unwrap();
        std::fs::create_dir(staged.pre_restore()).unwrap();
        let taken = staged.pre_restore().to_path_buf();

        let err = staged.swap().unwrap_err();

        assert!(
            matches!(&err, BackupError::StagingExists(path) if *path == taken),
            "{err:?}"
        );
        std::fs::remove_dir(&taken).unwrap();
        assert_cave_untouched(parent.path(), &cave);
    }

    #[test]
    fn a_stale_staging_sibling_is_not_in_the_way_and_is_left_alone() {
        let (_src, archive) = packed_fixture();
        let (parent, cave) = existing_cave();
        let stale = parent.path().join(".my-cave.restore-tmp-20000101-000000");
        std::fs::create_dir(&stale).unwrap();

        restore_in_place(open(&archive), &cave).unwrap();

        assert!(cave.join("note.md").is_file());
        assert!(stale.is_dir());
    }

    #[test]
    fn in_place_restore_of_a_cave_without_a_parent_folder_is_refused() {
        let (_src, archive) = packed_fixture();
        let root = Path::new("/");
        let err = stage_in_place(open(&archive), root).err().unwrap();
        assert!(
            matches!(&err, BackupError::NoStagingDir(path) if path == root),
            "{err:?}"
        );
    }

    #[test]
    fn an_archive_that_is_not_a_tar_zst_leaves_the_cave_untouched() {
        let (parent, cave) = existing_cave();
        let container = sealed(b"not a zstd stream");
        assert!(stage_in_place(open(&container), &cave).is_err());
        assert_cave_untouched(parent.path(), &cave);
    }

    #[test]
    fn a_corrupt_middle_chunk_leaves_the_cave_untouched() {
        let (parent, cave) = existing_cave();
        let container = with_a_corrupt_middle_chunk(large_container());
        let err = stage_in_place(open(&container), &cave).err().unwrap();
        assert!(matches!(err, BackupError::Decrypt), "{err:?}");
        assert_cave_untouched(parent.path(), &cave);
    }

    #[test]
    fn a_truncated_archive_leaves_the_cave_untouched() {
        let (parent, cave) = existing_cave();
        let container = without_the_last_chunk(&large_container());
        let err = stage_in_place(open(&container), &cave).err().unwrap();
        assert!(matches!(err, BackupError::Decrypt), "{err:?}");
        assert_cave_untouched(parent.path(), &cave);
    }

    #[test]
    fn entries_that_cannot_all_move_are_moved_back() {
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        std::fs::write(from.path().join("a.md"), "a").unwrap();
        // A non-empty folder in the way of `b`: a rename cannot replace it.
        std::fs::create_dir(from.path().join("b")).unwrap();
        std::fs::create_dir_all(to.path().join("b/taken")).unwrap();
        assert!(move_entries(from.path(), to.path()).is_err());
        assert_eq!(names_in(from.path()), ["a.md", "b"].map(OsString::from));
        assert_eq!(names_in(to.path()), [OsString::from("b")]);
    }
}
