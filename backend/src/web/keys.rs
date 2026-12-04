//! The keys page: the signed-in user's API keys, creating one and revoking
//! one.
//!
//! `GET /keys` lists the keys with a form to create one. `POST /keys`
//! creates a key and answers with the keys page showing its token, the one
//! time it is ever shown: the token is not stored, so the page cannot be
//! rendered with it again, and the answer is marked `no-store`, as is the
//! page itself, into which htmx swaps the token. A name the
//! form refuses shows the page again with the message.
//!
//! Revoking takes a confirmation. Without JavaScript, each key's "Revoke"
//! is a plain `GET /keys/{id}/revoke`, a page that asks, whose form posts
//! to `POST /keys/{id}/revoke`. With htmx the same button posts directly
//! after the browser's own `confirm` dialog (`hx-confirm`). Either way the
//! post redirects to `/keys`.
//!
//! htmx sends the same requests as the plain forms and takes the
//! `#keys` section out of the full page it gets back (`hx-select`), so the
//! server renders one page for both; only errors differ (`error::for_htmx`).

use askama::Template;
use axum::extract::{Path, State};
use axum::http::header::CACHE_CONTROL;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use serde::Deserialize;
use uuid::Uuid;

use super::pages::{render, Chrome, Nav};
use super::session::SignedIn;
use super::WebError;
use crate::auth::{ApiKey, KeyName, KeyNameError, UserKeys, MAX_KEY_NAME_CHARS};
use crate::routes::AppCtx;
use crate::secret::Secret;

/// The keys page.
#[derive(Template)]
#[template(path = "keys.html")]
pub struct KeysPage {
    chrome: Chrome,
    keys: Vec<ApiKey>,
    /// The key just created, with its token: only on the answer to the
    /// form that created it.
    new_key: Option<NewKey>,
    /// What the name field holds: empty, or a name the form refused.
    name: String,
    error: Option<KeyNameError>,
    max_name_chars: usize,
}

/// A key just created, and its token.
struct NewKey {
    name: String,
    token: Secret,
}

impl KeysPage {
    async fn load(ctx: &AppCtx, signed_in: SignedIn) -> Result<Self, WebError> {
        let keys = UserKeys::of(signed_in.user.github_id).list(&ctx.db).await?;
        Ok(Self {
            chrome: Chrome::at(signed_in, Nav::Keys),
            keys,
            new_key: None,
            name: String::new(),
            error: None,
            max_name_chars: MAX_KEY_NAME_CHARS,
        })
    }
}

/// The page that asks before a key is revoked, for browsers without htmx.
#[derive(Template)]
#[template(path = "revoke_key.html")]
pub struct RevokeKeyPage {
    chrome: Chrome,
    key: ApiKey,
}

/// The create form.
#[derive(Deserialize)]
pub struct CreateForm {
    #[serde(default)]
    name: String,
}

/// `GET /keys`.
pub async fn page(State(ctx): State<AppCtx>, signed_in: SignedIn) -> Result<Response, WebError> {
    // htmx swaps a new token into this document, so the back-forward cache
    // must not keep it either.
    Ok((
        [(CACHE_CONTROL, "no-store")],
        render(&KeysPage::load(&ctx, signed_in).await?)?,
    )
        .into_response())
}

/// `POST /keys`: create a key and show its token once.
pub async fn create(
    State(ctx): State<AppCtx>,
    signed_in: SignedIn,
    Form(form): Form<CreateForm>,
) -> Result<Response, WebError> {
    let user_id = signed_in.user.github_id;
    let login = signed_in.user.login.clone();
    let name = match form.name.parse::<KeyName>() {
        Ok(name) => name,
        Err(error) => {
            let mut page = KeysPage::load(&ctx, signed_in).await?;
            page.name = form.name;
            page.error = Some(error);
            return Ok((StatusCode::UNPROCESSABLE_ENTITY, render(&page)?).into_response());
        }
    };
    let (key, token) = UserKeys::of(user_id).create(&ctx.db, &name).await?;
    tracing::info!("{login} created the API key {:?} ({})", key.name, key.id);
    let mut page = KeysPage::load(&ctx, signed_in).await?;
    page.new_key = Some(NewKey {
        name: key.name,
        token,
    });
    Ok(([(CACHE_CONTROL, "no-store")], render(&page)?).into_response())
}

