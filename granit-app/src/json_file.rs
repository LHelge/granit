//! A small JSON file the app keeps beside the caves, in its config
//! directory: the last-open cave ([`crate::last_cave`]) and an installed
//! update's release notes ([`crate::updates`]).
//!
//! [`JsonFile`] loads, saves and removes one value. A missing file is no
//! value rather than an error, saving creates the parent directories, and
//! every error names the file and what was being done to it.

use std::io;
use std::path::PathBuf;

use serde::{de::DeserializeOwned, Serialize};

/// Why a [`JsonFile`] could not be read, written or removed.
#[derive(Debug, thiserror::Error)]
pub enum JsonFileError {
    #[error("Could not read {}: {source}", path.display())]
    Read { path: PathBuf, source: io::Error },

    #[error("{} is not valid: {source}", path.display())]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },

    #[error("Could not write {}: {source}", path.display())]
    Write { path: PathBuf, source: io::Error },

    #[error("Could not encode {}: {source}", path.display())]
    Encode {
        path: PathBuf,
        source: serde_json::Error,
    },

    #[error("Could not remove {}: {source}", path.display())]
    Remove { path: PathBuf, source: io::Error },
}

/// One value kept as pretty-printed JSON in `path`.
#[derive(Clone, Debug)]
pub struct JsonFile {
    path: PathBuf,
}

impl JsonFile {
    /// The file at `path` (which need not exist).
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// The stored value, or `None` when the file does not exist.
    pub fn load<T: DeserializeOwned>(&self) -> Result<Option<T>, JsonFileError> {
        let path = || self.path.clone();
        let json = match std::fs::read(&self.path) {
            Ok(json) => json,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(JsonFileError::Read {
                    path: path(),
                    source,
                })
            }
        };
        serde_json::from_slice(&json)
            .map(Some)
            .map_err(|source| JsonFileError::Parse {
                path: path(),
                source,
            })
    }

    /// Store `value`, replacing what was there; creates the file's folder.
    pub fn save<T: Serialize>(&self, value: &T) -> Result<(), JsonFileError> {
        let path = || self.path.clone();
        let json = serde_json::to_vec_pretty(value).map_err(|source| JsonFileError::Encode {
            path: path(),
            source,
        })?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|source| JsonFileError::Write {
                path: path(),
                source,
            })?;
        }
        std::fs::write(&self.path, json).map_err(|source| JsonFileError::Write {
            path: path(),
            source,
        })
    }

    /// Remove the file; one that does not exist is fine.
    pub fn clear(&self) -> Result<(), JsonFileError> {
        match std::fs::remove_file(&self.path) {
            Err(source) if source.kind() != io::ErrorKind::NotFound => Err(JsonFileError::Remove {
                path: self.path.clone(),
                source,
            }),
            _ => Ok(()),
        }
    }

    /// The file's path.
    #[cfg(test)]
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(dir: &tempfile::TempDir) -> JsonFile {
        JsonFile::new(dir.path().join("nested").join("value.json"))
    }

    #[test]
    fn a_missing_file_is_no_value() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(file(&dir).load::<u32>().unwrap(), None);
    }

    #[test]
    fn a_saved_value_loads_back_and_clears() {
        let dir = tempfile::tempdir().unwrap();
        let file = file(&dir);
        file.clear().unwrap();
        file.save(&7u32).unwrap();
        assert_eq!(file.load::<u32>().unwrap(), Some(7));
        file.clear().unwrap();
        assert_eq!(file.load::<u32>().unwrap(), None);
    }

    #[test]
    fn a_corrupt_file_names_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = file(&dir);
        file.save(&7u32).unwrap();
        std::fs::write(file.path(), "not json").unwrap();
        let err = file.load::<u32>().unwrap_err();
        assert!(matches!(err, JsonFileError::Parse { .. }), "{err:?}");
        assert!(err.to_string().contains("value.json"), "{err}");
    }

    #[test]
    fn an_unwritable_file_says_it_could_not_be_written() {
        let dir = tempfile::tempdir().unwrap();
        // The file's folder is a file: it cannot be created.
        std::fs::write(dir.path().join("nested"), "").unwrap();
        let err = file(&dir).save(&7u32).unwrap_err();
        assert!(matches!(err, JsonFileError::Write { .. }), "{err:?}");
        assert!(err.to_string().starts_with("Could not write"), "{err}");
    }
}
