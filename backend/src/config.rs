//! The server's configuration, read once from environment variables at start.

use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::error::ServerError;

/// Server configuration, read from environment variables.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub bind_addr: String,
    pub data_dir: DataDir,
    pub public_origin: PublicOrigin,
}

/// The directory that holds the server's state, `DATA_DIR` (default `/data`):
/// the catalog database `granit.db`, the encrypted archives in `archives/`,
/// unfinished uploads in `tmp/` and the URL-signing key `signing.key`.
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

    /// The directory of stored archives, one `<backup id>.grnt` file each.
    pub fn archives_path(&self) -> PathBuf {
        self.0.join("archives")
    }

    /// The directory uploads are written to until they are verified. It is
    /// inside the data directory so moving a file into `archives/` never
    /// crosses a filesystem.
    pub fn tmp_path(&self) -> PathBuf {
        self.0.join("tmp")
    }

    /// The file holding the key upload and download URLs are signed with.
    pub fn signing_key_path(&self) -> PathBuf {
        self.0.join("signing.key")
    }
}

#[cfg(test)]
impl From<PathBuf> for DataDir {
    fn from(path: PathBuf) -> Self {
        Self(path)
    }
}

/// The origin the desktop app and browsers reach the server on, `PUBLIC_ORIGIN`
/// (for example `https://backup.example.com`): the URLs the server hands out
/// are built on it.
///
/// Only built by parsing, which accepts an `http` or `https` URL with a host,
/// an optional port and nothing after it (a trailing `/` is allowed), and keeps
/// its canonical form: lowercase, no default port, no trailing `/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicOrigin(String);

impl PublicOrigin {
    /// The origin itself, `scheme://host[:port]`, without a trailing `/`.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for PublicOrigin {
    type Err = ServerError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        // The value is not quoted back: a URL with credentials would put them
        // in the log.
        let invalid = |reason: &str| {
            ServerError::Config(format!(
                "PUBLIC_ORIGIN {reason}; expected an origin such as https://backup.example.com"
            ))
        };
        let url = url::Url::parse(value.trim()).map_err(|_| invalid("is not a URL"))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(invalid("is not an http or https URL"));
        }
        if url.host().is_none() {
            return Err(invalid("has no host"));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(invalid("must not contain credentials"));
        }
        if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
            return Err(invalid("must not have a path, query or fragment"));
        }
        Ok(Self(url.origin().ascii_serialization()))
    }
}

fn require(name: &str) -> Result<String, ServerError> {
    std::env::var(name).map_err(|_| ServerError::Config(format!("{name} is not set")))
}

impl ServerConfig {
    /// Read the configuration from the environment: `PUBLIC_ORIGIN` is
    /// required and must be a valid origin (else [`ServerError::Config`]);
    /// `BIND_ADDR` defaults to `0.0.0.0:8080` and `DATA_DIR` to `/data`.
    pub fn from_env() -> Result<Self, ServerError> {
        Ok(Self {
            bind_addr: std::env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_string()),
            data_dir: DataDir::from_env(),
            public_origin: require("PUBLIC_ORIGIN")?.parse()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(value: &str) -> Result<PublicOrigin, ServerError> {
        value.parse()
    }

    #[test]
    fn an_https_origin_is_kept_without_a_trailing_slash() {
        assert_eq!(
            parse("https://Backup.Example.com/").unwrap().as_str(),
            "https://backup.example.com"
        );
    }

    #[test]
    fn a_non_default_port_is_kept_and_a_default_one_dropped() {
        assert_eq!(
            parse("http://localhost:8080").unwrap().as_str(),
            "http://localhost:8080"
        );
        assert_eq!(
            parse("https://backup.example.com:443").unwrap().as_str(),
            "https://backup.example.com"
        );
    }

    #[test]
    fn an_origin_with_a_path_is_refused() {
        assert!(matches!(
            parse("https://example.com/backup"),
            Err(ServerError::Config(_))
        ));
    }

    #[test]
    fn an_origin_with_a_query_is_refused() {
        assert!(parse("https://example.com/?a=b").is_err());
    }

    #[test]
    fn a_scheme_other_than_http_is_refused() {
        assert!(parse("ftp://example.com").is_err());
    }

    #[test]
    fn a_host_without_a_scheme_is_refused() {
        assert!(parse("backup.example.com").is_err());
    }

    #[test]
    fn an_origin_with_credentials_is_refused() {
        assert!(parse("https://user:pass@example.com").is_err());
    }
}
