//! The HTTP API's router: `/api/v1/backups/...` for clients with an API key,
//! the archive transfers on signed URLs, and an unauthenticated `/healthz`.

mod archive;
mod backups;

use std::sync::Arc;

use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, post, put};
use axum::Router;
use sqlx::SqlitePool;

use crate::storage::Storage;

/// Shared state handed to every handler.
#[derive(Clone)]
pub struct AppCtx {
    pub db: SqlitePool,
    pub storage: Arc<Storage>,
}

pub fn router(ctx: AppCtx) -> Router {
    Router::new()
        .nest(
            "/api/v1",
            Router::new()
                .route("/backups", post(backups::create).get(backups::list))
                .route("/backups/{id}", delete(backups::delete))
                .route("/backups/{id}/complete", post(backups::complete))
                .route("/backups/{id}/download", get(backups::download))
                // An archive may be up to 1 GiB; the upload enforces the
                // announced size itself while it streams.
                .route(
                    "/backups/{id}/archive",
                    put(archive::upload)
                        .get(archive::download)
                        .layer(DefaultBodyLimit::disable()),
                ),
        )
        .route("/healthz", get(|| async { "ok" }))
        .with_state(ctx)
}

/// Helpers the handler tests share.
#[cfg(test)]
pub(crate) mod testing {
    use std::sync::Arc;

    use axum::body::Body;
    use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
    use axum::http::{Request, StatusCode};
    use chrono::Utc;
    use granit_api::{CreateBackupRequest, CreateBackupResponse};
    use http_body_util::BodyExt;
    use sha2::{Digest, Sha256};
    use sqlx::SqlitePool;
    use tower::ServiceExt;
    use uuid::Uuid;

    use super::{router, AppCtx};
    use crate::auth::generate_api_key;
    use crate::config::DataDir;
    use crate::storage::Storage;

    /// The archive the tests back up.
    pub const ARCHIVE: &[u8] = b"an encrypted cave archive";

    pub const ORIGIN: &str = "https://backup.example.test";

    /// A catalog and an archive store in one fresh temporary data directory,
    /// which goes when the guard drops.
    pub async fn test_ctx() -> (tempfile::TempDir, AppCtx) {
        let (dir, db) = crate::db::open_temp().await;
        let storage = Storage::open(
            &DataDir::from(dir.path().to_path_buf()),
            ORIGIN.parse().unwrap(),
        )
        .await
        .unwrap();
        let ctx = AppCtx {
            db,
            storage: Arc::new(storage),
        };
        (dir, ctx)
    }

    pub async fn insert_key(pool: &SqlitePool, name: &str) -> (String, Uuid) {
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
        .await
        .unwrap();
        (token, id)
    }

    pub fn sha256_hex(bytes: &[u8]) -> String {
        hex::encode(Sha256::digest(bytes))
    }

    /// `POST /api/v1/backups` announcing [`ARCHIVE`].
    pub fn create_request(token: &str, cave_name: &str) -> Request<Body> {
        let body = serde_json::to_string(&CreateBackupRequest {
            cave_name: cave_name.to_string(),
            size_bytes: ARCHIVE.len() as u64,
            sha256_hex: sha256_hex(ARCHIVE),
        })
        .unwrap();
        Request::builder()
            .method("POST")
            .uri("/api/v1/backups")
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .unwrap()
    }

    pub async fn create(ctx: &AppCtx, token: &str, cave_name: &str) -> CreateBackupResponse {
        let response = router(ctx.clone())
            .oneshot(create_request(token, cave_name))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        json_body(response).await
    }

    /// A request to a signed URL the server handed out, without an API key,
    /// as the desktop app sends it.
    pub fn signed_request(method: &str, url: &str, body: Body) -> Request<Body> {
        let path = url.strip_prefix(ORIGIN).unwrap();
        Request::builder()
            .method(method)
            .uri(path)
            .body(body)
            .unwrap()
    }

    /// PUT `body` to the upload URL of `created`.
    pub async fn upload(ctx: &AppCtx, created: &CreateBackupResponse, body: &[u8]) -> StatusCode {
        let request = signed_request("PUT", &created.upload_url, Body::from(body.to_vec()));
        router(ctx.clone()).oneshot(request).await.unwrap().status()
    }

    pub fn authed(method: &str, uri: &str, token: &str) -> Request<Body> {
        Request::builder()
            .method(method)
            .uri(uri)
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap()
    }

    pub async fn json_body<T: serde::de::DeserializeOwned>(
        response: axum::response::Response,
    ) -> T {
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice(&bytes).unwrap()
    }
}