/// `GET /keys/{id}/revoke`: ask whether to revoke the key.
pub async fn confirm_revoke(
    State(ctx): State<AppCtx>,
    signed_in: SignedIn,
    Path(id): Path<String>,
) -> Result<Response, WebError> {
    let key = UserKeys::of(signed_in.user.github_id)
        .get(&ctx.db, key_id(&id)?)
        .await?
        .ok_or(NO_SUCH_KEY)?;
    let page = RevokeKeyPage {
        chrome: Chrome::at(signed_in, Nav::Keys),
        key,
    };
    Ok(render(&page)?.into_response())
}

/// `POST /keys/{id}/revoke`: revoke the key and go back to the keys page.
pub async fn revoke(
    State(ctx): State<AppCtx>,
    signed_in: SignedIn,
    Path(id): Path<String>,
) -> Result<Response, WebError> {
    let id = key_id(&id)?;
    if !UserKeys::of(signed_in.user.github_id)
        .revoke(&ctx.db, id)
        .await?
    {
        return Err(NO_SUCH_KEY);
    }
    tracing::info!("{} revoked the API key {id}", signed_in.user.login);
    Ok(Redirect::to("/keys").into_response())
}

/// A key id that is not one of the user's keys.
const NO_SUCH_KEY: WebError = WebError::NotFound("You have no such API key.");

