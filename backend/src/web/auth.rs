//! Signing in with GitHub and signing out.
//!
//! `GET /auth/github` puts a random `state` in a short-lived cookie scoped to
//! `/auth/github` and redirects to GitHub, asking for no scope. GitHub sends
//! the browser back to `GET /auth/github/callback` with a code and the same
//! `state`; a callback whose `state` is not the cookie's is refused before
//! GitHub is asked anything, so a sign-in cannot be started on another
//! browser's behalf. The code is exchanged for the account, which must be on
//! `GITHUB_ALLOWED_USERS` before anything is stored; then a session starts.
//! The state cookie is removed on every callback, whatever its outcome.
//! `POST /logout` ends the session.

use axum::extract::{Query, State};
use axum::http::header::SET_COOKIE;
use axum::http::HeaderMap;
use axum::response::{AppendHeaders, IntoResponse, Redirect, Response};
use base64::Engine;
use rand::Rng;
use serde::Deserialize;

use super::cookie;
use super::pages::{render, SignInPage};
use super::session::SessionToken;
use super::WebError;
use crate::routes::AppCtx;

/// The cookie that holds the OAuth `state` while the browser is at GitHub.
/// The `__Secure-` prefix makes browsers refuse it unless it was set
/// `Secure` from a secure origin, so a sibling subdomain cannot plant one
/// over HTTP. (`__Host-` would need `Path=/`.)
const STATE_COOKIE: &str = "__Secure-granit_oauth_state";
/// The path the state cookie is sent to: the start and the callback.
const STATE_PATH: &str = "/auth/github";
/// How long a sign-in at GitHub may take.
const STATE_TTL_SECS: i64 = 10 * 60;

