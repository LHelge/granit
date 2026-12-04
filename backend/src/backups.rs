//! A user's backups in the catalog: listing and deleting them, shared by the
//! API (`routes::backups`) and the web UI.
//!
//! A backup belongs to a user, and every query of [`UserBackups`] is scoped
//! to that user, so another user's backup is "not found". Which key created
//! a backup is recorded (`backups.api_key_id`) for display only: every
//! unrevoked key of the user reaches all of the user's backups. A listed
//! [`Backup`] carries that key's name beside the API's [`BackupInfo`]; the
//! API answers with the info alone, so its wire shape is unchanged.

use chrono::{DateTime, Utc};
use granit_api::{BackupInfo, BackupState};
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::error::ServerError;
use crate::storage::Storage;

/// A backup's catalog row, in the shape the API answers with.
pub struct BackupRow {
    pub id: Uuid,
    pub cave_name: String,
    pub size_bytes: i64,
    pub sha256_hex: String,
    pub state: String,
    pub created_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
}

impl From<BackupRow> for BackupInfo {
    fn from(row: BackupRow) -> Self {
        BackupInfo {
            id: row.id,
            cave_name: row.cave_name,
            size_bytes: row.size_bytes.max(0) as u64,
            sha256_hex: row.sha256_hex,
            // States are only ever written by this server; anything else is
            // an unfinished upload.
            state: match row.state.as_str() {
                "complete" => BackupState::Complete,
                _ => BackupState::Pending,
            },
            created_at: row.created_at,
            completed_at: row.completed_at,
        }
    }
}

/// A backup as its owner sees it: what the API reports, and the name of the
/// key that created it.
#[derive(Debug, Clone)]
pub struct Backup {
    pub info: BackupInfo,
    pub key_name: String,
}

/// A backup's catalog row joined with the name of the key that created it.
struct ListedRow {
    id: Uuid,
    cave_name: String,
    size_bytes: i64,
    sha256_hex: String,
    state: String,
    created_at: DateTime<Utc>,
    completed_at: Option<DateTime<Utc>>,
    key_name: String,
}

impl From<ListedRow> for Backup {
    fn from(row: ListedRow) -> Self {
        Backup {
            info: BackupRow {
                id: row.id,
                cave_name: row.cave_name,
                size_bytes: row.size_bytes,
                sha256_hex: row.sha256_hex,
                state: row.state,
                created_at: row.created_at,
                completed_at: row.completed_at,
            }
            .into(),
            key_name: row.key_name,
        }
    }
}

/// The backups of one user.
#[derive(Debug, Clone, Copy)]
pub struct UserBackups {
    user_id: i64,
}

impl UserBackups {
    /// The backups of the user with GitHub id `user_id`.
    pub fn of(user_id: i64) -> Self {
        Self { user_id }
    }

    /// All the user's backups, pending ones included, newest first.
    pub async fn list(self, db: &SqlitePool) -> Result<Vec<Backup>, sqlx::Error> {
        let rows = sqlx::query_as!(
            ListedRow,
            r#"SELECT b.id AS "id!: Uuid", b.cave_name AS "cave_name!",
                      b.size_bytes AS "size_bytes!", b.sha256_hex AS "sha256_hex!",
                      b.state AS "state!",
                      b.created_at AS "created_at!: DateTime<Utc>",
                      b.completed_at AS "completed_at?: DateTime<Utc>",
                      k.name AS "key_name!"
               FROM backups b JOIN api_keys k ON k.id = b.api_key_id
               WHERE b.user_id = $1 ORDER BY b.created_at DESC, b.id"#,
            self.user_id,
        )
        .fetch_all(db)
        .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    /// The user's backup `id`, if they have one by that id.
    pub async fn get(self, db: &SqlitePool, id: Uuid) -> Result<Option<Backup>, sqlx::Error> {
        let row = sqlx::query_as!(
            ListedRow,
            r#"SELECT b.id AS "id!: Uuid", b.cave_name AS "cave_name!",
                      b.size_bytes AS "size_bytes!", b.sha256_hex AS "sha256_hex!",
                      b.state AS "state!",
                      b.created_at AS "created_at!: DateTime<Utc>",
                      b.completed_at AS "completed_at?: DateTime<Utc>",
                      k.name AS "key_name!"
               FROM backups b JOIN api_keys k ON k.id = b.api_key_id
               WHERE b.id = $1 AND b.user_id = $2"#,
            id,
            self.user_id,
        )
        .fetch_optional(db)
        .await?;
        Ok(row.map(Into::into))
    }

    /// Delete the user's backup `id`, pending or complete: its row, then its
    /// archive. [`ServerError::NotFound`] when the user has no backup by
    /// that id.
    pub async fn delete(
        self,
        db: &SqlitePool,
        storage: &Storage,
        id: Uuid,
    ) -> Result<(), ServerError> {
        let deleted = sqlx::query!(
            "DELETE FROM backups WHERE id = $1 AND user_id = $2",
            id,
            self.user_id,
        )
        .execute(db)
        .await?;
        if deleted.rows_affected() == 0 {
            return Err(ServerError::NotFound);
        }

        // Row first, archive second: an upload that lands meanwhile finds its
        // row gone and removes its archive itself, so no interleaving leaves an
        // archive without a row (`routes::archive::upload`).
        storage.delete(id).await?;
        Ok(())
    }
}
