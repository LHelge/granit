use super::helpers::{validate_folder_path, validate_name};
use super::{Cave, CaveError};
use std::path::Path;

/// What a folder holds, counted at any depth ([`Cave::folder_contents`]).
/// All three zero: the folder has no entries at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FolderContents {
    /// The notes below it.
    pub notes: usize,
    /// Every other file below it (images, attachments, hidden files).
    pub files: usize,
    /// Its subfolders, hidden ones included.
    pub folders: usize,
}

/// Whether the cave-relative `path` (a note's or a folder's, `/` or `\`
/// separated) is the folder `folder` (cave-relative) or lies anywhere below
/// it. Path components are compared whole and case-insensitively, like
/// slugs, so `brain` holds `Brain/x.md` and `brain/sub/x.md` but not
/// `brainstorm/x.md` or `brain.md`. Empty and `.` components are ignored;
/// a `folder` with no components left (the cave root) holds nothing.
pub fn path_in_folder(path: &str, folder: &str) -> bool {
    let mut path = path_parts(path);
    let mut folder = path_parts(folder).peekable();
    if folder.peek().is_none() {
        return false;
    }
    folder.all(|part| path.next().is_some_and(|p| p == part))
}

/// Whether the cave-relative folder `path` is the folder `folder` itself
/// (not one below it), by [`path_in_folder`]'s rule: whole components,
/// case-insensitive, `/` or `\` separated, empty and `.` components
/// ignored, and a `folder` with no components left matches nothing.
pub fn same_folder(path: &str, folder: &str) -> bool {
    let folder: Vec<String> = path_parts(folder).collect();
    !folder.is_empty() && path_parts(path).eq(folder)
}

/// The components of a cave-relative path, lowercased, without empty and
/// `.` ones.
fn path_parts(path: &str) -> impl Iterator<Item = String> + '_ {
    path.split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .map(str::to_lowercase)
}

/// Add every entry below `dir` to `contents`: a directory as a folder (and
/// its entries), a path in `notes` as a note, anything else as a file.
fn count_entries(
    dir: &Path,
    notes: &std::collections::HashSet<&Path>,
    contents: &mut FolderContents,
) -> Result<(), CaveError> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            contents.folders += 1;
            count_entries(&path, notes, contents)?;
        } else if notes.contains(path.as_path()) {
            contents.notes += 1;
        } else {
            contents.files += 1;
        }
    }
    Ok(())
}

impl Cave {
    /// Create a subdirectory within the cave.
    ///
    /// `path` is a relative path from the cave root (e.g. `Path::new("notes")` or `Path::new("projects/2026")`).
    pub fn create_folder(&mut self, path: &Path) -> Result<(), CaveError> {
        validate_folder_path(path)?;
        let abs = self.path.join(path);
        self.check_containment(&abs)?;
        if abs.exists() {
            return Err(CaveError::AlreadyExists(
                path.to_string_lossy().into_owned(),
            ));
        }
        std::fs::create_dir_all(&abs)?;
        Ok(())
    }

    /// Delete a folder and all notes within it.
    ///
    /// `path` is a relative path from the cave root (e.g. `Path::new("notes")` or `Path::new("projects/2026")`).
    /// All notes indexed under this folder are removed from the cave index before deletion.
    pub fn delete_folder(&mut self, path: &Path) -> Result<(), CaveError> {
        validate_folder_path(path)?;
        let abs = self.path.join(path);
        if !abs.exists() {
            return Err(CaveError::NotFound(path.to_string_lossy().into_owned()));
        }
        self.check_containment(&abs)?;
        // Filesystem first — only update the index after the delete succeeds.
        std::fs::remove_dir_all(&abs)?;
        let pending = self.pending.clone();
        self.notes.retain(|slug, note_abs| {
            let keep = !note_abs.starts_with(&abs);
            if !keep {
                pending.lock().reject_all(slug);
            }
            keep
        });
        self.rebuild_link_indexes();
        Ok(())
    }

