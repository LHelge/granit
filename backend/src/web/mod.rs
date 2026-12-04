//! The browser-facing web UI: server-rendered pages behind a GitHub sign-in.
//!
//! Pages are Askama templates in `backend/templates/`, compiled into the
//! binary, all extending `base.html`; the stylesheet, htmx and the icon are
//! embedded too and served by [`assets`] under `/static/`, so no page loads
//! anything from elsewhere. Signing in is the OAuth flow of [`auth`]; who is
//! signed in is the [`session::SignedIn`] extractor, which a page takes as an
//! argument (or as `Option<SignedIn>` where signed-out visitors get a page
//! too). Errors are [`WebError`]s, rendered as HTML pages; the JSON API keeps
//! its own errors. A path that names no route is an HTML "not found" page
//! (the API answers its own unknown paths in JSON).
//!
//! Every route of [`router`] that is not a `GET` must come from a page of
//! this server: its `Origin` header has to equal `PUBLIC_ORIGIN`, or the
//! request is refused with 403 before the handler runs. The session cookie is
//! `SameSite=Lax` as well; the check guards against what that leaves open.
//!
//! htmx enhances the forms (see [`keys`] and [`backups`]): every form works as a plain form
//! post, and htmx only spares the full reload. An htmx request is answered
//! as the plain one would be, except that an error is reshaped for htmx by
//! [`error::for_htmx`], since `fetch` follows redirects silently.
//!
//! Every web response carries [`CONTENT_SECURITY_POLICY`]: scripts, styles,
//! images and requests from this origin only, so no inline script or style,
//! no `style` attribute, and no htmx feature that evaluates JavaScript
//! (`hx-on`, `js:` values, trigger filters); and no framing. It also says
//! `Referrer-Policy: same-origin`, since the OAuth callback's URL holds the
//! code, and `X-Content-Type-Options: nosniff`.

mod assets;
mod auth;
mod backups;
mod cookie;
mod error;
mod keys;
mod pages;
pub mod session;

use axum::extract::{Request, State};
use axum::http::header::{
    CONTENT_SECURITY_POLICY as CSP_HEADER, ORIGIN, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderValue, Method};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;

pub use error::WebError;

use crate::config::{AllowedUsers, PublicOrigin};
use crate::github::GitHub;
use crate::routes::AppCtx;

/// The `Content-Security-Policy` of every web response. `form-action` also
/// covers the redirect after a form is posted, which always stays on this
/// origin; the sign-in starts from a link, so its redirect to GitHub is a
/// navigation the policy does not govern.
pub const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; \
     style-src 'self'; img-src 'self'; connect-src 'self'; form-action 'self'; \
     frame-ancestors 'none'; base-uri 'none'; object-src 'none'";

/// What the web UI needs beyond the catalog: the GitHub app, who may sign
/// in, and the origin its pages are served from.
#[derive(Debug)]
pub struct WebConfig {
    pub github: GitHub,
    pub allowed_users: AllowedUsers,
    pub origin: PublicOrigin,
}

impl WebConfig {
    /// The URL GitHub sends the browser back to after it authorized the app.
    fn callback_url(&self) -> String {
        format!("{}/auth/github/callback", self.origin.as_str())
    }
}

/// The web UI's routes, and the fallback for paths that name no route. A
/// route added here is covered by the `Origin` check and the security
/// headers as long as it is added before the `layer` calls.
pub fn router(ctx: AppCtx) -> Router<AppCtx> {
    Router::new()
        .route("/", get(pages::index))
        .route("/auth/github", get(auth::start))
        .route("/auth/github/callback", get(auth::callback))
        .route("/logout", post(auth::logout))
        .route("/backups", get(backups::page))
        .route(
            "/backups/{id}/delete",
            get(backups::confirm_delete).post(backups::delete),
        )
        .route("/keys", get(keys::page).post(keys::create))
        .route(
            "/keys/{id}/revoke",
            get(keys::confirm_revoke).post(keys::revoke),
        )
        .route("/static/{file}", get(assets::serve))
        .fallback(pages::not_found)
        .layer(middleware::from_fn_with_state(ctx, same_origin_only))
        .layer(middleware::from_fn(htmx_errors))
        .layer(middleware::map_response(security_headers))
}