/// What GitHub sends back to the callback: a code and the state, or an
/// error (such as `access_denied` when the user cancels) and the state.
#[derive(Deserialize)]
pub struct Callback {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

/// `GET /auth/github`: start a sign-in at GitHub.
pub async fn start(State(ctx): State<AppCtx>) -> Response {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    let state = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let target = ctx
        .web
        .github
        .authorize_url(&state, &ctx.web.callback_url());
    (
        AppendHeaders([(
            SET_COOKIE,
            cookie::set(STATE_COOKIE, &state, STATE_PATH, STATE_TTL_SECS),
        )]),
        Redirect::to(&target),
    )
        .into_response()
}

/// `GET /auth/github/callback`: finish a sign-in.
pub async fn callback(
    State(ctx): State<AppCtx>,
    headers: HeaderMap,
    Query(callback): Query<Callback>,
) -> Response {
    let outcome = finish(&ctx, &headers, callback).await;
    (
        AppendHeaders([(SET_COOKIE, cookie::remove(STATE_COOKIE, STATE_PATH))]),
        outcome,
    )
        .into_response()
}

async fn finish(
    ctx: &AppCtx,
    headers: &HeaderMap,
    callback: Callback,
) -> Result<Response, WebError> {
    let expected = cookie::read(headers, STATE_COOKIE).filter(|state| !state.is_empty());
    match (expected, callback.state) {
        (Some(expected), Some(given)) if expected == given => {}
        _ => return Err(WebError::BadState),
    }
    if let Some(error) = callback.error {
        tracing::info!("GitHub sign-in ended without a code: {error}");
        let notice = if error == "access_denied" {
            "The sign-in was cancelled at GitHub."
        } else {
            "GitHub did not complete the sign-in. Please try again."
        };
        return Ok(render(&SignInPage::new(Some(notice)))?.into_response());
    }
    let code = callback
        .code
        .filter(|code| !code.is_empty())
        .ok_or(WebError::BadRequest("GitHub sent no sign-in code"))?;

    let account = ctx
        .web
        .github
        .user_for_code(&code, &ctx.web.callback_url())
        .await?;
    if !ctx.web.allowed_users.allows(&account.login) {
        tracing::info!(
            "refused a sign-in by {}, who is not in GITHUB_ALLOWED_USERS",
            account.login
        );
        return Err(WebError::NotAllowed {
            login: account.login,
        });
    }
    let token = SessionToken::start(&ctx.db, &account).await?;
    tracing::info!("{} signed in", account.login);
    Ok((
        AppendHeaders([(SET_COOKIE, token.cookie())]),
        Redirect::to("/"),
    )
        .into_response())
}

/// `POST /logout`: end the session, if there is one, and go to the sign-in
/// page.
pub async fn logout(State(ctx): State<AppCtx>, headers: HeaderMap) -> Result<Response, WebError> {
    if let Some(token) = SessionToken::from_headers(&headers) {
        token.end(&ctx.db).await?;
    }
    Ok((
        AppendHeaders([(SET_COOKIE, SessionToken::removal_cookie())]),
        Redirect::to("/"),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::header::{COOKIE, LOCATION, ORIGIN};
    use axum::http::{Request, StatusCode};
    use axum::routing::{get, post};
    use axum::{Form, Json, Router};
    use http_body_util::BodyExt;
    use serde_json::json;
    use sqlx::SqlitePool;
    use tower::ServiceExt;

    use super::*;
    use crate::routes::router;
    use crate::routes::testing::{
        page_request, sign_in, test_ctx, test_ctx_with_github, OCTOCAT_ID, OCTOCAT_LOGIN,
        ORIGIN as SERVER, TEST_CLIENT_SECRET,
    };
    use crate::web::session::SESSION_COOKIE;

    /// The fake GitHub's token exchange: `code-octocat` and `code-stranger`
    /// are valid codes, `code-down` makes it fail with a 500, and anything
    /// else (or a wrong client secret) is refused as GitHub refuses it.
    async fn fake_token(Form(form): Form<Vec<(String, String)>>) -> Response {
        let field = |name: &str| {
            form.iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        if field("client_secret") != Some(TEST_CLIENT_SECRET) {
            return Json(json!({"error": "incorrect_client_credentials"})).into_response();
        }
        if field("redirect_uri") != Some(&format!("{SERVER}/auth/github/callback")) {
            return Json(json!({"error": "redirect_uri_mismatch"})).into_response();
        }
        match field("code") {
            Some("code-octocat") => {
                Json(json!({"access_token": "token-octocat", "token_type": "bearer", "scope": ""}))
                    .into_response()
            }
            Some("code-stranger") => {
                Json(json!({"access_token": "token-stranger", "token_type": "bearer", "scope": ""}))
                    .into_response()
            }
            Some("code-down") => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            _ => Json(json!({"error": "bad_verification_code"})).into_response(),
        }
    }

    async fn fake_user(headers: HeaderMap) -> Response {
        let auth = headers
            .get("authorization")
            .and_then(|value| value.to_str().ok());
        match auth {
            Some("Bearer token-octocat") => Json(json!({
                "id": OCTOCAT_ID, "login": "OctoCat", "name": "The Octocat"
            }))
            .into_response(),
            Some("Bearer token-stranger") => {
                Json(json!({"id": 99, "login": "stranger", "name": null})).into_response()
            }
            _ => StatusCode::UNAUTHORIZED.into_response(),
        }
    }

    /// A fake GitHub on the loopback; its base URL serves as both the web
    /// and the API base.
    async fn fake_github() -> String {
        let app = Router::new()
            .route("/login/oauth/access_token", post(fake_token))
            .route("/user", get(fake_user));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    fn get_request(uri: &str, cookie: Option<&str>) -> Request<Body> {
        let mut request = Request::builder().uri(uri);
        if let Some(cookie) = cookie {
            request = request.header(COOKIE, cookie);
        }
        request.body(Body::empty()).unwrap()
    }

    fn set_cookies(response: &Response) -> Vec<String> {
        response
            .headers()
            .get_all(SET_COOKIE)
            .iter()
            .map(|value| value.to_str().unwrap().to_string())
            .collect()
    }

    async fn body_text(response: Response) -> String {
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    async fn count(db: &SqlitePool, table: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
            .fetch_one(db)
            .await
            .unwrap()
    }

    /// Start a sign-in and return the `state` and the state cookie.
    async fn start_sign_in(ctx: &AppCtx) -> (String, String) {
        let response = router(ctx.clone())
            .oneshot(get_request("/auth/github", None))
            .await
            .unwrap();
        let location = response.headers()[LOCATION].to_str().unwrap().to_string();
        let state = url::Url::parse(&location)
            .unwrap()
            .query_pairs()
            .find(|(key, _)| key == "state")
            .unwrap()
            .1
            .into_owned();
        (state.clone(), format!("{STATE_COOKIE}={state}"))
    }

    async fn call_back(ctx: &AppCtx, query: &str, cookie: Option<&str>) -> Response {
        router(ctx.clone())
            .oneshot(get_request(
                &format!("/auth/github/callback?{query}"),
                cookie,
            ))
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn signing_in_starts_at_github_with_a_state_and_no_scope() {
        let github = fake_github().await;
        let (_dir, ctx) = test_ctx_with_github(&github).await;
        let response = router(ctx)
            .oneshot(get_request("/auth/github", None))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let location = url::Url::parse(response.headers()[LOCATION].to_str().unwrap()).unwrap();
        assert!(location
            .as_str()
            .starts_with(&format!("{github}/login/oauth/authorize?")));
        let query: Vec<(String, String)> = location.query_pairs().into_owned().collect();
        let param = |name: &str| {
            query
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        };
        assert_eq!(
            param("redirect_uri").unwrap(),
            format!("{SERVER}/auth/github/callback")
        );
        assert!(param("scope").is_none());
        let state = param("state").unwrap();
        assert!(state.len() >= 40);
        let cookies = set_cookies(&response);
        assert_eq!(cookies.len(), 1);
        assert!(cookies[0].starts_with(&format!("{STATE_COOKIE}={state};")));
        assert!(cookies[0].contains("HttpOnly; Secure; SameSite=Lax"));
    }

    #[tokio::test]
    async fn an_allowed_user_signs_in_and_sees_the_home_page() {
        let github = fake_github().await;
        let (_dir, ctx) = test_ctx_with_github(&github).await;
        let (state, state_cookie) = start_sign_in(&ctx).await;

        let response = call_back(
            &ctx,
            &format!("code=code-octocat&state={state}"),
            Some(&state_cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[LOCATION], "/");
        let cookies = set_cookies(&response);
        let session = cookies
            .iter()
            .find(|cookie| cookie.starts_with(&format!("{SESSION_COOKIE}=")))
            .unwrap();
        assert!(session.starts_with("__Host-"));
        assert!(session.contains("Path=/; Max-Age=2592000; HttpOnly; Secure; SameSite=Lax"));
        assert!(cookies
            .iter()
            .any(|cookie| cookie.starts_with(&format!("{STATE_COOKIE}=;"))
                && cookie.contains("Max-Age=0")));

        let session_cookie = session.split(';').next().unwrap();
        let home = router(ctx.clone())
            .oneshot(get_request("/", Some(session_cookie)))
            .await
            .unwrap();
        assert_eq!(home.status(), StatusCode::OK);
        let page = body_text(home).await;
        assert!(page.contains("The Octocat"));
        assert!(page.contains("action=\"/logout\""));

        let login: String = sqlx::query_scalar("SELECT login FROM users WHERE github_id = $1")
            .bind(OCTOCAT_ID)
            .fetch_one(&ctx.db)
            .await
            .unwrap();
        assert_eq!(login, "OctoCat");
    }

    #[tokio::test]
    async fn a_user_not_on_the_allowlist_is_refused_and_nothing_is_stored() {
        let github = fake_github().await;
        let (_dir, ctx) = test_ctx_with_github(&github).await;
        let (state, state_cookie) = start_sign_in(&ctx).await;

        let response = call_back(
            &ctx,
            &format!("code=code-stranger&state={state}"),
            Some(&state_cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(!set_cookies(&response)
            .iter()
            .any(|cookie| cookie.starts_with(&format!("{SESSION_COOKIE}="))));
        let page = body_text(response).await;
        assert!(page.contains("not allowed"));
        assert!(page.contains("stranger"));
        assert_eq!(count(&ctx.db, "users").await, 0);
        assert_eq!(count(&ctx.db, "sessions").await, 0);
    }

    #[tokio::test]
    async fn a_wrong_state_is_refused_before_github_is_asked() {
        let github = fake_github().await;
        let (_dir, ctx) = test_ctx_with_github(&github).await;
        let (_state, state_cookie) = start_sign_in(&ctx).await;

        let response = call_back(&ctx, "code=code-octocat&state=forged", Some(&state_cookie)).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(count(&ctx.db, "sessions").await, 0);
    }

    #[tokio::test]
    async fn a_callback_without_the_state_cookie_is_refused() {
        let github = fake_github().await;
        let (_dir, ctx) = test_ctx_with_github(&github).await;
        let (state, _state_cookie) = start_sign_in(&ctx).await;

        let response = call_back(&ctx, &format!("code=code-octocat&state={state}"), None).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(count(&ctx.db, "sessions").await, 0);
    }

    #[tokio::test]
    async fn a_cancelled_sign_in_returns_to_the_sign_in_page_with_a_message() {
        let github = fake_github().await;
        let (_dir, ctx) = test_ctx_with_github(&github).await;
        let (state, state_cookie) = start_sign_in(&ctx).await;

        let response = call_back(
            &ctx,
            &format!("error=access_denied&state={state}"),
            Some(&state_cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let page = body_text(response).await;
        assert!(page.contains("cancelled"));
        assert!(page.contains("href=\"/auth/github\""));
        assert_eq!(count(&ctx.db, "sessions").await, 0);
    }

    #[tokio::test]
    async fn a_failing_github_shows_an_error_page_and_stores_nothing() {
        let github = fake_github().await;
        let (_dir, ctx) = test_ctx_with_github(&github).await;
        let (state, state_cookie) = start_sign_in(&ctx).await;

        let response = call_back(
            &ctx,
            &format!("code=code-down&state={state}"),
            Some(&state_cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        let page = body_text(response).await;
        assert!(page.contains("GitHub sign-in failed"));
        assert!(!page.contains("code-down"));
        assert_eq!(count(&ctx.db, "users").await, 0);
        assert_eq!(count(&ctx.db, "sessions").await, 0);
    }

    #[tokio::test]
    async fn a_code_github_refuses_shows_an_error_page() {
        let github = fake_github().await;
        let (_dir, ctx) = test_ctx_with_github(&github).await;
        let (state, state_cookie) = start_sign_in(&ctx).await;

        let response = call_back(
            &ctx,
            &format!("code=stale&state={state}"),
            Some(&state_cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(count(&ctx.db, "sessions").await, 0);
    }

    #[tokio::test]
    async fn an_unreachable_github_shows_an_error_page() {
        let (_dir, ctx) = test_ctx().await;
        let (state, state_cookie) = start_sign_in(&ctx).await;

        let response = call_back(
            &ctx,
            &format!("code=code-octocat&state={state}"),
            Some(&state_cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(count(&ctx.db, "sessions").await, 0);
    }

    fn logout_request(origin: Option<&str>, cookie: &str) -> Request<Body> {
        let mut request = Request::builder()
            .method("POST")
            .uri("/logout")
            .header(COOKIE, cookie);
        if let Some(origin) = origin {
            request = request.header(ORIGIN, origin);
        }
        request.body(Body::empty()).unwrap()
    }

    #[tokio::test]
    async fn signing_out_ends_the_session_and_clears_the_cookie() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        let response = router(ctx.clone())
            .oneshot(page_request("POST", "/logout", &cookie, Body::empty()))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[LOCATION], "/");
        assert!(set_cookies(&response)
            .iter()
            .any(|cookie| cookie.starts_with(&format!("{SESSION_COOKIE}=;"))
                && cookie.contains("Max-Age=0")));
        assert_eq!(count(&ctx.db, "sessions").await, 0);

        let page = router(ctx)
            .oneshot(get_request("/", Some(&cookie)))
            .await
            .unwrap();
        assert!(body_text(page).await.contains("Sign in with GitHub"));
    }

    #[tokio::test]
    async fn a_cross_site_post_is_refused_and_keeps_the_session() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        for origin in [Some("https://evil.example"), Some("null"), None] {
            let response = router(ctx.clone())
                .oneshot(logout_request(origin, &cookie))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::FORBIDDEN, "{origin:?}");
        }
        assert_eq!(count(&ctx.db, "sessions").await, 1);
    }

    #[tokio::test]
    async fn the_signed_out_home_is_the_sign_in_page_without_outside_urls() {
        let (_dir, ctx) = test_ctx().await;
        let response = router(ctx).oneshot(get_request("/", None)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let page = body_text(response).await;
        assert!(page.contains("href=\"/auth/github\""));
        assert!(!page.contains("action=\"/logout\""));
        assert!(!page.contains("src=\"http"));
        assert!(!page.contains("href=\"http"));
        assert!(page.contains("/static/htmx-4.0.2.min."));
    }
}