    /// What deleting the folder `path` would remove, which is everything
    /// below it ([`Cave::delete_folder`] removes the whole tree): its notes,
    /// every other file and every subfolder at any depth, hidden ones
    /// included (a `.md` file in a hidden folder is no note, so it counts as
    /// another file). Symbolic links count as files and are not followed.
    /// The same checks as [`Cave::delete_folder`]: `NotFound` when there is
    /// no such folder, `InvalidName` for a path it refuses; a folder that
    /// cannot be read is an `Io` error.
    pub fn folder_contents(&self, path: &Path) -> Result<FolderContents, CaveError> {
        validate_folder_path(path)?;
        let abs = self.path.join(path);
        if !abs.is_dir() {
            return Err(CaveError::NotFound(path.to_string_lossy().into_owned()));
        }
        self.check_containment(&abs)?;
        let notes: std::collections::HashSet<&Path> = self
            .notes
            .values()
            .filter(|note| note.starts_with(&abs))
            .map(|note| note.as_path())
            .collect();
        let mut contents = FolderContents::default();
        count_entries(&abs, &notes, &mut contents)?;
        Ok(contents)
    }

    /// List all subdirectory relative paths in this cave (recursively), sorted.
    ///
    /// Hidden directories (starting with `.`) and `.granit/` are excluded.
    /// Returns paths like `"projects"`, `"projects/2026"`.
    pub fn list_folders(&self) -> Result<Vec<String>, CaveError> {
        let mut folders = Vec::new();
        Self::collect_folders(&self.path, &self.path, &mut folders)?;
        folders.sort_by_key(|f| f.to_lowercase());
        Ok(folders)
    }