/// Reshape an error answer to an htmx request with [`error::for_htmx`].
async fn htmx_errors(request: Request, next: Next) -> Response {
    let htmx = request.headers().contains_key("hx-request");
    let response = next.run(request).await;
    if htmx {
        error::for_htmx(response)
    } else {
        response
    }
}

/// Refuse a request that may change state (anything but `GET` and `HEAD`)
/// unless its `Origin` is this server's own.
async fn same_origin_only(State(ctx): State<AppCtx>, request: Request, next: Next) -> Response {
    if matches!(*request.method(), Method::GET | Method::HEAD) {
        return next.run(request).await;
    }
    let same_origin = request
        .headers()
        .get(ORIGIN)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|origin| origin.eq_ignore_ascii_case(ctx.web.origin.as_str()));
    if same_origin {
        next.run(request).await
    } else {
        WebError::CrossSite.into_response()
    }
}

/// Add the security headers to a web response.
async fn security_headers(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(
        CSP_HEADER,
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    );
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    response
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::header::CONTENT_TYPE;
    use axum::http::{Request, StatusCode};
    use granit_api::ApiErrorBody;
    use tower::ServiceExt;

    use super::*;
    use crate::routes::router as app;
    use crate::routes::testing::{authed, insert_key, json_body, test_ctx};

    async fn body_text(response: Response) -> String {
        use http_body_util::BodyExt;
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    fn get_request(uri: &str) -> Request<Body> {
        Request::builder().uri(uri).body(Body::empty()).unwrap()
    }

    #[tokio::test]
    async fn a_page_carries_the_security_headers() {
        let (_dir, ctx) = test_ctx().await;
        let response = app(ctx).oneshot(get_request("/")).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let headers = response.headers();
        assert_eq!(headers[CSP_HEADER], CONTENT_SECURITY_POLICY);
        assert_eq!(headers[REFERRER_POLICY], "same-origin");
        assert_eq!(headers[X_CONTENT_TYPE_OPTIONS], "nosniff");
    }

    #[tokio::test]
    async fn the_github_redirect_carries_the_security_headers() {
        let (_dir, ctx) = test_ctx().await;
        let response = app(ctx).oneshot(get_request("/auth/github")).await.unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[REFERRER_POLICY], "same-origin");
    }

    #[test]
    fn the_policy_allows_nothing_inline_and_no_framing() {
        assert!(!CONTENT_SECURITY_POLICY.contains("unsafe-inline"));
        assert!(!CONTENT_SECURITY_POLICY.contains("unsafe-eval"));
        assert!(CONTENT_SECURITY_POLICY.contains("frame-ancestors 'none'"));
        assert!(CONTENT_SECURITY_POLICY.contains("base-uri 'none'"));
    }

    #[tokio::test]
    async fn an_api_response_carries_no_page_headers() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let response = app(ctx)
            .oneshot(authed("GET", "/api/v1/backups", &token))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers().get(CSP_HEADER).is_none());
        assert!(response.headers().get(REFERRER_POLICY).is_none());
    }

    #[tokio::test]
    async fn an_unknown_path_is_an_html_not_found_page() {
        let (_dir, ctx) = test_ctx().await;
        let response = app(ctx)
            .oneshot(get_request("/no/such/page"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert!(response.headers()[CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/html"));
        assert_eq!(response.headers()[CSP_HEADER], CONTENT_SECURITY_POLICY);
        let page = body_text(response).await;
        assert!(page.contains("Page not found"));
        assert!(page.contains("Granit backup"));
    }

    #[tokio::test]
    async fn an_unknown_api_path_is_a_json_not_found() {
        let (_dir, ctx) = test_ctx().await;
        let response = app(ctx)
            .oneshot(get_request("/api/v1/no-such-endpoint"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert!(response.headers().get(CSP_HEADER).is_none());
        let body: ApiErrorBody = json_body(response).await;
        assert_eq!(body.message, "no such endpoint");
    }
}
