//! The operator's key-management subcommands: `create-key`, `list-keys`,
//! `revoke-key`. Each runs against the database and prints its result on
//! stdout; a new token is printed once and never stored in the clear.

use chrono::{DateTime, Utc};
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::auth::generate_api_key;
use crate::error::ServerError;

/// `create-key`: mint a new API key and print the token exactly once.
#[expect(
    clippy::print_stdout,
    reason = "the CLI's output: the operator reads the new token in the terminal"
)]
pub async fn create_key(pool: &SqlitePool, name: &str) -> Result<(), ServerError> {
    let (token, hash) = generate_api_key();
    let id = Uuid::new_v4();
    let key_hash = hash.as_slice();
    let now = Utc::now();
    sqlx::query!(
        "INSERT INTO api_keys (id, name, key_hash, created_at) VALUES ($1, $2, $3, $4)",
        id,
        name,
        key_hash,
        now,
    )
    .execute(pool)
    .await?;

    println!("Created API key '{name}' ({id})");
    println!();
    println!("  {token}");
    println!();
    println!("Store it now — only its hash is kept and it cannot be shown again.");
    Ok(())
}

/// `list-keys`: print all keys with their status.
#[expect(
    clippy::print_stdout,
    reason = "the CLI's output: the operator reads the key list in the terminal"
)]
pub async fn list_keys(pool: &SqlitePool) -> Result<(), ServerError> {
    let rows = sqlx::query!(
        r#"SELECT id AS "id: Uuid", name, created_at AS "created_at: DateTime<Utc>",
                  revoked_at AS "revoked_at: DateTime<Utc>"
           FROM api_keys ORDER BY created_at"#
    )
    .fetch_all(pool)
    .await?;

    if rows.is_empty() {
        println!("No API keys. Create one with: granit-server create-key --name <name>");
        return Ok(());
    }
    for row in rows {
        let status = match row.revoked_at {
            Some(at) => format!("revoked {}", at.format("%Y-%m-%d %H:%M")),
            None => "active".to_string(),
        };
        println!(
            "{}  {:<20} created {}  {status}",
            row.id,
            row.name,
            row.created_at.format("%Y-%m-%d %H:%M"),
        );
    }
    Ok(())
}

/// Replace the bearer secret atomically while retaining the ownership id.
/// Requests authenticated before rotation may finish; new requests using the
/// old token fail as soon as this update commits.
async fn rotate_key(pool: &SqlitePool, id: Uuid) -> Result<(String, String), ServerError> {
    let (token, hash) = generate_api_key();
    let key_hash = hash.as_slice();
    let name = sqlx::query_scalar!(
        "UPDATE api_keys SET key_hash = $2 WHERE id = $1 AND revoked_at IS NULL RETURNING name",
        id,
        key_hash,
    )
    .fetch_optional(pool)
    .await?
    .ok_or(ServerError::NotFound)?;
    Ok((name, token))
}

/// `revoke-key`: invalidate the old token and print its replacement once.
/// Keeping the ownership id also preserves pending uploads and object paths.
#[expect(
    clippy::print_stdout,
    reason = "the CLI's output: the operator reads the replacement token in the terminal"
)]
pub async fn revoke_key(pool: &SqlitePool, id: Uuid) -> Result<(), ServerError> {
    let (name, token) = rotate_key(pool, id).await?;
    println!("Revoked old token and created replacement for API key '{name}' ({id})");
    println!();
    println!("  {token}");
    println!();
    println!("Store it now — only its hash is kept and it cannot be shown again.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::hash_token;
    use crate::db::open_temp;
    use crate::routes::{router, AppCtx};
    use crate::storage::Storage;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use granit_api::ListBackupsResponse;
    use http_body_util::BodyExt;
    use std::sync::Arc;
    use tower::ServiceExt;

    async fn insert_key(pool: &SqlitePool, hash: &[u8], revoked_at: Option<DateTime<Utc>>) -> Uuid {
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO api_keys (id, name, key_hash, created_at, revoked_at) VALUES ($1, 'laptop', $2, $3, $4)",
        )
        .bind(id)
        .bind(hash)
        .bind(Utc::now())
        .bind(revoked_at)
        .execute(pool)
        .await
        .unwrap();
        id
    }

    #[tokio::test]
    async fn create_key_stores_only_the_hash_of_a_new_active_key() {
        let (_dir, pool) = open_temp().await;
        create_key(&pool, "laptop").await.unwrap();
        let rows = sqlx::query!(
            r#"SELECT name, length(key_hash) AS "hash_len!: i64",
                      revoked_at AS "revoked_at: DateTime<Utc>"
               FROM api_keys"#
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "laptop");
        assert_eq!(rows[0].hash_len, 32);
        assert!(rows[0].revoked_at.is_none());
    }

    #[tokio::test]
    async fn rotation_rejects_old_token_and_keeps_backup_ownership() {
        let (_dir, pool) = open_temp().await;
        let (old_token, hash) = generate_api_key();
        let id = insert_key(&pool, &hash, None).await;
        let snapshot = Uuid::new_v4();
        sqlx::query("INSERT INTO backups (id, api_key_id, cave_name, object_key, size_bytes, sha256_hex, state, created_at) VALUES ($1, $2, 'cave', 'existing/path.grnt', 1234, $3, 'complete', $4)")
            .bind(snapshot).bind(id).bind("ab".repeat(32)).bind(Utc::now()).execute(&pool).await.unwrap();

        let (name, replacement) = rotate_key(&pool, id).await.unwrap();
        assert_eq!(name, "laptop");
        assert_ne!(old_token, replacement);
        let stored: Vec<u8> = sqlx::query_scalar("SELECT key_hash FROM api_keys WHERE id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(stored, hash_token(&replacement));
        let ctx = AppCtx {
            db: pool.clone(),
            storage: Arc::new(Storage::stub()),
        };
        let request = |token: &str, path: &str| {
            Request::builder()
                .uri(path)
                .header("Authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap()
        };
        let old = router(ctx.clone())
            .oneshot(request(&old_token, "/api/v1/backups"))
            .await
            .unwrap();
        assert_eq!(old.status(), StatusCode::UNAUTHORIZED);
        let response = router(ctx.clone())
            .oneshot(request(&replacement, "/api/v1/backups"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let listed: ListBackupsResponse = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(listed.backups.len(), 1);
        assert_eq!(listed.backups[0].id, snapshot);
        let download = router(ctx)
            .oneshot(request(
                &replacement,
                &format!("/api/v1/backups/{snapshot}/download"),
            ))
            .await
            .unwrap();
        assert_eq!(download.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn rotation_does_not_resurrect_revoked_or_unknown_keys() {
        let (_dir, pool) = open_temp().await;
        let (_, hash) = generate_api_key();
        let id = insert_key(&pool, &hash, Some(Utc::now())).await;
        for id in [id, Uuid::new_v4()] {
            assert!(matches!(
                rotate_key(&pool, id).await,
                Err(ServerError::NotFound)
            ));
        }
        let stored: Vec<u8> = sqlx::query_scalar("SELECT key_hash FROM api_keys WHERE id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(stored, hash);
    }
}
