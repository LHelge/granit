//! The last-open cave path, remembered across launches in a small JSON file
//! in the platform config directory (`<config dir>/se.lhelge.granit/`).
//!
//! Before that file exists, the path the Tauri app remembered is taken over
//! once (`active_cave` in `<data dir>/se.lhelge.granit/app-state.json`), so
//! an install updated from the Tauri app opens the same cave.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The file's name inside the app's config directory.
const FILE_NAME: &str = "last-cave.json";

/// The Tauri app's store file, inside the app's data directory, and its key
/// for the open cave.
const TAURI_FILE_NAME: &str = "app-state.json";
const TAURI_KEY: &str = "active_cave";

#[derive(Debug, thiserror::Error)]
pub enum LastCaveError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Serialize, Deserialize)]
struct Stored {
    path: PathBuf,
}

/// Where the last-open cave path is kept.
#[derive(Clone, Debug)]
pub struct LastCaveStore {
    file: PathBuf,
    /// The Tauri app's store, read once while `file` does not exist.
    tauri_file: Option<PathBuf>,
}

impl LastCaveStore {
    /// The store in the platform config directory, or `None` when the
    /// platform has none.
    pub fn in_config_dir() -> Option<Self> {
        let tauri_file =
            dirs::data_dir().map(|dir| dir.join(crate::host::APP_ID).join(TAURI_FILE_NAME));
        dirs::config_dir().map(|dir| Self {
            tauri_file,
            ..Self::at(dir.join(crate::host::APP_ID).join(FILE_NAME))
        })
    }

    /// A store backed by `file`.
    pub fn at(file: PathBuf) -> Self {
        Self {
            file,
            tauri_file: None,
        }
    }

    /// The remembered path, or `None` when nothing is stored yet.
    pub fn load(&self) -> Result<Option<PathBuf>, LastCaveError> {
        let json = match std::fs::read(&self.file) {
            Ok(json) => json,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(self.take_over_from_tauri());
            }
            Err(err) => return Err(err.into()),
        };
        let stored: Stored = serde_json::from_slice(&json)?;
        Ok(Some(stored.path))
    }

    /// The cave the Tauri app remembered, saved as this store's own so the
    /// Tauri file is read only once. A Tauri file that is missing or cannot
    /// be read is no remembered cave.
    fn take_over_from_tauri(&self) -> Option<PathBuf> {
        let json = std::fs::read(self.tauri_file.as_ref()?).ok()?;
        let state: serde_json::Value = serde_json::from_slice(&json).ok()?;
        let path = PathBuf::from(state.get(TAURI_KEY)?.as_str()?);
        if let Err(err) = self.save(&path) {
            log::warn!("Failed to take over the Tauri app's last-open cave: {err}");
        }
        Some(path)
    }

    /// Remember `path` as the last-open cave.
    pub fn save(&self, path: &Path) -> Result<(), LastCaveError> {
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_vec_pretty(&Stored {
            path: path.to_path_buf(),
        })?;
        std::fs::write(&self.file, json)?;
        Ok(())
    }

    /// Forget the remembered path.
    pub fn clear(&self) -> Result<(), LastCaveError> {
        match std::fs::remove_file(&self.file) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(dir: &tempfile::TempDir) -> LastCaveStore {
        LastCaveStore::at(dir.path().join("nested/last-cave.json"))
    }

    #[test]
    fn nothing_is_stored_at_first() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(store(&dir).load().unwrap(), None);
    }

    #[test]
    fn a_saved_path_loads_back() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        store.save(Path::new("/caves/mine")).unwrap();
        assert_eq!(store.load().unwrap(), Some(PathBuf::from("/caves/mine")));
    }

    #[test]
    fn clear_forgets_the_path_and_tolerates_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        store.clear().unwrap();
        store.save(Path::new("/caves/mine")).unwrap();
        store.clear().unwrap();
        assert_eq!(store.load().unwrap(), None);
    }

    fn store_after_tauri(dir: &tempfile::TempDir, tauri_state: &str) -> LastCaveStore {
        let tauri_file = dir.path().join("app-state.json");
        std::fs::write(&tauri_file, tauri_state).unwrap();
        LastCaveStore {
            tauri_file: Some(tauri_file),
            ..store(dir)
        }
    }

    #[test]
    fn the_tauri_apps_cave_is_taken_over_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_after_tauri(&dir, r#"{"active_cave": "/caves/old", "other": 1}"#);
        assert_eq!(store.load().unwrap(), Some(PathBuf::from("/caves/old")));

        // From then on the store's own file counts, also when cleared.
        std::fs::remove_file(dir.path().join("app-state.json")).unwrap();
        assert_eq!(store.load().unwrap(), Some(PathBuf::from("/caves/old")));
    }

    #[test]
    fn a_saved_path_wins_over_the_tauri_apps() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_after_tauri(&dir, r#"{"active_cave": "/caves/old"}"#);
        store.save(Path::new("/caves/mine")).unwrap();
        assert_eq!(store.load().unwrap(), Some(PathBuf::from("/caves/mine")));
    }

    #[test]
    fn a_tauri_store_without_a_cave_is_nothing_remembered() {
        let dir = tempfile::tempdir().unwrap();
        for state in ["{}", r#"{"active_cave": 3}"#, "not json"] {
            assert_eq!(store_after_tauri(&dir, state).load().unwrap(), None);
        }
    }

    #[test]
    fn a_corrupt_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        store.save(Path::new("/caves/mine")).unwrap();
        std::fs::write(dir.path().join("nested/last-cave.json"), "not json").unwrap();
        assert!(matches!(store.load(), Err(LastCaveError::Json(_))));
    }
}
