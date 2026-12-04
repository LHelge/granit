//! Browser sessions and the signed-in user.
//!
//! Signing in stores the GitHub account in `users` (keyed by its numeric id;
//! login and name refreshed each time) and starts a session: a random
//! 256-bit token in the `__Host-granit_session` cookie, of which the `sessions`
//! table keeps only the SHA-256, hashed as API keys are. A session lasts
//! [`SESSION_TTL`] and is not extended. An expired session is refused and
//! deleted when it is next presented, and every sign-in deletes all expired
//! ones. Signing out deletes the session.
//!
//! [`SignedIn`] is the extractor every page uses. It also checks the login
//! against `GITHUB_ALLOWED_USERS` on each request, so taking someone off the
//! list ends their session at their next request.

use axum::extract::{FromRequestParts, OptionalFromRequestParts};
use axum::http::request::Parts;
use axum::http::HeaderMap;
use base64::Engine;
use chrono::{DateTime, SubsecRound, Utc};
use rand::RngCore;
use sqlx::SqlitePool;

use super::cookie;
use super::WebError;
use crate::auth::hash_token;
use crate::github::GitHubUser;
use crate::routes::AppCtx;

/// The cookie that carries the session token. The `__Host-` prefix makes
/// browsers accept it only when set `Secure`, with `Path=/` and no
/// `Domain`, so no sibling subdomain can set or shadow it.
pub const SESSION_COOKIE: &str = "__Host-granit_session";

/// How long a session lasts from sign-in.
pub const SESSION_TTL: chrono::Duration = chrono::Duration::days(30);

/// A user of the web UI, as last seen at sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    /// The GitHub account's numeric id, the user's identity.
    pub github_id: i64,
    pub login: String,
    pub name: Option<String>,
}

impl User {
    /// The name to show: the GitHub display name, else the login.
    pub fn display_name(&self) -> &str {
        self.name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(&self.login)
    }
}

/// The value of a session cookie. Its `Debug` prints `[redacted]`.
pub struct SessionToken(String);

impl std::fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SessionToken([redacted])")
    }
}

impl SessionToken {
    /// The session token the request's cookie carries, if any.
    pub fn from_headers(headers: &HeaderMap) -> Option<Self> {
        cookie::read(headers, SESSION_COOKIE)
            .filter(|token| !token.is_empty())
            .map(Self)
    }

