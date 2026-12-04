//! The server's configuration, read once from environment variables at start.

use std::path::{Path, PathBuf};

use crate::error::ServerError;

/// Server configuration, read from environment variables.
///
/// No `Debug`: it holds the S3 keys, which must never be printed.
#[derive(Clone)]
pub struct ServerConfig {
    pub bind_addr: String,
    pub data_dir: DataDir,
    pub s3: S3Config,
}

/// The directory that holds the server's state, `DATA_DIR` (default `/data`).
/// The catalog database lives in it as `granit.db`.
///
/// The CLI subcommands read it on its own, since they need nothing else of
/// the configuration.
#[derive(Debug, Clone)]
pub struct DataDir(PathBuf);

impl DataDir {
    pub fn from_env() -> Self {
        Self(std::env::var_os("DATA_DIR").map_or_else(|| PathBuf::from("/data"), PathBuf::from))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The SQLite catalog's file inside the directory.
    pub fn catalog_path(&self) -> PathBuf {
        self.0.join("granit.db")
    }
}

#[cfg(test)]
impl From<PathBuf> for DataDir {
    fn from(path: PathBuf) -> Self {
        Self(path)
    }
}

/// The S3-compatible store. No `Debug`: it holds the access and secret keys.
#[derive(Clone)]
pub struct S3Config {
    /// Endpoint the server itself talks to (docker-internal), e.g. `http://rustfs:9000`.
    pub endpoint: String,
    /// Endpoint presigned URLs are signed against — must be the origin the
    /// desktop app can reach (the Caddy origin), e.g. `http://localhost:8080`.
    pub public_endpoint: String,
    pub bucket: String,
    pub access_key: String,
    pub secret_key: String,
}

fn require(name: &str) -> Result<String, ServerError> {
    std::env::var(name).map_err(|_| ServerError::Config(format!("{name} is not set")))
}

impl ServerConfig {
    /// Read the configuration from the environment: `S3_ENDPOINT`,
    /// `S3_PUBLIC_ENDPOINT`, `S3_ACCESS_KEY` and `S3_SECRET_KEY` are required
    /// (a missing one is [`ServerError::Config`]); `BIND_ADDR` defaults to
    /// `0.0.0.0:8080`, `DATA_DIR` to `/data` and `S3_BUCKET` to
    /// `granit-backups`.
    pub fn from_env() -> Result<Self, ServerError> {
        Ok(Self {
            bind_addr: std::env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_string()),
            data_dir: DataDir::from_env(),
            s3: S3Config {
                endpoint: require("S3_ENDPOINT")?,
                public_endpoint: require("S3_PUBLIC_ENDPOINT")?,
                bucket: std::env::var("S3_BUCKET").unwrap_or_else(|_| "granit-backups".to_string()),
                access_key: require("S3_ACCESS_KEY")?,
                secret_key: require("S3_SECRET_KEY")?,
            },
        })
    }
}