/// The key id in a path; one that does not parse names no key.
fn key_id(raw: &str) -> Result<Uuid, WebError> {
    raw.parse().map_err(|_| NO_SUCH_KEY)
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::header::{CONTENT_TYPE, LOCATION};
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use super::*;
    use crate::auth::hash_token;
    use crate::routes::router;
    use crate::routes::testing::{
        authed, insert_key, insert_key_for, page_request, sign_in, test_ctx, MONALISA_ID,
        MONALISA_LOGIN, OCTOCAT_ID, OCTOCAT_LOGIN, ORIGIN,
    };

    async fn body_text(response: Response) -> String {
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    fn form_post(uri: &str, cookie: &str, body: &str) -> Request<Body> {
        let mut request = page_request("POST", uri, cookie, Body::from(body.to_string()));
        request.headers_mut().insert(
            CONTENT_TYPE,
            "application/x-www-form-urlencoded".parse().unwrap(),
        );
        request
    }

    fn as_htmx(mut request: Request<Body>) -> Request<Body> {
        request
            .headers_mut()
            .insert("hx-request", "true".parse().unwrap());
        request
    }

    async fn send(ctx: &AppCtx, request: Request<Body>) -> Response {
        router(ctx.clone()).oneshot(request).await.unwrap()
    }

    /// The `grnt_…` tokens on a page.
    fn tokens_on(page: &str) -> Vec<String> {
        page.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .filter(|word| word.starts_with("grnt_") && word.len() > 20)
            .map(str::to_string)
            .collect()
    }

    async fn key_count(ctx: &AppCtx) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM api_keys")
            .fetch_one(&ctx.db)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn the_keys_page_needs_a_signed_in_user() {
        let (_dir, ctx) = test_ctx().await;
        let request = Request::builder().uri("/keys").body(Body::empty()).unwrap();
        let response = send(&ctx, request).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[LOCATION], "/");
    }

    #[tokio::test]
    async fn the_keys_page_lists_only_the_users_own_keys() {
        let (_dir, ctx) = test_ctx().await;
        insert_key(&ctx.db, "my-laptop").await;
        insert_key_for(&ctx.db, MONALISA_ID, MONALISA_LOGIN, "her-desktop").await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        let response = send(&ctx, page_request("GET", "/keys", &cookie, Body::empty())).await;
        assert_eq!(response.status(), StatusCode::OK);
        let page = body_text(response).await;
        assert!(page.contains("my-laptop"));
        assert!(!page.contains("her-desktop"));
        assert!(page.contains("href=\"/keys\" aria-current=\"page\""));
        assert!(page.contains("Never"));
    }

    #[tokio::test]
    async fn the_keys_page_is_not_stored_by_the_browser() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let response = send(&ctx, page_request("GET", "/keys", &cookie, Body::empty())).await;
        assert_eq!(response.headers()[CACHE_CONTROL], "no-store");
    }

    #[tokio::test]
    async fn creating_a_key_shows_its_token_once_and_stores_only_its_hash() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        let response = send(&ctx, form_post("/keys", &cookie, "name=+laptop+")).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[CACHE_CONTROL], "no-store");
        let page = body_text(response).await;
        let tokens = tokens_on(&page);
        assert_eq!(tokens.len(), 1, "{page}");
        assert!(page.contains("will not be shown again"));
        assert!(page.contains("data-copy=\"new-token\""));

        let stored: Vec<u8> =
            sqlx::query_scalar("SELECT key_hash FROM api_keys WHERE name = 'laptop'")
                .fetch_one(&ctx.db)
                .await
                .unwrap();
        assert_eq!(stored, hash_token(&tokens[0]));

        // The token works for the API, as the user's key.
        let response = send(&ctx, authed("GET", "/api/v1/backups", &tokens[0])).await;
        assert_eq!(response.status(), StatusCode::OK);

        // Loading the page again lists the key without its token.
        let response = send(&ctx, page_request("GET", "/keys", &cookie, Body::empty())).await;
        let page = body_text(response).await;
        assert!(page.contains("laptop"));
        assert!(tokens_on(&page).is_empty());
    }

    #[tokio::test]
    async fn an_empty_name_shows_the_form_again_with_the_error() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        for body in ["name=+++", "name=", ""] {
            let response = send(&ctx, form_post("/keys", &cookie, body)).await;
            assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
            let page = body_text(response).await;
            assert!(page.contains(&KeyNameError::Empty.to_string()), "{page}");
            assert!(tokens_on(&page).is_empty());
        }
        assert_eq!(key_count(&ctx).await, 0);
    }

    #[tokio::test]
    async fn a_too_long_name_keeps_what_was_typed() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let long = "x".repeat(MAX_KEY_NAME_CHARS + 1);

        let response = send(&ctx, form_post("/keys", &cookie, &format!("name={long}"))).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let page = body_text(response).await;
        assert!(page.contains(&format!("value=\"{long}\"")));
        assert_eq!(key_count(&ctx).await, 0);
    }

    #[tokio::test]
    async fn a_hostile_key_name_is_html_escaped() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let response = send(
            &ctx,
            form_post("/keys", &cookie, "name=%3Cscript%3Ealert(1)%3C%2Fscript%3E"),
        )
        .await;
        let page = body_text(response).await;
        assert!(page.contains("&#60;script&#62;alert(1)"));
        assert!(!page.contains("<script>alert"));
    }

    #[tokio::test]
    async fn a_cross_site_create_is_refused() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let mut request = form_post("/keys", &cookie, "name=laptop");
        request
            .headers_mut()
            .insert("origin", "https://evil.example".parse().unwrap());
        let response = send(&ctx, request).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(key_count(&ctx).await, 0);
    }

    #[tokio::test]
    async fn revoking_asks_first_without_htmx() {
        let (_dir, ctx) = test_ctx().await;
        let (_, id) = insert_key(&ctx.db, "laptop").await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        let uri = format!("/keys/{id}/revoke");
        let response = send(&ctx, page_request("GET", &uri, &cookie, Body::empty())).await;
        assert_eq!(response.status(), StatusCode::OK);
        let page = body_text(response).await;
        assert!(page.contains("laptop"));
        assert!(page.contains(&format!("action=\"{uri}\"")));
        // Asking revokes nothing.
        let key = UserKeys::of(OCTOCAT_ID)
            .get(&ctx.db, id)
            .await
            .unwrap()
            .unwrap();
        assert!(!key.is_revoked());
    }

    #[tokio::test]
    async fn revoking_a_key_refuses_its_next_request_and_lists_it_as_revoked() {
        let (_dir, ctx) = test_ctx().await;
        let (token, id) = insert_key(&ctx.db, "laptop").await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        let uri = format!("/keys/{id}/revoke");
        let response = send(&ctx, page_request("POST", &uri, &cookie, Body::empty())).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[LOCATION], "/keys");

        let response = send(&ctx, authed("GET", "/api/v1/backups", &token)).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

        let response = send(&ctx, page_request("GET", "/keys", &cookie, Body::empty())).await;
        let page = body_text(response).await;
        assert!(page.contains("laptop"));
        assert!(page.contains("Revoked"));
        assert!(!page.contains(&format!("hx-post=\"{uri}\"")));
    }

    #[tokio::test]
    async fn another_users_key_cannot_be_revoked_or_seen() {
        let (_dir, ctx) = test_ctx().await;
        let (token, id) = insert_key_for(&ctx.db, MONALISA_ID, MONALISA_LOGIN, "desktop").await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        let uri = format!("/keys/{id}/revoke");
        let response = send(&ctx, page_request("GET", &uri, &cookie, Body::empty())).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let response = send(&ctx, page_request("POST", &uri, &cookie, Body::empty())).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        let response = send(&ctx, authed("GET", "/api/v1/backups", &token)).await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn a_malformed_key_id_is_not_found() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let response = send(
            &ctx,
            page_request("POST", "/keys/not-a-uuid/revoke", &cookie, Body::empty()),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert!(body_text(response).await.contains("no such API key"));
    }

    #[tokio::test]
    async fn the_page_wires_the_forms_for_htmx_and_for_plain_posts() {
        let (_dir, ctx) = test_ctx().await;
        let (_, id) = insert_key(&ctx.db, "laptop").await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let response = send(&ctx, page_request("GET", "/keys", &cookie, Body::empty())).await;
        let page = body_text(response).await;
        assert!(page.contains("id=\"keys\""));
        assert!(page.contains("method=\"post\" action=\"/keys\""));
        assert!(page.contains("hx-post=\"/keys\""));
        assert!(page.contains(&format!("action=\"/keys/{id}/revoke\"")));
        assert!(page.contains(&format!("hx-post=\"/keys/{id}/revoke\"")));
        assert!(page.contains("hx-confirm="));
        assert!(page.contains("hx-select=\"#keys\""));
        // Nothing the Content-Security-Policy would block.
        assert!(!page.contains("hx-on"));
        assert!(!page.contains("style=\""));
        assert!(!page.contains(" onclick"));
    }

    #[tokio::test]
    async fn a_signed_out_htmx_request_navigates_to_sign_in() {
        let (_dir, ctx) = test_ctx().await;
        let request = Request::builder()
            .method("POST")
            .uri("/keys")
            .header("origin", ORIGIN)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from("name=laptop"))
            .unwrap();
        let response = send(&ctx, as_htmx(request)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["hx-redirect"], "/");
        assert!(response.headers().get(LOCATION).is_none());
        assert_eq!(key_count(&ctx).await, 0);
    }

    #[tokio::test]
    async fn an_htmx_error_replaces_the_main_element() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let uri = format!("/keys/{}/revoke", Uuid::new_v4());
        let request = as_htmx(page_request("POST", &uri, &cookie, Body::empty()));
        let response = send(&ctx, request).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(response.headers()["hx-retarget"], "main");
        assert_eq!(response.headers()["hx-reselect"], "main");
    }

    #[tokio::test]
    async fn an_htmx_create_gets_the_same_page() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let response = send(&ctx, as_htmx(form_post("/keys", &cookie, "name=laptop"))).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers().get("hx-retarget").is_none());
        let page = body_text(response).await;
        assert_eq!(tokens_on(&page).len(), 1);
    }
}
