//! `/api/v1/backups/{id}/archive`: the archive itself, sent to and fetched
//! from the signed URLs that `create` and `download` hand out.
//!
//! These requests carry no API key: the URL's signature is the credential
//! (see `crate::storage`), and the catalog row says what the archive must be.
//! A bad or expired signature is a 403.

use axum::body::{Body, HttpBody};
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::header::{CONTENT_LENGTH, CONTENT_TYPE};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use tokio_util::io::ReaderStream;
use uuid::Uuid;

use crate::error::ServerError;
use crate::routes::AppCtx;
use crate::storage::{StorageError, UrlSignature};

/// The signature in a request's query. A query that does not parse (a
/// repeated parameter, say) is a bad signature, answered with a 403 and an
/// `ApiErrorBody` like any other bad link, not with axum's plain-text 400.
pub struct SignedQuery(UrlSignature);

impl<S: Send + Sync> FromRequestParts<S> for SignedQuery {
    type Rejection = ServerError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let Query(signature) = Query::<UrlSignature>::from_request_parts(parts, state)
            .await
            .map_err(|_| StorageError::BadSignature)?;
        Ok(Self(signature))
    }
}

/// `PUT` — store the archive of a pending backup. The body must have exactly
/// the size and SHA-256 the backup announced; it is streamed to disk, never
/// held in memory. Write-once: a backup whose archive is stored answers 409.
pub async fn upload(
    State(ctx): State<AppCtx>,
    Path(id): Path<Uuid>,
    SignedQuery(signature): SignedQuery,
    body: Body,
) -> Result<StatusCode, ServerError> {
    let grant = ctx.storage.authorize_upload(id, &signature)?;
    let row = sqlx::query!(
        "SELECT size_bytes, sha256_hex, state FROM backups WHERE id = $1",
        id,
    )
    .fetch_optional(&ctx.db)
    .await?
    .ok_or(ServerError::NotFound)?;
    if row.state == "complete" || ctx.storage.has_archive(id).await? {
        return Err(StorageError::AlreadyStored.into());
    }
    let size_bytes = u64::try_from(row.size_bytes).unwrap_or(0);
    // A declared length over the announced size is refused before reading.
    if body.size_hint().lower() > size_bytes {
        return Err(StorageError::TooLarge.into());
    }
    ctx.storage
        .receive(grant, size_bytes, &row.sha256_hex, body)
        .await?;

    // The backup may have been deleted while its archive streamed in; its
    // delete removed the row before the archive, so the archive goes here.
    let still_there = sqlx::query_scalar!("SELECT count(*) FROM backups WHERE id = $1", id)
        .fetch_one(&ctx.db)
        .await?;
    if still_there == 0 {
        ctx.storage.delete(id).await?;
        return Err(ServerError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `GET` — stream the archive of a complete backup, with its length.
pub async fn download(
    State(ctx): State<AppCtx>,
    Path(id): Path<Uuid>,
    SignedQuery(signature): SignedQuery,
) -> Result<Response, ServerError> {
    let grant = ctx.storage.authorize_download(id, &signature)?;
    let state = sqlx::query_scalar!("SELECT state FROM backups WHERE id = $1", id)
        .fetch_optional(&ctx.db)
        .await?
        .ok_or(ServerError::NotFound)?;
    if state != "complete" {
        return Err(ServerError::Conflict(
            "backup upload has not been completed".to_string(),
        ));
    }
    let archive = ctx
        .storage
        .open_archive(grant)
        .await?
        .ok_or(ServerError::NotFound)?;
    let headers = [
        (
            CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        ),
        (CONTENT_LENGTH, HeaderValue::from(archive.size_bytes)),
    ];
    Ok((headers, Body::from_stream(ReaderStream::new(archive.file))).into_response())
}

#[cfg(test)]
mod tests {
    use axum::http::Request;
    use granit_api::{BackupInfo, BackupState, CreateBackupResponse, DownloadBackupResponse};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use super::*;
    use crate::routes::router;
    use crate::routes::testing::{
        authed, create, insert_key, json_body, sha256_hex, signed_request, test_ctx, upload,
        ARCHIVE,
    };

    fn archive_count(dir: &tempfile::TempDir) -> usize {
        std::fs::read_dir(dir.path().join("archives"))
            .unwrap()
            .count()
    }

    fn tmp_count(dir: &tempfile::TempDir) -> usize {
        std::fs::read_dir(dir.path().join("tmp")).unwrap().count()
    }

    async fn complete(ctx: &AppCtx, token: &str, id: Uuid) -> StatusCode {
        let request = authed("POST", &format!("/api/v1/backups/{id}/complete"), token);
        router(ctx.clone()).oneshot(request).await.unwrap().status()
    }

    async fn download_url(ctx: &AppCtx, token: &str, id: Uuid) -> String {
        let request = authed("GET", &format!("/api/v1/backups/{id}/download"), token);
        let response = router(ctx.clone()).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        json_body::<DownloadBackupResponse>(response)
            .await
            .download_url
    }

    async fn error_message(response: Response) -> String {
        json_body::<granit_api::ApiErrorBody>(response)
            .await
            .message
    }

    /// The whole life of a backup as the desktop app drives it, over real
    /// HTTP with the same calls its client makes: create, PUT the archive to
    /// the upload URL with no API key, complete, fetch the download URL with
    /// a plain GET, delete.
    #[tokio::test]
    async fn a_backup_goes_through_create_upload_complete_download_and_delete() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let (dir, db) = crate::db::open_temp().await;
        let storage = crate::storage::Storage::open(
            &crate::config::DataDir::from(dir.path().to_path_buf()),
            origin.parse().unwrap(),
        )
        .await
        .unwrap();
        let ctx = AppCtx {
            db,
            storage: std::sync::Arc::new(storage),
        };
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        tokio::spawn(async move { axum::serve(listener, router(ctx)).await });

        // Larger than the router's default 2 MiB body limit.
        let archive: Vec<u8> = (0..3 * 1024 * 1024).map(|n| (n % 251) as u8).collect();
        let http = reqwest::Client::new();
        let created: CreateBackupResponse = http
            .post(format!("{origin}/api/v1/backups"))
            .bearer_auth(&token)
            .json(&granit_api::CreateBackupRequest {
                cave_name: "my-cave".into(),
                size_bytes: archive.len() as u64,
                sha256_hex: sha256_hex(&archive),
            })
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(created.upload_url.starts_with(&origin));

        let mut put = http.put(&created.upload_url).body(archive.clone());
        for (name, value) in &created.upload_headers {
            put = put.header(name, value);
        }
        let uploaded = put.send().await.unwrap();
        assert!(uploaded.status().is_success(), "{}", uploaded.status());

        let id = created.backup.id;
        let completed: BackupInfo = http
            .post(format!("{origin}/api/v1/backups/{id}/complete"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(completed.state, BackupState::Complete);

        let download: DownloadBackupResponse = http
            .get(format!("{origin}/api/v1/backups/{id}/download"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let fetched = http.get(&download.download_url).send().await.unwrap();
        assert_eq!(fetched.status(), reqwest::StatusCode::OK);
        assert_eq!(fetched.content_length(), Some(archive.len() as u64));
        assert_eq!(fetched.bytes().await.unwrap().as_ref(), archive.as_slice());

        let deleted = http
            .delete(format!("{origin}/api/v1/backups/{id}"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(deleted.status(), reqwest::StatusCode::NO_CONTENT);
        assert_eq!(archive_count(&dir), 0);
        assert_eq!(
            http.get(&download.download_url)
                .send()
                .await
                .unwrap()
                .status(),
            reqwest::StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn a_second_upload_is_refused() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "cave").await;
        assert_eq!(
            upload(&ctx, &created, ARCHIVE).await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(upload(&ctx, &created, ARCHIVE).await, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn an_upload_after_completion_is_refused() {
        let (dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "cave").await;
        assert_eq!(
            upload(&ctx, &created, ARCHIVE).await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            complete(&ctx, &token, created.backup.id).await,
            StatusCode::OK
        );
        // Even with the file gone, a complete backup takes no new archive.
        std::fs::remove_file(
            dir.path()
                .join(format!("archives/{}.grnt", created.backup.id)),
        )
        .unwrap();
        assert_eq!(upload(&ctx, &created, ARCHIVE).await, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn an_upload_with_other_bytes_is_a_bad_request_and_stores_nothing() {
        let (dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "cave").await;
        let other = vec![b'x'; ARCHIVE.len()];
        assert_eq!(
            upload(&ctx, &created, &other).await,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(archive_count(&dir), 0);
        assert_eq!(tmp_count(&dir), 0);
        assert_eq!(
            complete(&ctx, &token, created.backup.id).await,
            StatusCode::CONFLICT
        );
    }

    #[tokio::test]
    async fn an_oversized_upload_is_refused_and_stores_nothing() {
        let (dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "cave").await;
        let longer = [ARCHIVE, b"more"].concat();
        assert_eq!(
            upload(&ctx, &created, &longer).await,
            StatusCode::PAYLOAD_TOO_LARGE
        );
        assert_eq!(archive_count(&dir), 0);
        assert_eq!(tmp_count(&dir), 0);
    }

    #[tokio::test]
    async fn an_oversized_upload_without_a_length_is_refused_while_streaming() {
        let (dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "cave").await;
        let longer = [ARCHIVE, b"more"].concat();
        // A stream body declares no length, so only the streaming check sees it.
        let body = Body::from_stream(ReaderStream::with_capacity(std::io::Cursor::new(longer), 4));
        let request = signed_request("PUT", &created.upload_url, body);
        let response = router(ctx.clone()).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(archive_count(&dir), 0);
        assert_eq!(tmp_count(&dir), 0);
    }

    #[tokio::test]
    async fn a_tampered_upload_url_is_forbidden_with_an_error_body() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "cave").await;
        let tampered = created.upload_url.replace("signature=", "signature=00");
        let request = signed_request("PUT", &tampered, Body::from(ARCHIVE));
        let response = router(ctx).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(error_message(response).await, "the link is not valid");
    }

    #[tokio::test]
    async fn a_repeated_query_parameter_is_forbidden_with_an_error_body() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "cave").await;
        let repeated = created
            .upload_url
            .replace("?expires=", "?expires=1&expires=");
        let request = signed_request("PUT", &repeated, Body::from(ARCHIVE));
        let response = router(ctx).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(error_message(response).await, "the link is not valid");
    }

    #[tokio::test]
    async fn an_upload_url_without_its_query_is_forbidden() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "cave").await;
        let bare = created.upload_url.split_once('?').unwrap().0;
        let request = signed_request("PUT", bare, Body::from(ARCHIVE));
        let response = router(ctx).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn an_upload_url_does_not_download() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "cave").await;
        assert_eq!(
            upload(&ctx, &created, ARCHIVE).await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            complete(&ctx, &token, created.backup.id).await,
            StatusCode::OK
        );
        let request = signed_request("GET", &created.upload_url, Body::empty());
        let response = router(ctx).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn an_upload_for_a_deleted_backup_is_not_found_and_stores_nothing() {
        let (dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "cave").await;
        let request = authed(
            "DELETE",
            &format!("/api/v1/backups/{}", created.backup.id),
            &token,
        );
        let response = router(ctx.clone()).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_eq!(upload(&ctx, &created, ARCHIVE).await, StatusCode::NOT_FOUND);
        assert_eq!(archive_count(&dir), 0);
        assert_eq!(tmp_count(&dir), 0);
    }

    #[tokio::test]
    async fn a_pending_backup_does_not_download() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "cave").await;
        assert_eq!(
            upload(&ctx, &created, ARCHIVE).await,
            StatusCode::NO_CONTENT
        );
        // A download URL is only handed out for a complete backup; sign one
        // directly to check the archive route refuses it on its own.
        let url = ctx.storage.download_url(created.backup.id);
        let request = signed_request("GET", &url.url, Body::empty());
        let response = router(ctx).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn a_download_streams_the_archive_with_its_length() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "cave").await;
        assert_eq!(
            upload(&ctx, &created, ARCHIVE).await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            complete(&ctx, &token, created.backup.id).await,
            StatusCode::OK
        );
        let url = download_url(&ctx, &token, created.backup.id).await;
        let response = router(ctx)
            .oneshot(signed_request("GET", &url, Body::empty()))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[CONTENT_LENGTH],
            ARCHIVE.len().to_string().as_str()
        );
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(bytes.as_ref(), ARCHIVE);
    }

    #[tokio::test]
    async fn a_download_url_does_not_upload() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let created = create(&ctx, &token, "cave").await;
        let url = ctx.storage.download_url(created.backup.id);
        let request: Request<Body> = signed_request("PUT", &url.url, Body::from(ARCHIVE));
        let response = router(ctx).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
}
