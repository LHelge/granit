//! The `/api/v1/backups` handlers: create, complete, download, delete, list.
//!
//! A backup is a catalog row owned by one API key plus an encrypted archive in
//! the data directory. Creating one records a pending row, with the announced
//! size and SHA-256, and returns a signed upload URL (served by
//! `super::archive`, which stores only a body of exactly that size and
//! digest); completing it checks that the archive is stored before marking the
//! row complete. Every query is scoped to the caller's key, so another key's
//! backup is "not found".

use axum::extract::{Path, State};
use axum::Json;
use chrono::{DateTime, Utc};
use granit_api::{
    BackupInfo, BackupState, CreateBackupRequest, CreateBackupResponse, DownloadBackupResponse,
    ListBackupsResponse,
};
use uuid::Uuid;

use crate::auth::AuthedKey;
use crate::error::ServerError;
use crate::routes::AppCtx;

/// The largest archive a backup may announce. An upload never stores more
/// than was announced, so this bounds every stored archive too.
const MAX_BACKUP_BYTES: u64 = 1024 * 1024 * 1024;

/// Whether `digest` is a SHA-256 as the API writes it: 64 lowercase hex digits.
fn is_sha256_hex(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

struct BackupRow {
    id: Uuid,
    cave_name: String,
    size_bytes: i64,
    sha256_hex: String,
    state: String,
    created_at: DateTime<Utc>,
    completed_at: Option<DateTime<Utc>>,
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

/// `POST /api/v1/backups` — create a pending record and sign its upload URL.
pub async fn create(
    State(ctx): State<AppCtx>,
    auth: AuthedKey,
    Json(req): Json<CreateBackupRequest>,
) -> Result<Json<CreateBackupResponse>, ServerError> {
    if req.size_bytes == 0 || req.size_bytes > MAX_BACKUP_BYTES {
        return Err(ServerError::BadRequest(
            "size_bytes must be between 1 byte and 1 GiB".into(),
        ));
    }
    let size_bytes = i64::try_from(req.size_bytes)
        .map_err(|_| ServerError::BadRequest("size_bytes out of range".to_string()))?;

    // A malformed digest is refused before the cave name is checked, as the
    // API always has.
    if !is_sha256_hex(&req.sha256_hex) {
        return Err(ServerError::BadRequest(
            "sha256_hex must be 64 lowercase hexadecimal characters".to_string(),
        ));
    }
    if req.cave_name.is_empty() {
        return Err(ServerError::BadRequest("cave_name is empty".to_string()));
    }

    let id = Uuid::new_v4();
    let now = Utc::now();
    let row = sqlx::query_as!(
        BackupRow,
        r#"INSERT INTO backups (id, api_key_id, cave_name, size_bytes, sha256_hex, created_at)
           VALUES ($1, $2, $3, $4, $5, $6)
           RETURNING id AS "id: Uuid", cave_name, size_bytes, sha256_hex, state,
                     created_at AS "created_at: DateTime<Utc>",
                     completed_at AS "completed_at?: DateTime<Utc>""#,
        id,
        auth.api_key_id,
        req.cave_name,
        size_bytes,
        req.sha256_hex,
        now,
    )
    .fetch_one(&ctx.db)
    .await?;

    let upload = ctx.storage.upload_url(id);
    Ok(Json(CreateBackupResponse {
        backup: row.into(),
        upload_url: upload.url,
        // The URL is the whole credential; the upload needs no header.
        upload_headers: Default::default(),
        upload_expires_at: upload.expires_at,
    }))
}

/// `POST /api/v1/backups/{id}/complete` — verify the upload and mark the
/// record complete. Idempotent for already-complete backups.
pub async fn complete(
    State(ctx): State<AppCtx>,
    auth: AuthedKey,
    Path(id): Path<Uuid>,
) -> Result<Json<BackupInfo>, ServerError> {
    let row = sqlx::query!(
        "SELECT size_bytes, state FROM backups WHERE id = $1 AND api_key_id = $2",
        id,
        auth.api_key_id,
    )
    .fetch_optional(&ctx.db)
    .await?
    .ok_or(ServerError::NotFound)?;

    if row.state != "complete" {
        let size_bytes = u64::try_from(row.size_bytes).unwrap_or(0);
        if !ctx.storage.holds(id, size_bytes).await? {
            return Err(ServerError::Conflict(
                "the archive has not been uploaded".to_string(),
            ));
        }
        let now = Utc::now();
        sqlx::query!(
            "UPDATE backups SET state = 'complete', completed_at = $2 WHERE id = $1",
            id,
            now,
        )
        .execute(&ctx.db)
        .await?;
    }

    let row = sqlx::query_as!(
        BackupRow,
        r#"SELECT id AS "id: Uuid", cave_name, size_bytes, sha256_hex, state,
                  created_at AS "created_at: DateTime<Utc>",
                  completed_at AS "completed_at?: DateTime<Utc>"
           FROM backups WHERE id = $1"#,
        id,
    )
    .fetch_one(&ctx.db)
    .await?;
    Ok(Json(row.into()))
}

/// `GET /api/v1/backups/{id}/download` — sign a download URL for a complete
/// snapshot.
pub async fn download(
    State(ctx): State<AppCtx>,
    auth: AuthedKey,
    Path(id): Path<Uuid>,
) -> Result<Json<DownloadBackupResponse>, ServerError> {
    let state = sqlx::query_scalar!(
        "SELECT state FROM backups WHERE id = $1 AND api_key_id = $2",
        id,
        auth.api_key_id,
    )
    .fetch_optional(&ctx.db)
    .await?
    .ok_or(ServerError::NotFound)?;

    if state != "complete" {
        return Err(ServerError::Conflict(
            "backup upload has not been completed".to_string(),
        ));
    }

    let download = ctx.storage.download_url(id);

    Ok(Json(DownloadBackupResponse {
        download_url: download.url,
        download_expires_at: download.expires_at,
    }))
}

/// `DELETE /api/v1/backups/{id}` — remove the record and the stored archive.
/// Pending records may be deleted too (cleanup of abandoned uploads).
pub async fn delete(
    State(ctx): State<AppCtx>,
    auth: AuthedKey,
    Path(id): Path<Uuid>,
) -> Result<axum::http::StatusCode, ServerError> {
    let deleted = sqlx::query!(
        "DELETE FROM backups WHERE id = $1 AND api_key_id = $2",
        id,
        auth.api_key_id,
    )
    .execute(&ctx.db)
    .await?;
    if deleted.rows_affected() == 0 {
        return Err(ServerError::NotFound);
    }

    // Row first, archive second: an upload that lands meanwhile finds its
    // row gone and removes its archive itself, so no interleaving leaves an
    // archive without a row (`super::archive::upload`).
    ctx.storage.delete(id).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// `GET /api/v1/backups` — all snapshots for this key, newest first.
pub async fn list(
    State(ctx): State<AppCtx>,
    auth: AuthedKey,
) -> Result<Json<ListBackupsResponse>, ServerError> {
    let rows = sqlx::query_as!(
        BackupRow,
        r#"SELECT id AS "id: Uuid", cave_name, size_bytes, sha256_hex, state,
                  created_at AS "created_at: DateTime<Utc>",
                  completed_at AS "completed_at?: DateTime<Utc>"
           FROM backups WHERE api_key_id = $1 ORDER BY created_at DESC, id"#,
        auth.api_key_id,
    )
    .fetch_all(&ctx.db)
    .await?;

    Ok(Json(ListBackupsResponse {
        backups: rows.into_iter().map(Into::into).collect(),
    }))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    use super::*;
    use crate::routes::router;
    use crate::routes::testing::{
        authed, create, create_request, insert_key, json_body, test_ctx, upload, ARCHIVE, ORIGIN,
    };

    fn list_request(token: &str) -> Request<Body> {
        authed("GET", "/api/v1/backups", token)
    }

    fn complete_request(token: &str, id: Uuid) -> Request<Body> {
        authed("POST", &format!("/api/v1/backups/{id}/complete"), token)
    }

    #[tokio::test]
    async fn a_request_without_a_key_is_unauthorized() {
        let (_dir, ctx) = test_ctx().await;
        let no_auth = Request::builder()
            .method("GET")
            .uri("/api/v1/backups")
            .body(Body::empty())
            .unwrap();
        let response = router(ctx).oneshot(no_auth).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn an_unknown_key_is_unauthorized() {
        let (_dir, ctx) = test_ctx().await;
        let response = router(ctx)
            .oneshot(list_request("grnt_not-a-real-token"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn a_revoked_key_is_unauthorized() {
        let (_dir, ctx) = test_ctx().await;
        let (token, id) = insert_key(&ctx.db, "revoked").await;
        let now = Utc::now();
        sqlx::query!("UPDATE api_keys SET revoked_at = $2 WHERE id = $1", id, now)
            .execute(&ctx.db)
            .await
            .unwrap();
        let response = router(ctx).oneshot(list_request(&token)).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn create_returns_pending_record_with_upload_url() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;

        let created = create(&ctx, &token, "my-cave").await;

        assert_eq!(created.backup.state, BackupState::Pending);
        assert_eq!(created.backup.cave_name, "my-cave");
        assert_eq!(created.backup.size_bytes, ARCHIVE.len() as u64);
        let expected = format!("{ORIGIN}/api/v1/backups/{}/archive?", created.backup.id);
        assert!(created.upload_url.starts_with(&expected));
        assert!(created.upload_headers.is_empty());
        assert!(created.upload_expires_at > Utc::now());
    }

    #[tokio::test]
    async fn complete_requires_the_uploaded_archive_and_is_idempotent() {
        let (dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "my-cave").await;
        let id = created.backup.id;

        // Archive missing → conflict, record stays pending.
        let response = router(ctx.clone())
            .oneshot(complete_request(&token, id))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);

        assert_eq!(
            upload(&ctx, &created, ARCHIVE).await,
            StatusCode::NO_CONTENT
        );
        let response = router(ctx.clone())
            .oneshot(complete_request(&token, id))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let info: BackupInfo = json_body(response).await;
        assert_eq!(info.state, BackupState::Complete);
        assert!(info.completed_at.is_some());

        // Second complete is idempotent even if the archive vanished.
        std::fs::remove_file(dir.path().join(format!("archives/{id}.grnt"))).unwrap();
        let response = router(ctx.clone())
            .oneshot(complete_request(&token, id))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let again: BackupInfo = json_body(response).await;
        assert_eq!(again.completed_at, info.completed_at);
    }

    #[tokio::test]
    async fn complete_refuses_an_archive_of_another_size() {
        let (dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "my-cave").await;
        let id = created.backup.id;
        // Only a damaged disk could put it there; complete must notice.
        std::fs::write(dir.path().join(format!("archives/{id}.grnt")), b"short").unwrap();
        let response = router(ctx)
            .oneshot(complete_request(&token, id))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn create_rejects_invalid_upload_constraints() {
        let (_dir, ctx) = test_ctx().await;
        let pool = ctx.db.clone();
        let (token, _) = insert_key(&pool, "laptop").await;
        for (size, digest) in [
            (0, "ab".repeat(32)),
            (MAX_BACKUP_BYTES + 1, "ab".repeat(32)),
            (1234, "invalid".into()),
            (1234, "AB".repeat(32)),
        ] {
            let req = CreateBackupRequest {
                cave_name: "cave".into(),
                size_bytes: size,
                sha256_hex: digest,
            };
            let request = Request::builder()
                .method("POST")
                .uri("/api/v1/backups")
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_vec(&req).unwrap()))
                .unwrap();
            assert_eq!(
                router(ctx.clone()).oneshot(request).await.unwrap().status(),
                StatusCode::BAD_REQUEST
            );
        }
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM backups")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    #[tokio::test]
    async fn download_signs_urls_for_complete_backups_only() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "my-cave").await;
        let id = created.backup.id;
        let download_request =
            |token: &str| authed("GET", &format!("/api/v1/backups/{id}/download"), token);

        // Still pending → conflict.
        let response = router(ctx.clone())
            .oneshot(download_request(&token))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);

        assert_eq!(
            upload(&ctx, &created, ARCHIVE).await,
            StatusCode::NO_CONTENT
        );
        let response = router(ctx.clone())
            .oneshot(complete_request(&token, id))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        // Complete → a signed URL for the snapshot's archive on the server.
        let response = router(ctx.clone())
            .oneshot(download_request(&token))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let downloaded: DownloadBackupResponse = json_body(response).await;
        let expected = format!("{ORIGIN}/api/v1/backups/{id}/archive?");
        assert!(downloaded.download_url.starts_with(&expected));
        assert!(downloaded.download_expires_at > Utc::now());

        // Another key's backup → not found.
        let (foreign_token, _) = insert_key(&ctx.db, "desktop").await;
        let response = router(ctx.clone())
            .oneshot(download_request(&foreign_token))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        // Unknown id → not found.
        let unknown = authed(
            "GET",
            &format!("/api/v1/backups/{}/download", Uuid::new_v4()),
            &token,
        );
        let response = router(ctx).oneshot(unknown).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn delete_removes_pending_and_complete_backups_but_not_foreign_ones() {
        let (dir, ctx) = test_ctx().await;
        let pool = ctx.db.clone();
        let (token, _) = insert_key(&pool, "laptop").await;
        let pending = create(&ctx, &token, "my-cave").await;
        let complete = create(&ctx, &token, "my-cave").await;
        assert_eq!(
            upload(&ctx, &complete, ARCHIVE).await,
            StatusCode::NO_CONTENT
        );
        let response = router(ctx.clone())
            .oneshot(complete_request(&token, complete.backup.id))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let delete_request =
            |token: &str, id: Uuid| authed("DELETE", &format!("/api/v1/backups/{id}"), token);

        // Another key cannot delete it.
        let (foreign_token, _) = insert_key(&pool, "desktop").await;
        let response = router(ctx.clone())
            .oneshot(delete_request(&foreign_token, complete.backup.id))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let archive = dir
            .path()
            .join(format!("archives/{}.grnt", complete.backup.id));
        assert!(archive.is_file());

        // Deleting the still-pending record is allowed (abandoned upload
        // cleanup) even though its archive was never stored.
        for id in [pending.backup.id, complete.backup.id] {
            let response = router(ctx.clone())
                .oneshot(delete_request(&token, id))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NO_CONTENT);
        }
        let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM backups")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(remaining, 0);
        assert!(!archive.exists());

        // Deleting it again → 404 (row already gone).
        let response = router(ctx)
            .oneshot(delete_request(&token, pending.backup.id))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn list_is_scoped_to_the_authenticated_key() {
        let (_dir, ctx) = test_ctx().await;
        let pool = ctx.db.clone();
        let (token_a, _) = insert_key(&pool, "laptop").await;
        let (token_b, _) = insert_key(&pool, "desktop").await;

        for (token, cave) in [(&token_a, "cave-a"), (&token_b, "cave-b")] {
            let response = router(ctx.clone())
                .oneshot(create_request(token, cave))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
        }

        let response = router(ctx).oneshot(list_request(&token_a)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let listed: ListBackupsResponse = json_body(response).await;
        assert_eq!(listed.backups.len(), 1);
        assert_eq!(listed.backups[0].cave_name, "cave-a");
    }

    #[tokio::test]
    async fn list_returns_the_newest_backup_first_with_utc_timestamps() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        for cave in ["older", "newer"] {
            let response = router(ctx.clone())
                .oneshot(create_request(&token, cave))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
        }

        let response = router(ctx).oneshot(list_request(&token)).await.unwrap();
        let listed: ListBackupsResponse = json_body(response).await;
        let caves: Vec<_> = listed
            .backups
            .iter()
            .map(|b| b.cave_name.as_str())
            .collect();
        assert_eq!(caves, ["newer", "older"]);
        assert!(listed.backups[0].created_at > listed.backups[1].created_at);
        assert!(listed.backups[0].created_at <= Utc::now());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_creates_uploads_and_completes_all_succeed() {
        let (_dir, ctx) = test_ctx().await;
        let pool = ctx.db.clone();
        let (token, _) = insert_key(&pool, "laptop").await;

        let tasks: Vec<_> = (0..16)
            .map(|n| {
                let ctx = ctx.clone();
                let token = token.clone();
                tokio::spawn(async move {
                    let created = create(&ctx, &token, &format!("cave-{n}")).await;
                    assert_eq!(
                        upload(&ctx, &created, ARCHIVE).await,
                        StatusCode::NO_CONTENT
                    );
                    router(ctx)
                        .oneshot(complete_request(&token, created.backup.id))
                        .await
                        .unwrap()
                        .status()
                })
            })
            .collect();
        for task in tasks {
            assert_eq!(task.await.unwrap(), StatusCode::OK);
        }

        let complete: i64 =
            sqlx::query_scalar("SELECT count(*) FROM backups WHERE state = 'complete'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(complete, 16);
    }
}
