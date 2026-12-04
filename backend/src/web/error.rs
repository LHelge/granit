//! The web UI's errors, answered with an HTML page rather than the API's
//! JSON body.
//!
//! A signed-out visitor is redirected to the sign-in page. Client errors
//! show their message; GitHub failures and internal ones are logged in full
//! and shown as a generic page, so no database or GitHub detail reaches the
//! browser. No message holds the client secret, an OAuth code or a token.
//!
//! A request htmx sent swaps its answer into part of a page, and `fetch`
//! follows a redirect without telling it, which would put the sign-in page
//! inside the keys table. So an error answer is marked, and [`for_htmx`]
//! turns a marked answer to an htmx request into what htmx acts on: the
//! redirect to sign in becomes an `HX-Redirect`, a full navigation, and an
//! error page replaces the page's `<main>` with its own.

use askama::Template;
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};

use super::pages::{ErrorPage, NotAllowedPage};
use crate::error::ServerError;
use crate::github::GitHubError;

/// Errors of the web pages.
#[derive(Debug, thiserror::Error)]
pub enum WebError {
    /// The page needs a signed-in user and there is none.
    #[error("not signed in")]
    SignedOut,
    /// A state-changing request that did not come from this server's pages.
    #[error("this request did not come from this server's pages")]
    CrossSite,
    /// The OAuth callback's `state` does not match the one this browser was
    /// given, or the sign-in took too long.
    #[error("this sign-in link is not valid any more; please sign in again")]
    BadState,
    #[error("{0}")]
    BadRequest(&'static str),
    /// The page names something the signed-in user does not have.
    #[error("{0}")]
    NotFound(&'static str),
    /// A GitHub account that is not on the allowlist.
    #[error("the GitHub account {login} is not allowed to use this server")]
    NotAllowed { login: String },
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),
    #[error("cannot render the page: {0}")]
    Render(#[from] askama::Error),
    /// A failure of the code the API shares with the pages, such as deleting
    /// a backup's archive. Built by `From<ServerError>`, which keeps "not
    /// found" a [`WebError::NotFound`].
    #[error(transparent)]
    Server(ServerError),
}

impl From<ServerError> for WebError {
    fn from(error: ServerError) -> Self {
        match error {
            ServerError::NotFound => WebError::NotFound("You have no such backup."),
            ServerError::Db(error) => WebError::Db(error),
            other => WebError::Server(other),
        }
    }
}

/// Marks a response as a [`WebError`]'s, for [`for_htmx`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Marked {
    SignedOut,
    ErrorPage,
}

impl WebError {
    fn status(&self) -> StatusCode {
        match self {
            WebError::SignedOut => StatusCode::SEE_OTHER,
            WebError::CrossSite | WebError::NotAllowed { .. } => StatusCode::FORBIDDEN,
            WebError::BadState | WebError::BadRequest(_) => StatusCode::BAD_REQUEST,
            WebError::NotFound(_) => StatusCode::NOT_FOUND,
            WebError::GitHub(_) => StatusCode::BAD_GATEWAY,
            WebError::Db(_) | WebError::Render(_) | WebError::Server(_) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        }
    }

    /// The page's heading and the message under it.
    fn page_text(&self) -> (&'static str, String) {
        match self {
            WebError::GitHub(_) => (
                "GitHub sign-in failed",
                "GitHub could not complete the sign-in. Please try again in a moment.".to_string(),
            ),
            WebError::Db(_) | WebError::Render(_) | WebError::Server(_) => (
                "Something went wrong",
                "The server could not handle this request.".to_string(),
            ),
            WebError::CrossSite => ("Request refused", self.to_string()),
            WebError::NotFound(_) => ("Not found", self.to_string()),
            _ => ("Cannot sign in", self.to_string()),
        }
    }
}

impl IntoResponse for WebError {
    fn into_response(self) -> Response {
        let status = self.status();
        match &self {
            WebError::SignedOut => {
                let mut response = Redirect::to("/").into_response();
                response.extensions_mut().insert(Marked::SignedOut);
                return response;
            }
            WebError::GitHub(err) => tracing::warn!("GitHub sign-in failed: {err}"),
            WebError::Db(_) | WebError::Render(_) | WebError::Server(_) => {
                tracing::error!("web page failed: {self}")
            }
            _ => {}
        }
        let rendered = match &self {
            WebError::NotAllowed { login } => NotAllowedPage::new(login).render(),
            _ => {
                let (title, message) = self.page_text();
                ErrorPage::new(title, message).render()
            }
        };
        let mut response = match rendered {
            Ok(html) => (status, Html(html)).into_response(),
            Err(err) => {
                tracing::error!("cannot render the error page: {err}");
                (status, "Something went wrong").into_response()
            }
        };
        response.extensions_mut().insert(Marked::ErrorPage);
        response
    }
}

/// Make the answer to an htmx request act on the whole page when it is a
/// [`WebError`]'s: a redirect to sign in becomes a full navigation there, and
/// an error page takes the place of the page's `<main>`. Other answers pass
/// unchanged.
pub(super) fn for_htmx(response: Response) -> Response {
    match response.extensions().get::<Marked>() {
        Some(Marked::SignedOut) => (
            [(
                HeaderName::from_static("hx-redirect"),
                HeaderValue::from_static("/"),
            )],
            StatusCode::OK,
        )
            .into_response(),
        Some(Marked::ErrorPage) => {
            let mut response = response;
            let headers = response.headers_mut();
            for (name, value) in [
                ("hx-retarget", "main"),
                ("hx-reselect", "main"),
                ("hx-reswap", "outerHTML"),
            ] {
                headers.insert(
                    HeaderName::from_static(name),
                    HeaderValue::from_static(value),
                );
            }
            response
        }
        None => response,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::StorageError;

    #[test]
    fn a_signed_out_htmx_request_navigates_to_sign_in() {
        let response = for_htmx(WebError::SignedOut.into_response());
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["hx-redirect"], "/");
        assert!(response.headers().get("location").is_none());
    }

    #[test]
    fn an_error_page_for_htmx_replaces_the_main_element() {
        let response = for_htmx(WebError::NotFound("No such key.").into_response());
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(response.headers()["hx-retarget"], "main");
        assert_eq!(response.headers()["hx-reselect"], "main");
        assert_eq!(response.headers()["hx-reswap"], "outerHTML");
    }

    #[test]
    fn a_backup_the_user_lacks_is_a_not_found_page() {
        let error = WebError::from(ServerError::NotFound);
        assert!(matches!(error, WebError::NotFound(_)));
        assert_eq!(error.into_response().status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_storage_failure_shows_a_generic_page() {
        use http_body_util::BodyExt;

        let error = WebError::from(ServerError::Storage(StorageError::Io(
            std::io::Error::other("disk on fire at /data/archives"),
        )));
        let response = error.into_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let page = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(page.contains("Something went wrong"));
        assert!(!page.contains("disk on fire"));
    }

    #[test]
    fn another_answer_to_htmx_passes_unchanged() {
        let response = for_htmx(Redirect::to("/keys").into_response());
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert!(response.headers().get("hx-redirect").is_none());
    }
}
