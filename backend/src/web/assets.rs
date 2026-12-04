//! The web UI's static files, embedded in the binary and served under
//! `/static/`.
//!
//! Each file's URL carries the first hex digits of its SHA-256
//! (`/static/style.<hash>.css`), so a changed file gets a new URL and every
//! response can be cached for a year as immutable. A URL that names no
//! embedded file, an outdated hash included, is 404. The vendored htmx file
//! keeps its release version in its name; where it came from is in
//! `backend/static/README.md`.

use std::sync::LazyLock;

use axum::extract::Path;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};

/// An embedded file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asset {
    Style,
    Htmx,
    Icon,
    /// The copy buttons' script (`copy.js`).
    CopyScript,
}

impl Asset {
    const ALL: [Asset; 4] = [Asset::Style, Asset::Htmx, Asset::Icon, Asset::CopyScript];

    /// The file's name in `backend/static/`, its media type and contents.
    fn file(self) -> (&'static str, &'static str, &'static [u8]) {
        match self {
            Asset::Style => (
                "style.css",
                "text/css; charset=utf-8",
                include_bytes!("../../static/style.css"),
            ),
            Asset::Htmx => (
                "htmx-4.0.2.min.js",
                "text/javascript; charset=utf-8",
                include_bytes!("../../static/htmx-4.0.2.min.js"),
            ),
            Asset::Icon => (
                "icon.svg",
                "image/svg+xml",
                include_bytes!("../../static/icon.svg"),
            ),
            Asset::CopyScript => (
                "copy.js",
                "text/javascript; charset=utf-8",
                include_bytes!("../../static/copy.js"),
            ),
        }
    }

    /// The URL the file is served at.
    pub fn url(self) -> &'static str {
        &URLS[self as usize]
    }

    fn versioned_url(self) -> String {
        let (name, _, bytes) = self.file();
        let hash = hex::encode(&Sha256::digest(bytes)[..6]);
        match name.rsplit_once('.') {
            Some((stem, extension)) => format!("/static/{stem}.{hash}.{extension}"),
            None => format!("/static/{name}.{hash}"),
        }
    }
}

/// The URL of each asset, in the order of [`Asset::ALL`].
static URLS: LazyLock<[String; 4]> = LazyLock::new(|| Asset::ALL.map(Asset::versioned_url));

/// `GET /static/{file}`.
pub async fn serve(Path(file): Path<String>) -> Response {
    let wanted = format!("/static/{file}");
    let Some(asset) = Asset::ALL.into_iter().find(|asset| asset.url() == wanted) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let (_, content_type, bytes) = asset.file();
    (
        [
            (CONTENT_TYPE, content_type),
            (CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        bytes,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    use super::*;
    use crate::routes::router;
    use crate::routes::testing::test_ctx;

    async fn get(uri: &str) -> Response {
        let (_dir, ctx) = test_ctx().await;
        let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
        router(ctx).oneshot(request).await.unwrap()
    }

    #[tokio::test]
    async fn every_asset_is_served_with_long_lived_caching() {
        for asset in Asset::ALL {
            let response = get(asset.url()).await;
            assert_eq!(response.status(), StatusCode::OK, "{}", asset.url());
            assert_eq!(
                response.headers()[CACHE_CONTROL],
                "public, max-age=31536000, immutable"
            );
            assert_eq!(response.headers()[CONTENT_TYPE], asset.file().1);
        }
    }

    #[tokio::test]
    async fn an_asset_url_carries_a_content_hash() {
        let url = Asset::Style.url();
        assert!(url.starts_with("/static/style."));
        assert!(url.ends_with(".css"));
        assert_ne!(url, "/static/style.css");
    }

    #[tokio::test]
    async fn an_unhashed_or_unknown_file_is_not_found() {
        assert_eq!(
            get("/static/style.css").await.status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            get("/static/secret.txt").await.status(),
            StatusCode::NOT_FOUND
        );
    }
}