    /// Recursively collect subdirectory relative paths.
    fn collect_folders(
        cave_root: &Path,
        dir: &Path,
        out: &mut Vec<String>,
    ) -> Result<(), CaveError> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with('.') || name_str == ".granit" {
                continue;
            }
            let rel = p
                .strip_prefix(cave_root)
                .unwrap_or(&p)
                .to_string_lossy()
                .into_owned();
            out.push(rel);
            Self::collect_folders(cave_root, &p, out)?;
        }
        Ok(())
    }

    /// Move a folder under a new parent within the cave.
    ///
    /// `source` is the relative path of the folder to move.
    /// `destination` is the relative path of the new parent directory (`None` = cave root).
    pub fn move_folder(
        &mut self,
        source: &Path,
        destination: Option<&Path>,
    ) -> Result<(), CaveError> {
        validate_folder_path(source)?;
        if let Some(d) = destination {
            validate_folder_path(d)?;
        }

        let src_abs = self.path.join(source);
        if !src_abs.is_dir() {
            return Err(CaveError::NotFound(source.to_string_lossy().into_owned()));
        }
        self.check_containment(&src_abs)?;

        let folder_name = source
            .file_name()
            .ok_or_else(|| CaveError::InvalidName("folder has no name".into()))?;

        let dest_parent = if let Some(d) = destination {
            let abs = self.path.join(d);
            if !abs.is_dir() {
                return Err(CaveError::NotFound(d.to_string_lossy().into_owned()));
            }
            self.check_containment(&abs)?;
            abs
        } else {
            self.path.clone()
        };

        let new_abs = dest_parent.join(folder_name);

        // No-op.
        if src_abs == new_abs {
            return Ok(());
        }

        // Prevent moving into itself or a subdirectory of itself.
        if new_abs.starts_with(&src_abs) {
            return Err(CaveError::InvalidName(
                "cannot move a folder into itself".into(),
            ));
        }

        if new_abs.exists() {
            return Err(CaveError::AlreadyExists(
                new_abs.to_string_lossy().into_owned(),
            ));
        }

        std::fs::rename(&src_abs, &new_abs)?;

        self.update_child_paths(&src_abs, &new_abs);

        Ok(())
    }

    /// Rename a folder in-place (same parent directory, new name).
    ///
    /// `source` is the relative path of the folder to rename.
    /// `new_name` is the new name for the folder (just the final component, not a path).
    pub fn rename_folder(&mut self, source: &Path, new_name: &str) -> Result<(), CaveError> {
        validate_folder_path(source)?;
        validate_name(new_name)?;

        let src_abs = self.path.join(source);
        if !src_abs.is_dir() {
            return Err(CaveError::NotFound(source.to_string_lossy().into_owned()));
        }
        self.check_containment(&src_abs)?;

        let parent = src_abs.parent().unwrap_or(&self.path);
        let new_abs = parent.join(new_name);

        // No-op if nothing changed.
        if src_abs == new_abs {
            return Ok(());
        }

        if new_abs.exists() {
            return Err(CaveError::AlreadyExists(
                new_abs.to_string_lossy().into_owned(),
            ));
        }

        std::fs::rename(&src_abs, &new_abs)?;

        self.update_child_paths(&src_abs, &new_abs);

        Ok(())
    }

    /// Rename a folder, move it under another parent, or both, in one step:
    /// `new_name` is its new name (just the final component; `None` keeps
    /// it), `parent` the folder it goes into (`None` keeps its parent, an
    /// empty path is the cave root). Returns the folder's new relative path,
    /// with `/` separators.
    ///
    /// The source, the name, the parent and the target are checked before
    /// anything changes, so a refused call changes nothing. Neither given is
    /// [`CaveError::InvalidArguments`].
    pub fn relocate_folder(
        &mut self,
        source: &Path,
        new_name: Option<&str>,
        parent: Option<&Path>,
    ) -> Result<String, CaveError> {
        validate_folder_path(source)?;
        let src_abs = self.path.join(source);
        if !src_abs.is_dir() {
            return Err(CaveError::NotFound(source.to_string_lossy().into_owned()));
        }
        self.check_containment(&src_abs)?;
        if new_name.is_none() && parent.is_none() {
            return Err(CaveError::InvalidArguments(
                "nothing to change: give a new name, a parent folder or both".to_string(),
            ));
        }
        if let Some(name) = new_name {
            validate_name(name)?;
        }

        let name = match new_name {
            Some(name) => std::ffi::OsString::from(name),
            None => source
                .file_name()
                .ok_or_else(|| CaveError::InvalidName("folder has no name".into()))?
                .to_os_string(),
        };
        let old_parent = src_abs.parent().unwrap_or(&self.path).to_path_buf();
        let new_parent = match parent {
            Some(p) if p.as_os_str().is_empty() => self.path.clone(),
            Some(p) => {
                validate_folder_path(p)?;
                let abs = self.path.join(p);
                if !abs.is_dir() {
                    return Err(CaveError::NotFound(p.to_string_lossy().into_owned()));
                }
                self.check_containment(&abs)?;
                abs
            }
            None => old_parent.clone(),
        };
        let new_abs = new_parent.join(&name);

        if new_abs != src_abs {
            if new_abs.starts_with(&src_abs) {
                return Err(CaveError::InvalidName(
                    "cannot move a folder into itself".into(),
                ));
            }
            // A name that differs only in case is the folder itself on a
            // case-insensitive file system, not a folder in the way.
            if new_abs.exists() && !super::helpers::is_same_file(&new_abs, &src_abs) {
                return Err(CaveError::AlreadyExists(
                    new_abs.to_string_lossy().into_owned(),
                ));
            }
            // One rename does both, and the index follows.
            std::fs::rename(&src_abs, &new_abs)?;
            self.update_child_paths(&src_abs, &new_abs);
        }

        Ok(self.relative_dir(&new_abs))
    }

    /// Update indexed note paths after a folder is moved or renamed.
    /// Replaces `old_prefix` with `new_prefix` for every note under the old location.
    pub fn update_child_paths(&mut self, old_prefix: &Path, new_prefix: &Path) {
        let updates: Vec<(String, std::path::PathBuf)> = self
            .notes
            .iter()
            .filter(|(_, abs)| abs.starts_with(old_prefix))
            .map(|(slug, abs)| {
                let suffix = abs.strip_prefix(old_prefix).unwrap();
                (slug.clone(), new_prefix.join(suffix))
            })
            .collect();
        for (slug, new_path) in updates {
            self.notes.insert(slug, new_path);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::cave::{path_in_folder, same_folder, Cave, CaveError, ReviewPolicy};
    use std::path::Path;

    #[test]
    fn a_folder_is_the_same_by_its_whole_path_ignoring_case() {
        for (path, folder) in [
            ("brain", "brain"),
            ("Brain", "BRAIN"),
            ("work/brain", "work/brain"),
            ("work\\brain", "/work/brain/"),
            ("./brain", "brain//"),
        ] {
            assert!(same_folder(path, folder), "{path} is {folder}");
        }
        for (path, folder) in [
            ("brain/sub", "brain"),
            ("work/brain", "brain"),
            ("work", "work/brain"),
            ("brainstorm", "brain"),
            (" brain", "brain"),
            ("", ""),
            ("brain", "/"),
            ("brain", "."),
        ] {
            assert!(!same_folder(path, folder), "{path} is not {folder}");
        }
    }

    #[test]
    fn a_path_is_in_a_folder_by_whole_components_ignoring_case() {
        for (path, folder) in [
            ("brain/Volvo.md", "brain"),
            ("Brain/Volvo.md", "brain"),
            ("brain/teams/deep/x.md", "BRAIN"),
            ("brain", "brain"),
            ("work/brain/x.md", "work/brain"),
            ("work\\brain\\x.md", "work/brain"),
            ("/brain//x.md", "./brain/"),
        ] {
            assert!(path_in_folder(path, folder), "{path} in {folder}");
        }
        for (path, folder) in [
            ("brainstorm/x.md", "brain"),
            ("brain.md", "brain"),
            ("x.md", "brain"),
            ("work/x.md", "work/brain"),
            ("other/brain/x.md", "brain"),
            ("brain/x.md", ""),
            ("brain/x.md", "/"),
            ("brain/x.md", "."),
        ] {
            assert!(!path_in_folder(path, folder), "{path} not in {folder}");
        }
    }

    #[test]
    fn an_agent_edit_is_staged_unless_its_note_is_in_the_brain() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["Brain/a.md", "Brain/sub/b.md", "Brainstorm/c.md", "d.md"] {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        }
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        cave.ensure_scanned().unwrap();
        let brain = ReviewPolicy::new(true, Some("brain"));
        let stages = |slug, policy: &ReviewPolicy| cave.stages_agent_edit(slug, policy).unwrap();

        assert!(!stages("a", &brain));
        assert!(
            !stages("B", &brain),
            "below it, the slug matched as slugs are"
        );
        assert!(stages("c", &brain));
        assert!(stages("d", &brain));
        // Without a brain, or with the review off, as before.
        for slug in ["a", "b", "c", "d"] {
            assert!(stages(slug, &ReviewPolicy::new(true, None)));
            assert!(!stages(slug, &ReviewPolicy::new(false, Some("brain"))));
        }
        // A note with a staged edit stays staged.
        cave.stage_note_body("a", "y").unwrap();
        assert!(stages("a", &brain));
        assert!(matches!(
            cave.stages_agent_edit("ghost", &brain),
            Err(CaveError::NotFound(_))
        ));
    }

    #[test]
    fn test_create_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.create_folder(Path::new("new-folder")).unwrap();
        assert!(dir.path().join("new-folder").is_dir());
    }

    #[test]
    fn test_create_folder_nested() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.create_folder(Path::new("a/b/c")).unwrap();
        assert!(dir.path().join("a/b/c").is_dir());
    }

    #[test]
    fn test_create_folder_already_exists() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.create_folder(Path::new("dup")).unwrap();
        let err = cave.create_folder(Path::new("dup")).unwrap_err();
        assert!(matches!(err, CaveError::AlreadyExists(_)));
    }

    // ── delete_folder ──────────────────────────────────────────────

    #[test]
    fn test_delete_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("trash")).unwrap();
        std::fs::write(dir.path().join("trash/note.md"), "").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.delete_folder(Path::new("trash")).unwrap();
        assert!(!dir.path().join("trash").exists());
    }

    #[test]
    fn test_delete_folder_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.delete_folder(Path::new("nope")).unwrap_err();
        assert!(matches!(err, CaveError::NotFound(_)));
    }

    #[test]
    fn test_delete_folder_rejects_path_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.delete_folder(Path::new("../sneaky")).unwrap_err();
        assert!(matches!(err, CaveError::InvalidName(_)));
    }

    // ── list_folders ───────────────────────────────────────────────

    #[test]
    fn test_list_folders_empty_cave() {
        let dir = tempfile::tempdir().unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        assert!(cave.list_folders().unwrap().is_empty());
    }

    #[test]
    fn test_list_folders_includes_empty_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("empty")).unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let folders = cave.list_folders().unwrap();
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0], "empty");
    }

    #[test]
    fn test_list_folders_nested() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let folders = cave.list_folders().unwrap();
        assert!(folders.contains(&"a".to_string()));
        assert!(folders.contains(&"a/b".to_string()));
    }

    #[test]
    fn test_list_folders_skips_hidden_and_granit() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".hidden")).unwrap();
        std::fs::create_dir(dir.path().join(".granit")).unwrap();
        std::fs::create_dir(dir.path().join("visible")).unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let folders = cave.list_folders().unwrap();
        assert_eq!(folders, vec!["visible"]);
    }

    // ── move_folder ────────────────────────────────────────────────

    #[test]
    fn test_move_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::create_dir(dir.path().join("dest")).unwrap();
        std::fs::write(dir.path().join("src/note.md"), "").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.move_folder(Path::new("src"), Some(Path::new("dest")))
            .unwrap();
        assert!(!dir.path().join("src").exists());
        assert!(dir.path().join("dest/src/note.md").exists());
    }

    #[test]
    fn test_move_folder_to_root() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("parent/child")).unwrap();
        std::fs::write(dir.path().join("parent/child/note.md"), "").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.move_folder(Path::new("parent/child"), None).unwrap();
        assert!(dir.path().join("child/note.md").exists());
        assert!(!dir.path().join("parent/child").exists());
    }

    #[test]
    fn test_move_folder_noop() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("folder")).unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.move_folder(Path::new("folder"), None).unwrap();
        assert!(dir.path().join("folder").exists());
    }

    #[test]
    fn test_move_folder_into_itself_rejected() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("a")).unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave
            .move_folder(Path::new("a"), Some(Path::new("a")))
            .unwrap_err();
        assert!(matches!(err, CaveError::InvalidName(_)));
    }

    #[test]
    fn test_move_folder_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave
            .move_folder(Path::new("nope"), Some(Path::new("dest")))
            .unwrap_err();
        assert!(matches!(err, CaveError::NotFound(_)));
    }

    // ── relocate_folder ────────────────────────────────────────────

    #[test]
    fn test_relocate_folder_renames_moves_or_both() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/src")).unwrap();
        std::fs::create_dir(dir.path().join("dest")).unwrap();
        std::fs::write(dir.path().join("a/src/note.md"), "x").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let path = cave
            .relocate_folder(Path::new("a/src"), Some("renamed"), None)
            .unwrap();
        assert_eq!(path, "a/renamed");
        let path = cave
            .relocate_folder(Path::new("a/renamed"), None, Some(Path::new("dest")))
            .unwrap();
        assert_eq!(path, "dest/renamed");
        let path = cave
            .relocate_folder(Path::new("dest/renamed"), Some("top"), Some(Path::new("")))
            .unwrap();
        assert_eq!(path, "top");
        assert!(dir.path().join("top/note.md").exists());
        assert_eq!(cave.note_dir("note").unwrap(), "top");
    }

    #[test]
    fn test_relocate_folder_changes_only_the_case_of_the_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("work")).unwrap();
        std::fs::write(dir.path().join("work/note.md"), "x").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let path = cave
            .relocate_folder(Path::new("work"), Some("Work"), None)
            .unwrap();
        assert_eq!(path, "Work");
        assert_eq!(cave.list_folders().unwrap(), ["Work"]);
        assert_eq!(cave.note_dir("note").unwrap(), "Work");
    }

    #[test]
    fn test_relocate_folder_refusals_change_nothing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/inner")).unwrap();
        std::fs::create_dir(dir.path().join("b")).unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave
            .relocate_folder(Path::new("a"), None, None)
            .unwrap_err();
        assert!(matches!(err, CaveError::InvalidArguments(_)));
        let err = cave
            .relocate_folder(Path::new("a"), Some("b"), None)
            .unwrap_err();
        assert!(matches!(err, CaveError::AlreadyExists(_)));
        let err = cave
            .relocate_folder(Path::new("a"), None, Some(Path::new("a/inner")))
            .unwrap_err();
        assert!(matches!(err, CaveError::InvalidName(_)));
        let err = cave
            .relocate_folder(Path::new("a"), Some("c"), Some(Path::new("missing")))
            .unwrap_err();
        assert!(matches!(err, CaveError::NotFound(_)));
        let err = cave
            .relocate_folder(Path::new("missing"), Some("c"), None)
            .unwrap_err();
        assert!(matches!(err, CaveError::NotFound(_)));
        assert!(dir.path().join("a/inner").is_dir());
        assert!(!dir.path().join("c").exists());
    }

    #[test]
    fn test_move_folder_dest_already_exists() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("a")).unwrap();
        std::fs::create_dir(dir.path().join("dest")).unwrap();
        std::fs::create_dir(dir.path().join("dest/a")).unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave
            .move_folder(Path::new("a"), Some(Path::new("dest")))
            .unwrap_err();
        assert!(matches!(err, CaveError::AlreadyExists(_)));
    }
}
