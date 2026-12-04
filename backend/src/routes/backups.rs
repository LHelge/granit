//! The `/api/v1/backups` handlers: create, complete, download, delete, list.
//!
//! A backup is a catalog row owned by one user plus an encrypted archive in
//! the data directory. Creating one records a pending row, with the announced
//! size and SHA-256, the caller's user and the key that created it, and
//! returns a signed upload URL (served by `super::archive`, which stores only
//! a body of exactly that size and digest); completing it checks that the
//! archive is stored before marking the row complete. Every query is scoped
//! to the user of the caller's key, so any key of that user reaches the
//! backup and another user's backup is "not found". Listing and deleting go
//! through [`UserBackups`], which the web UI shares.

use axum::extract::{Path, State};
use axum::Json;
use chrono::{DateTime, Utc};
use granit_api::{
    BackupInfo, CreateBackupRequest, CreateBackupResponse, DownloadBackupResponse,
    ListBackupsResponse,
};
use uuid::Uuid;

use crate::auth::AuthedKey;
use crate::backups::{BackupRow, UserBackups};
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
        r#"INSERT INTO backups
               (id, user_id, api_key_id, cave_name, size_bytes, sha256_hex, created_at)
           VALUES ($1, $2, $3, $4, $5, $6, $7)
           RETURNING id AS "id: Uuid", cave_name, size_bytes, sha256_hex, state,
                     created_at AS "created_at: DateTime<Utc>",
                     completed_at AS "completed_at?: DateTime<Utc>""#,
        id,
        auth.user_id,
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
        "SELECT size_bytes, state FROM backups WHERE id = $1 AND user_id = $2",
        id,
        auth.user_id,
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
        "SELECT state FROM backups WHERE id = $1 AND user_id = $2",
        id,
        auth.user_id,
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
    UserBackups::of(auth.user_id)
        .delete(&ctx.db, &ctx.storage, id)
        .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// `GET /api/v1/backups` — all snapshots of the key's user, newest first.
