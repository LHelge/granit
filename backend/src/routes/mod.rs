//! The server's router: the HTTP API, `/api/v1/backups/...` for clients with
//! an API key, the archive transfers on signed URLs, an unauthenticated
//! `/healthz`, and the web UI of [`crate::web`].

mod archive;
mod backups;

use std::sync::Arc;

use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, post, put};
use axum::Router;
use sqlx::SqlitePool;

use crate::config::RetentionKeep;
use crate::storage::Storage;
use crate::web::WebConfig;

/// Shared state handed to every handler.
#[derive(Clone)]
pub struct AppCtx {
    pub db: SqlitePool,
    pub storage: Arc<Storage>,
    pub web: Arc<WebConfig>,
    /// How many complete snapshots of each cave to keep (`RETENTION_KEEP`);
    /// `None` keeps them all. Completing a backup applies it.
    pub retention: Option<RetentionKeep>,
}

pub fn router(ctx: AppCtx) -> Router {
    Router::new()
        .merge(crate::web::router(ctx.clone()))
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
                )
                // Without it, the web UI's HTML "not found" page would
                // answer unknown API paths too.
                .fallback(|| async { crate::error::ServerError::UnknownEndpoint }),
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
    use crate::auth::UserKeys;
    use crate::config::{DataDir, GitHubConfig};
    use crate::github::{GitHub, GitHubUser};
    use crate::secret::Secret;
    use crate::storage::Storage;
    use crate::web::session::SessionToken;
    use crate::web::WebConfig;

    /// The archive the tests back up.
    pub const ARCHIVE: &[u8] = b"an encrypted cave archive";

    pub const ORIGIN: &str = "https://backup.example.test";

    /// The client secret of the test OAuth app.
    pub const TEST_CLIENT_SECRET: &str = "test-client-secret";

    /// The logins the test server allows to sign in.
    pub const ALLOWED_USERS: &str = "octocat,monalisa";

    /// A GitHub account on [`ALLOWED_USERS`].
    pub const OCTOCAT_ID: i64 = 583231;
    pub const OCTOCAT_LOGIN: &str = "octocat";

    /// Another GitHub account on [`ALLOWED_USERS`].
    pub const MONALISA_ID: i64 = 2;
    pub const MONALISA_LOGIN: &str = "monalisa";

    /// A catalog and an archive store in one fresh temporary data directory,
    /// which goes when the guard drops. GitHub is out of reach: a sign-in
    /// that gets as far as asking it fails.
    pub async fn test_ctx() -> (tempfile::TempDir, AppCtx) {
        test_ctx_with_github("http://127.0.0.1:1").await
    }

    /// [`test_ctx`] with GitHub (both its web and its API base) at
    /// `github_base`, a fake on the loopback.
    pub async fn test_ctx_with_github(github_base: &str) -> (tempfile::TempDir, AppCtx) {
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
            web: Arc::new(web_config(github_base, ALLOWED_USERS)),
            retention: None,
        };
        (dir, ctx)
    }

    /// `ctx` keeping `keep` complete snapshots of each cave: the same
    /// catalog and archives, as after a restart with `RETENTION_KEEP` set.
    pub fn with_retention(ctx: &AppCtx, keep: u32) -> AppCtx {
        AppCtx {
            retention: Some(keep.to_string().parse().unwrap()),
            ..ctx.clone()
        }
    }

    /// `ctx` with `allowed_users` (comma-separated) as the allowlist: the
    /// same catalog and archives, as after a restart with a new list.
    pub fn with_allowed_users(ctx: &AppCtx, allowed_users: &str) -> AppCtx {
        AppCtx {
            web: Arc::new(web_config("http://127.0.0.1:1", allowed_users)),
            ..ctx.clone()
        }
    }

    fn web_config(github_base: &str, allowed_users: &str) -> WebConfig {
        let github = GitHubConfig {
            client_id: "test-client-id".to_string(),
            client_secret: Secret::new(TEST_CLIENT_SECRET.to_string()),
            allowed_users: allowed_users.parse().unwrap(),
        };
        WebConfig {
            github: GitHub::with_base_urls(&github, github_base, github_base),
            allowed_users: github.allowed_users,
            origin: ORIGIN.parse().unwrap(),
        }
    }

    /// Sign the GitHub account `github_id` with `login` in, without GitHub,
    /// and return the `Cookie` header value of its session. Pages accept the
    /// session only while `login` is on [`ALLOWED_USERS`].
    pub async fn sign_in(ctx: &AppCtx, github_id: i64, login: &str) -> String {
        let account = GitHubUser {
            id: github_id,
            login: login.to_string(),
            name: None,
        };
        SessionToken::start(&ctx.db, &account)
            .await
            .unwrap()
            .cookie_header()
    }

    /// A request to a web page as a browser signed in with `cookie` sends
    /// it: with this server's `Origin` on anything but a `GET`.
    pub fn page_request(method: &str, uri: &str, cookie: &str, body: Body) -> Request<Body> {
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header(axum::http::header::COOKIE, cookie);
        if method != "GET" {
            request = request.header(axum::http::header::ORIGIN, ORIGIN);
        }
        request.body(body).unwrap()
    }

    /// Record the GitHub account `github_id` as a user, as a sign-in does,
    /// unless it is one already.
    pub async fn add_user(pool: &SqlitePool, github_id: i64, login: &str) {
        let now = Utc::now();
        sqlx::query!(
            "INSERT INTO users (github_id, login, created_at, updated_at) VALUES ($1, $2, $3, $4)
             ON CONFLICT (github_id) DO NOTHING",
            github_id,
            login,
            now,
            now,
        )
        .execute(pool)
        .await
        .unwrap();
    }

    /// A new API key of the octocat user named `name`: its token and id.
    pub async fn insert_key(pool: &SqlitePool, name: &str) -> (String, Uuid) {
        insert_key_for(pool, OCTOCAT_ID, OCTOCAT_LOGIN, name).await
    }

    /// A new API key named `name` of the user `github_id` (recorded as a
    /// user first when it is not one yet): its token and id.
    pub async fn insert_key_for(
        pool: &SqlitePool,
        github_id: i64,
        login: &str,
        name: &str,
    ) -> (String, Uuid) {
        add_user(pool, github_id, login).await;
        let (key, token) = UserKeys::of(github_id)
            .create(pool, &name.parse().unwrap())
            .await
            .unwrap();
        (token.expose().to_string(), key.id)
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
