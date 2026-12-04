//! The backup part of the cave config ([`BackupConfig`]), where a restore
//! goes ([`RestoreTarget`]) and the stages a running backup or restore
//! reports to the app.

use serde::{Deserialize, Serialize};

use crate::Secret;

/// Cave-local backup settings, stored in `.granit/config.yml`.
///
/// The encryption passphrase is deliberately absent: only the derived key
/// is cached, in `.granit/backup.key`, outside the config.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupConfig {
    /// Public origin of the backup server (its `PUBLIC_ORIGIN`), e.g.
    /// `https://backup.example.com`.
    #[serde(default)]
    pub backend_url: String,
    /// API key created on the backup server's web page (its Keys page).
    #[serde(default)]
    pub api_key: Secret,
}

impl BackupConfig {
    /// Whether both fields needed to reach the backend are present.
    pub fn is_configured(&self) -> bool {
        !self.backend_url.trim().is_empty() && !self.api_key.is_empty()
    }
}

/// Coarse progress stage of a running backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackupStage {
    /// Packing, compressing and encrypting the cave, in one pass.
    Packing,
    Uploading,
}

/// Where a restore unpacks the snapshot, chosen by the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum RestoreTarget {
    /// Unpack into `path`, which must be an empty or nonexistent directory,
    /// and open it as a cave.
    NewDirectory { path: String },
    /// Replace the currently open cave in place; the previous contents are
    /// kept next to it as a `<name>.pre-restore-<timestamp>` directory.
    CurrentCave,
}

/// Coarse progress stage of a running restore.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RestoreStage {
    /// Downloading the encrypted archive and checking its digest.
    Downloading,
    /// Deriving or loading the key and checking it against the archive.
    Decrypting,
    /// Decrypting, decompressing and unpacking the archive, in one pass,
    /// then moving it into place.
    Unpacking,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_configured_requires_both_fields() {
        assert!(!BackupConfig::default().is_configured());
        assert!(!BackupConfig {
            backend_url: "http://localhost:8080".into(),
            api_key: Secret::from("  ".to_string()),
        }
        .is_configured());
        assert!(BackupConfig {
            backend_url: "http://localhost:8080".into(),
            api_key: Secret::from("grnt_x".to_string()),
        }
        .is_configured());
    }

    #[test]
    fn restore_target_round_trips() {
        let new_dir = RestoreTarget::NewDirectory {
            path: "/tmp/restored".into(),
        };
        let json = serde_json::to_string(&new_dir).unwrap();
        assert_eq!(json, r#"{"mode":"new_directory","path":"/tmp/restored"}"#);
        assert_eq!(
            serde_json::from_str::<RestoreTarget>(&json).unwrap(),
            new_dir
        );

        let json = serde_json::to_string(&RestoreTarget::CurrentCave).unwrap();
        assert_eq!(json, r#"{"mode":"current_cave"}"#);
        assert_eq!(
            serde_json::from_str::<RestoreTarget>(&json).unwrap(),
            RestoreTarget::CurrentCave
        );
    }
}
