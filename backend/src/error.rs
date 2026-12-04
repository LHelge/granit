//! The server's one error type and how it becomes an HTTP response.
//!
//! Each failure a handler can meet is a variant; [`ServerError::into_response`]
//! maps it onto a status code and an [`ApiErrorBody`]. Client errors (401, 404,
//! 409, 400) carry their message to the client; every internal failure is
//! logged in full and answered with a generic "internal server error", so no
//! database, storage or configuration detail reaches the client.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use granit_api::ApiErrorBody;

use crate::storage::StorageError;

/// Errors surfaced by the backup server, mapped onto HTTP responses.
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("invalid or missing API key")]
    Unauthorized,
    #[error("backup not found")]
    NotFound,
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    BadRequest(String),
    /// A required environment variable is missing, or the data directory
    /// cannot hold the catalog.
    #[error("configuration error: {0}")]
    Config(String),
    #[error("database migration failed: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("cannot bind {addr}: {source}")]
    Bind {
        addr: String,
        source: std::io::Error,
    },
    /// The HTTP server stopped with an I/O error after it started.
    #[error("server failed: {0}")]
    Serve(#[source] std::io::Error),
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),
    #[error(transparent)]
    Storage(#[from] StorageError),
}

impl IntoResponse for ServerError {
    fn into_response(self) -> Response {
        let status = match &self {
            ServerError::Unauthorized => StatusCode::UNAUTHORIZED,
            ServerError::NotFound => StatusCode::NOT_FOUND,
            ServerError::Conflict(_) => StatusCode::CONFLICT,
            ServerError::BadRequest(_) | ServerError::Storage(StorageError::InvalidDigest) => {
                StatusCode::BAD_REQUEST
            }
            ServerError::Config(_)
            | ServerError::Migrate(_)
            | ServerError::Bind { .. }
            | ServerError::Serve(_)
            | ServerError::Db(_)
            | ServerError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        // Internal failure details go to the log, not to the client.
        let message = if status == StatusCode::INTERNAL_SERVER_ERROR {
            tracing::error!("internal error: {self}");
            "internal server error".to_string()
        } else {
            self.to_string()
        };
        (status, Json(ApiErrorBody { message })).into_response()
    }
}

#[cfg(test)]
mod tests {
    use http_body_util::BodyExt;

    use super::*;

    async fn status_and_message(error: ServerError) -> (StatusCode, String) {
        let response = error.into_response();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body: ApiErrorBody = serde_json::from_slice(&bytes).unwrap();
        (status, body.message)
    }

    #[tokio::test]
    async fn an_invalid_digest_is_a_bad_request_with_its_message() {
        let (status, message) =
            status_and_message(ServerError::Storage(StorageError::InvalidDigest)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            message,
            "sha256_hex must be 64 lowercase hexadecimal characters"
        );
    }

    #[tokio::test]
    async fn an_internal_failure_answers_with_a_generic_message() {
        let error = ServerError::Bind {
            addr: "0.0.0.0:8080".into(),
            source: std::io::Error::from(std::io::ErrorKind::AddrInUse),
        };
        let (status, message) = status_and_message(error).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(message, "internal server error");
    }
}