    /// Record `account` as a user (refreshing its login and name) and start
    /// a session for it. Expired sessions of anyone are deleted on the way.
    pub async fn start(db: &SqlitePool, account: &GitHubUser) -> Result<Self, sqlx::Error> {
        let mut secret = [0u8; 32];
        rand::rng().fill_bytes(&mut secret);
        let token = Self(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(secret));
        let hash = hash_token(&token.0);
        let token_hash = hash.as_slice();
        let now = Utc::now().trunc_subsecs(0);
        let expires_at = now + SESSION_TTL;

        let mut tx = db.begin().await?;
        sqlx::query!(
            "INSERT INTO users (github_id, login, name, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (github_id) DO UPDATE
             SET login = excluded.login, name = excluded.name, updated_at = excluded.updated_at",
            account.id,
            account.login,
            account.name,
            now,
            now,
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!("DELETE FROM sessions WHERE expires_at <= $1", now)
            .execute(&mut *tx)
            .await?;
        sqlx::query!(
            "INSERT INTO sessions (token_hash, user_id, created_at, expires_at)
             VALUES ($1, $2, $3, $4)",
            token_hash,
            account.id,
            now,
            expires_at,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(token)
    }

    /// The user of this session, or `None` when there is no such session
    /// or it has expired (an expired one is deleted).
    pub async fn user(&self, db: &SqlitePool) -> Result<Option<User>, sqlx::Error> {
        let hash = hash_token(&self.0);
        let token_hash = hash.as_slice();
        let Some(row) = sqlx::query!(
            r#"SELECT u.github_id AS "github_id!: i64", u.login AS "login!", u.name,
                      s.expires_at AS "expires_at!: DateTime<Utc>"
               FROM sessions s JOIN users u ON u.github_id = s.user_id
               WHERE s.token_hash = $1"#,
            token_hash,
        )
        .fetch_optional(db)
        .await?
        else {
            return Ok(None);
        };
        if row.expires_at <= Utc::now() {
            self.end(db).await?;
            return Ok(None);
        }
        Ok(Some(User {
            github_id: row.github_id,
            login: row.login,
            name: row.name,
        }))
    }

    /// End this session. Ending one that does not exist is not an error.
    pub async fn end(&self, db: &SqlitePool) -> Result<(), sqlx::Error> {
        let hash = hash_token(&self.0);
        let token_hash = hash.as_slice();
        sqlx::query!("DELETE FROM sessions WHERE token_hash = $1", token_hash)
            .execute(db)
            .await?;
        Ok(())
    }

    /// The `Set-Cookie` value that gives the browser this session.
    pub fn cookie(&self) -> String {
        cookie::set(SESSION_COOKIE, &self.0, "/", SESSION_TTL.num_seconds())
    }

    /// The `Set-Cookie` value that removes the session cookie.
    pub fn removal_cookie() -> String {
        cookie::remove(SESSION_COOKIE, "/")
    }

    /// The `Cookie` header value a browser holding this session sends.
    #[cfg(test)]
    pub fn cookie_header(&self) -> String {
        format!("{SESSION_COOKIE}={}", self.0)
    }
}

/// The signed-in user of a request. As an extractor it lets a handler run
/// only for a signed-in user on the allowlist, and sends anyone else to the
/// sign-in page; as `Option<SignedIn>` it is `None` for them instead.
#[derive(Debug)]
pub struct SignedIn {
    pub user: User,
}

impl SignedIn {
    async fn find(parts: &Parts, ctx: &AppCtx) -> Result<Option<Self>, WebError> {
        let Some(token) = SessionToken::from_headers(&parts.headers) else {
            return Ok(None);
        };
        let Some(user) = token.user(&ctx.db).await? else {
            return Ok(None);
        };
        if !ctx.web.allowed_users.allows(&user.login) {
            tracing::info!(
                "ended the session of {}, who is no longer allowed to sign in",
                user.login
            );
            token.end(&ctx.db).await?;
            return Ok(None);
        }
        Ok(Some(Self { user }))
    }
}

impl FromRequestParts<AppCtx> for SignedIn {
    type Rejection = WebError;

    async fn from_request_parts(parts: &mut Parts, ctx: &AppCtx) -> Result<Self, Self::Rejection> {
        Self::find(parts, ctx).await?.ok_or(WebError::SignedOut)
    }
}

impl OptionalFromRequestParts<AppCtx> for SignedIn {
    type Rejection = WebError;

    async fn from_request_parts(
        parts: &mut Parts,
        ctx: &AppCtx,
    ) -> Result<Option<Self>, Self::Rejection> {
        Self::find(parts, ctx).await
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::header::{COOKIE, LOCATION};
    use axum::http::{Request, StatusCode};
    use axum::routing::get;
    use axum::Router;
    use tower::ServiceExt;

    use super::*;
    use crate::routes::testing::{sign_in, test_ctx, OCTOCAT_ID, OCTOCAT_LOGIN};

    async fn session_count(db: &SqlitePool) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM sessions")
            .fetch_one(db)
            .await
            .unwrap()
    }

    /// A router with one page that requires a signed-in user.
    fn protected(ctx: AppCtx) -> Router {
        Router::new()
            .route(
                "/page",
                get(|signed_in: SignedIn| async move { signed_in.user.login }),
            )
            .with_state(ctx)
    }

    fn page_request(cookie: Option<&str>) -> Request<Body> {
        let mut request = Request::builder().uri("/page");
        if let Some(cookie) = cookie {
            request = request.header(COOKIE, cookie);
        }
        request.body(Body::empty()).unwrap()
    }

    #[tokio::test]
    async fn a_signed_out_request_to_a_page_is_sent_to_sign_in() {
        let (_dir, ctx) = test_ctx().await;
        let response = protected(ctx).oneshot(page_request(None)).await.unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[LOCATION], "/");
    }

    #[tokio::test]
    async fn a_signed_in_request_reaches_the_page() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let response = protected(ctx)
            .oneshot(page_request(Some(&cookie)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn an_unknown_token_is_signed_out() {
        let (_dir, ctx) = test_ctx().await;
        let response = protected(ctx)
            .oneshot(page_request(Some(&format!(
                "{SESSION_COOKIE}=not-a-session"
            ))))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
    }

    #[tokio::test]
    async fn an_expired_session_is_refused_and_deleted() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let past = Utc::now() - chrono::Duration::seconds(1);
        sqlx::query!("UPDATE sessions SET expires_at = $1", past)
            .execute(&ctx.db)
            .await
            .unwrap();
        let response = protected(ctx.clone())
            .oneshot(page_request(Some(&cookie)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(session_count(&ctx.db).await, 0);
    }

    #[tokio::test]
    async fn a_user_taken_off_the_allowlist_loses_the_session() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, 4242, "former-member").await;
        let response = protected(ctx.clone())
            .oneshot(page_request(Some(&cookie)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(session_count(&ctx.db).await, 0);
    }

    #[tokio::test]
    async fn a_sign_in_removes_expired_sessions_and_stores_only_a_hash() {
        let (_dir, ctx) = test_ctx().await;
        sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let past = Utc::now() - chrono::Duration::seconds(1);
        sqlx::query!("UPDATE sessions SET expires_at = $1", past)
            .execute(&ctx.db)
            .await
            .unwrap();
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        assert_eq!(session_count(&ctx.db).await, 1);
        let token = cookie.strip_prefix(&format!("{SESSION_COOKIE}=")).unwrap();
        let stored: Vec<u8> = sqlx::query_scalar("SELECT token_hash FROM sessions")
            .fetch_one(&ctx.db)
            .await
            .unwrap();
        assert_eq!(stored, hash_token(token));
    }

    #[tokio::test]
    async fn signing_in_again_refreshes_the_login_and_name() {
        let (_dir, ctx) = test_ctx().await;
        let account = GitHubUser {
            id: 7,
            login: "old-login".into(),
            name: None,
        };
        SessionToken::start(&ctx.db, &account).await.unwrap();
        let renamed = GitHubUser {
            id: 7,
            login: "new-login".into(),
            name: Some("New Name".into()),
        };
        let token = SessionToken::start(&ctx.db, &renamed).await.unwrap();
        let user = token.user(&ctx.db).await.unwrap().unwrap();
        assert_eq!(user.login, "new-login");
        assert_eq!(user.display_name(), "New Name");
        let users: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
            .fetch_one(&ctx.db)
            .await
            .unwrap();
        assert_eq!(users, 1);
    }

    #[test]
    fn the_login_is_shown_when_there_is_no_name() {
        let user = User {
            github_id: 1,
            login: "octocat".into(),
            name: Some(" ".into()),
        };
        assert_eq!(user.display_name(), "octocat");
    }
}
