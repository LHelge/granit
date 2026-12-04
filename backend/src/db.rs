//! The snapshot catalog: a SQLite database at `<DATA_DIR>/granit.db`.
//!
//! [`open`] creates the database file when it is missing, but never the data
//! directory: a directory that is missing or cannot be written is a
//! [`ServerError::Config`] naming the path, so a misconfigured volume fails at
//! start rather than on the first request. Every connection runs in WAL mode
//! (readers never wait for the writer), with foreign keys enforced and a busy
//! timeout, so a write that meets another write waits for it instead of failing
//! with `SQLITE_BUSY`. Pending migrations run before the pool is handed out.
//!
//! Ids are UUIDs stored as 16-byte blobs and timestamps are UTC as RFC 3339
//! text; queries name the Rust type of such a column (`id AS "id: Uuid"`),
//! since SQLite's own column types say only "blob" and "text".

use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;

use crate::config::DataDir;
use crate::error::ServerError;

/// How long a connection waits for another connection's write lock.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Open the catalog in `data_dir` and bring its schema up to date.
///
/// A free function rather than a method of [`DataDir`]: the directory only
/// names where the catalog lives, and the pool is sqlx's own type.
pub async fn open(data_dir: &DataDir) -> Result<SqlitePool, ServerError> {
    let dir = data_dir.path();
    if !dir.is_dir() {
        return Err(ServerError::Config(format!(
            "data directory {} does not exist or is not a directory",
            dir.display()
        )));
    }
    let path = data_dir.catalog_path();
    let options = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .foreign_keys(true)
        .busy_timeout(BUSY_TIMEOUT);
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await
        .map_err(|err| {
            ServerError::Config(format!(
                "cannot open the catalog {} (is the data directory writable?): {err}",
                path.display()
            ))
        })?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

/// A catalog in a fresh temporary data directory, for tests. The directory
/// is removed when the returned guard drops, so keep it alive with the pool.
#[cfg(test)]
pub async fn open_temp() -> (tempfile::TempDir, SqlitePool) {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&DataDir::from(dir.path().to_path_buf()))
        .await
        .unwrap();
    (dir, pool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn open_creates_the_catalog_in_wal_mode_with_foreign_keys() {
        let (dir, pool) = open_temp().await;
        assert!(dir.path().join("granit.db").is_file());

        let journal: String = sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(journal, "wal");
        let foreign_keys: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(foreign_keys, 1);
    }

    async fn add_user(pool: &SqlitePool) {
        sqlx::query(
            "INSERT INTO users (github_id, login, created_at, updated_at)
             VALUES (1, 'octocat', '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00')",
        )
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_backup_of_an_unknown_key_is_refused() {
        let (_dir, pool) = open_temp().await;
        add_user(&pool).await;
        let inserted = sqlx::query(
            "INSERT INTO backups (id, user_id, api_key_id, cave_name, size_bytes, sha256_hex, created_at)
             VALUES ($1, 1, $2, 'cave', 1, 'x', '2026-01-01T00:00:00+00:00')",
        )
        .bind(uuid::Uuid::new_v4())
        .bind(uuid::Uuid::new_v4())
        .execute(&pool)
        .await;
        assert!(inserted.is_err());
    }

    #[tokio::test]
    async fn a_key_of_an_unknown_user_is_refused() {
        let (_dir, pool) = open_temp().await;
        let inserted = sqlx::query(
            "INSERT INTO api_keys (id, user_id, name, key_hash, created_at)
             VALUES ($1, 1, 'laptop', zeroblob(32), '2026-01-01T00:00:00+00:00')",
        )
        .bind(uuid::Uuid::new_v4())
        .execute(&pool)
        .await;
        assert!(inserted.is_err());
    }

    #[tokio::test]
    async fn reopening_an_existing_catalog_keeps_its_rows() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = DataDir::from(dir.path().to_path_buf());
        let pool = open(&data_dir).await.unwrap();
        add_user(&pool).await;
        pool.close().await;

        let pool = open(&data_dir).await.unwrap();
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn the_migrations_revert_and_apply_again() {
        let (_dir, pool) = open_temp().await;
        let migrator = sqlx::migrate!("./migrations");
        migrator.undo(&pool, 0).await.unwrap();
        let tables: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sqlite_master WHERE name IN ('api_keys', 'backups')",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(tables, 0);
        migrator.run(&pool).await.unwrap();
    }

    #[tokio::test]
    async fn a_missing_data_dir_is_a_config_error_naming_it() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        let result = open(&DataDir::from(missing.clone())).await;
        match result {
            Err(ServerError::Config(message)) => {
                assert!(message.contains(&missing.display().to_string()));
            }
            other => panic!("expected a configuration error, got {other:?}"),
        }
        assert!(!missing.exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_read_only_data_dir_is_a_config_error_naming_the_catalog() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
        // Root writes anywhere; the check is meaningless there.
        let writable = std::fs::File::create(dir.path().join("probe")).is_ok();
        let result = open(&DataDir::from(dir.path().to_path_buf())).await;
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        if writable {
            return;
        }
        match result {
            Err(ServerError::Config(message)) => {
                assert!(message.contains(&dir.path().join("granit.db").display().to_string()));
            }
            other => panic!("expected a configuration error, got {other:?}"),
        }
    }
}
