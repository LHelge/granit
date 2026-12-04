//! The web UI's errors, answered with an HTML page rather than the API's
//! JSON body.
//!
//! A signed-out visitor is redirected to the sign-in page. Client errors
//! show their message; GitHub failures and internal ones are logged in full
//! and shown as a generic page, so no database or GitHub detail reaches the
//! browser. No message holds the client secret, an OAuth code or a token.

use askama::Template;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect, Response};

use super::pages::{ErrorPage, NotAllowedPage};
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
    /// A GitHub account that is not on the allowlist.
    #[error("the GitHub account {login} is not allowed to use this server")]
    NotAllowed { login: String },
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),
    #[error("cannot render the page: {0}")]
    Render(#[from] askama::Error),
}

impl WebError {
    fn status(&self) -> StatusCode {
        match self {
            WebError::SignedOut => StatusCode::SEE_OTHER,
            WebError::CrossSite | WebError::NotAllowed { .. } => StatusCode::FORBIDDEN,
            WebError::BadState | WebError::BadRequest(_) => StatusCode::BAD_REQUEST,
            WebError::GitHub(_) => StatusCode::BAD_GATEWAY,
            WebError::Db(_) | WebError::Render(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// The page's heading and the message under it.
    fn page_text(&self) -> (&'static str, String) {
        match self {
            WebError::GitHub(_) => (
                "GitHub sign-in failed",
                "GitHub could not complete the sign-in. Please try again in a moment.".to_string(),
            ),
            WebError::Db(_) | WebError::Render(_) => (
                "Something went wrong",
                "The server could not handle this request.".to_string(),
            ),
            WebError::CrossSite => ("Request refused", self.to_string()),
            _ => ("Cannot sign in", self.to_string()),
        }
    }
}

impl IntoResponse for WebError {
    fn into_response(self) -> Response {
        let status = self.status();
        match &self {
            WebError::SignedOut => return Redirect::to("/").into_response(),
            WebError::GitHub(err) => tracing::warn!("GitHub sign-in failed: {err}"),
            WebError::Db(_) | WebError::Render(_) => tracing::error!("web page failed: {self}"),
            _ => {}
        }
        let rendered = match &self {
            WebError::NotAllowed { login } => NotAllowedPage::new(login).render(),
            _ => {
                let (title, message) = self.page_text();
                ErrorPage::new(title, message).render()
            }
        };
        match rendered {
            Ok(html) => (status, Html(html)).into_response(),
            Err(err) => {
                tracing::error!("cannot render the error page: {err}");
                (status, "Something went wrong").into_response()
            }
        }
    }
}