pub async fn list(
    State(ctx): State<AppCtx>,
    auth: AuthedKey,
) -> Result<Json<ListBackupsResponse>, ServerError> {
    let backups = UserBackups::of(auth.user_id)
        .list(&ctx.db)
        .await?
        .into_iter()
        .map(|backup| backup.info)
        .collect();
    Ok(Json(ListBackupsResponse { backups }))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
    use axum::http::{Request, StatusCode};
    use granit_api::BackupState;
    use tower::ServiceExt;

    use super::*;
    use crate::routes::router;
    use crate::routes::testing::{
        authed, create, create_request, insert_key, insert_key_for, json_body, test_ctx, upload,
        with_allowed_users, ARCHIVE, MONALISA_ID, MONALISA_LOGIN, ORIGIN,
    };

    /// A key of another user than [`insert_key`]'s.
    async fn foreign_key(ctx: &AppCtx) -> String {
        insert_key_for(&ctx.db, MONALISA_ID, MONALISA_LOGIN, "desktop")
            .await
            .0
    }

    async fn complete_backup(ctx: &AppCtx, token: &str, cave: &str) -> Uuid {
        let created = create(ctx, token, cave).await;
        assert_eq!(upload(ctx, &created, ARCHIVE).await, StatusCode::NO_CONTENT);
        let response = router(ctx.clone())
            .oneshot(complete_request(token, created.backup.id))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        created.backup.id
    }

    async fn last_used_at(ctx: &AppCtx, id: Uuid) -> Option<DateTime<Utc>> {
        sqlx::query_scalar("SELECT last_used_at FROM api_keys WHERE id = $1")
            .bind(id)
            .fetch_one(&ctx.db)
            .await
            .unwrap()
    }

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

        // Another user's backup → not found.
        let foreign_token = foreign_key(&ctx).await;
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

        // Another user's key cannot delete it.
        let foreign_token = foreign_key(&ctx).await;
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
    async fn list_is_scoped_to_the_user_of_the_key() {
        let (_dir, ctx) = test_ctx().await;
        let (token_a, _) = insert_key(&ctx.db, "laptop").await;
        let token_b = foreign_key(&ctx).await;

        for (token, cave) in [(&token_a, "cave-a"), (&token_b, "cave-b")] {
            let response = router(ctx.clone())
                .oneshot(create_request(token, cave))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
        }

        for (token, cave) in [(&token_a, "cave-a"), (&token_b, "cave-b")] {
            let response = router(ctx.clone())
                .oneshot(list_request(token))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let listed: ListBackupsResponse = json_body(response).await;
            assert_eq!(listed.backups.len(), 1);
            assert_eq!(listed.backups[0].cave_name, cave);
        }
    }

    #[tokio::test]
    async fn a_second_key_of_the_same_user_reaches_the_first_keys_backups() {
        let (_dir, ctx) = test_ctx().await;
        let (laptop, _) = insert_key(&ctx.db, "laptop").await;
        let (desktop, _) = insert_key(&ctx.db, "desktop").await;
        let pending = create(&ctx, &laptop, "my-cave").await.backup.id;
        let complete = complete_backup(&ctx, &laptop, "my-cave").await;

        let response = router(ctx.clone())
            .oneshot(list_request(&desktop))
            .await
            .unwrap();
        let listed: ListBackupsResponse = json_body(response).await;
        let mut ids: Vec<_> = listed.backups.iter().map(|b| b.id).collect();
        ids.sort();
        let mut expected = vec![pending, complete];
        expected.sort();
        assert_eq!(ids, expected);

        let download = authed(
            "GET",
            &format!("/api/v1/backups/{complete}/download"),
            &desktop,
        );
        let response = router(ctx.clone()).oneshot(download).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let delete = authed("DELETE", &format!("/api/v1/backups/{pending}"), &desktop);
        let response = router(ctx).oneshot(delete).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn a_new_backup_records_the_key_that_created_it() {
        let (_dir, ctx) = test_ctx().await;
        let (token, key_id) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "my-cave").await;
        let stored: Uuid = sqlx::query_scalar("SELECT api_key_id FROM backups WHERE id = $1")
            .bind(created.backup.id)
            .fetch_one(&ctx.db)
            .await
            .unwrap();
        assert_eq!(stored, key_id);
    }

    #[tokio::test]
    async fn revoking_a_key_refuses_it_and_keeps_its_backups_for_the_other_keys() {
        let (dir, ctx) = test_ctx().await;
        let (laptop, laptop_id) = insert_key(&ctx.db, "laptop").await;
        let (desktop, _) = insert_key(&ctx.db, "desktop").await;
        let id = complete_backup(&ctx, &laptop, "my-cave").await;

        let revoked = crate::auth::UserKeys::of(crate::routes::testing::OCTOCAT_ID)
            .revoke(&ctx.db, laptop_id)
            .await
            .unwrap();
        assert!(revoked);

        let response = router(ctx.clone())
            .oneshot(list_request(&laptop))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let response = router(ctx).oneshot(list_request(&desktop)).await.unwrap();
        let listed: ListBackupsResponse = json_body(response).await;
        assert_eq!(listed.backups.len(), 1);
        assert_eq!(listed.backups[0].id, id);
        assert!(dir.path().join(format!("archives/{id}.grnt")).is_file());
    }

    #[tokio::test]
    async fn a_request_records_the_keys_last_use_at_most_once_per_resolution() {
        let (_dir, ctx) = test_ctx().await;
        let (token, id) = insert_key(&ctx.db, "laptop").await;
        assert!(last_used_at(&ctx, id).await.is_none());

        let response = router(ctx.clone())
            .oneshot(list_request(&token))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let first = last_used_at(&ctx, id).await.unwrap();
        assert!(first <= Utc::now());

        // A second request soon after leaves the recorded time alone.
        router(ctx.clone())
            .oneshot(list_request(&token))
            .await
            .unwrap();
        assert_eq!(last_used_at(&ctx, id).await, Some(first));

        // Once the recorded time is older than the resolution, it moves.
        let stale = Utc::now() - crate::auth::LAST_USED_RESOLUTION - chrono::Duration::seconds(1);
        sqlx::query("UPDATE api_keys SET last_used_at = $2 WHERE id = $1")
            .bind(id)
            .bind(stale)
            .execute(&ctx.db)
            .await
            .unwrap();
        router(ctx.clone())
            .oneshot(list_request(&token))
            .await
            .unwrap();
        assert!(last_used_at(&ctx, id).await.unwrap() > stale + chrono::Duration::seconds(1));
    }

    #[tokio::test]
    async fn a_failed_last_use_write_does_not_fail_the_request() {
        let (_dir, ctx) = test_ctx().await;
        let (token, id) = insert_key(&ctx.db, "laptop").await;
        // Make the bookkeeping write fail, as a catalog locked past the
        // busy timeout would.
        sqlx::query(
            "CREATE TRIGGER refuse_last_use BEFORE UPDATE OF last_used_at ON api_keys
             BEGIN SELECT RAISE(ABORT, 'catalog busy'); END",
        )
        .execute(&ctx.db)
        .await
        .unwrap();

        let response = router(ctx.clone())
            .oneshot(list_request(&token))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(last_used_at(&ctx, id).await.is_none());
    }

    #[tokio::test]
    async fn a_key_of_a_user_off_the_allowlist_is_refused_until_they_are_back() {
        let (_dir, ctx) = test_ctx().await;
        let (former, _) = insert_key_for(&ctx.db, 4242, "former-member", "laptop").await;
        let (octocat, _) = insert_key(&ctx.db, "laptop").await;
        let id = complete_backup(
            &with_allowed_users(&ctx, "octocat,former-member"),
            &former,
            "cave",
        )
        .await;

        let response = router(ctx.clone())
            .oneshot(list_request(&former))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let response = router(ctx.clone())
            .oneshot(authed(
                "GET",
                &format!("/api/v1/backups/{id}/download"),
                &former,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

        // Another user's key is unaffected.
        let response = router(ctx.clone())
            .oneshot(list_request(&octocat))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        // Back on the list, the key and its backup are there again.
        let back = with_allowed_users(&ctx, "octocat,former-member");
        let response = router(back).oneshot(list_request(&former)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let listed: ListBackupsResponse = json_body(response).await;
        assert_eq!(listed.backups.len(), 1);
        assert_eq!(listed.backups[0].id, id);
    }

    #[tokio::test]
    async fn a_failed_request_records_no_use() {
        let (_dir, ctx) = test_ctx().await;
        let (_token, id) = insert_key(&ctx.db, "laptop").await;
        router(ctx.clone())
            .oneshot(list_request("grnt_not-a-real-token"))
            .await
            .unwrap();
        assert!(last_used_at(&ctx, id).await.is_none());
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
