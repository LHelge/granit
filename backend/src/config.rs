//! The server's configuration, read once from environment variables at start.

use std::fmt;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::error::ServerError;
use crate::secret::Secret;

/// Server configuration, read from environment variables.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub bind_addr: String,
    pub data_dir: DataDir,
    pub public_origin: PublicOrigin,
    pub github: GitHubConfig,
    /// `RETENTION_KEEP`; `None` keeps every snapshot.
    pub retention: Option<RetentionKeep>,
}

/// How many complete snapshots of each cave the server keeps,
/// `RETENTION_KEEP`: when a backup completes, the cave's older complete
/// snapshots beyond this count are deleted (`backups::UserBackups::prune`).
///
/// Only built by parsing, which accepts a positive whole number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionKeep(NonZeroU32);

impl RetentionKeep {
    /// The number of snapshots kept per cave, at least 1.
    pub fn get(self) -> u32 {
        self.0.get()
    }
}

impl fmt::Display for RetentionKeep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for RetentionKeep {
    type Err = ServerError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value.trim().parse::<NonZeroU32>().map(Self).map_err(|_| {
            ServerError::Config(format!(
                "RETENTION_KEEP must be a positive whole number of snapshots, not {:?}",
                value.trim()
            ))
        })
    }
}

/// The GitHub OAuth app the web UI signs in with, and who may sign in.
#[derive(Debug, Clone)]
pub struct GitHubConfig {
    /// `GITHUB_CLIENT_ID`, the OAuth app's public client id.
    pub client_id: String,
    /// `GITHUB_CLIENT_SECRET`, held so that the configuration can be
    /// debug-printed and logged without it.
    pub client_secret: Secret,
    /// `GITHUB_ALLOWED_USERS`.
    pub allowed_users: AllowedUsers,
}

/// The GitHub logins allowed to sign in, `GITHUB_ALLOWED_USERS`: a
/// comma-separated list, compared without regard to case. An empty list
/// allows no one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AllowedUsers(Vec<String>);

impl AllowedUsers {
    /// Whether `login` is on the list.
    pub fn allows(&self, login: &str) -> bool {
        let login = login.to_lowercase();
        self.0.contains(&login)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl FromStr for AllowedUsers {
    type Err = std::convert::Infallible;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Ok(Self(
            value
                .split(',')
                .map(|login| login.trim().to_lowercase())
                .filter(|login| !login.is_empty())
                .collect(),
        ))
    }
}

/// The directory that holds the server's state, `DATA_DIR` (default `/data`):
/// the catalog database `granit.db`, the encrypted archives in `archives/`,
/// unfinished uploads in `tmp/` and the URL-signing key `signing.key`.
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
    /// Read the configuration from the environment: `PUBLIC_ORIGIN`,
    /// `GITHUB_CLIENT_ID` and `GITHUB_CLIENT_SECRET` are required, and the
    /// origin must be valid (else [`ServerError::Config`]);
    /// `GITHUB_ALLOWED_USERS` may be missing, which allows no one;
    /// `BIND_ADDR` defaults to `0.0.0.0:8080` and `DATA_DIR` to `/data`;
    /// `RETENTION_KEEP` may be missing or empty, which prunes nothing, and
    /// is otherwise a positive whole number (else [`ServerError::Config`]).
    pub fn from_env() -> Result<Self, ServerError> {
        let allowed_users = match std::env::var("GITHUB_ALLOWED_USERS") {
            Ok(list) => list.parse().unwrap_or_default(),
            Err(_) => AllowedUsers::default(),
        };
        // Empty counts as not set, so that a compose file can pass the
        // variable through unconditionally.
        let retention = match std::env::var("RETENTION_KEEP") {
            Ok(count) if count.trim().is_empty() => None,
            Ok(count) => Some(count.parse()?),
            Err(std::env::VarError::NotPresent) => None,
            Err(std::env::VarError::NotUnicode(_)) => {
                return Err(ServerError::Config(
                    "RETENTION_KEEP must be a positive whole number of snapshots".to_string(),
                ))
            }
        };
        Ok(Self {
            bind_addr: std::env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_string()),
            data_dir: DataDir::from_env(),
            public_origin: require("PUBLIC_ORIGIN")?.parse()?,
            github: GitHubConfig {
                client_id: require("GITHUB_CLIENT_ID")?,
                client_secret: Secret::new(require("GITHUB_CLIENT_SECRET")?),
                allowed_users,
            },
            retention,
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

    #[test]
    fn a_positive_retention_count_is_accepted() {
        let keep: RetentionKeep = " 7 ".parse().unwrap();
        assert_eq!(keep.get(), 7);
        assert_eq!(keep.to_string(), "7");
    }

    #[test]
    fn a_retention_count_that_is_not_positive_names_the_variable() {
        for value in ["0", "-3", "three", "2.5", ""] {
            match value.parse::<RetentionKeep>() {
                Err(ServerError::Config(message)) => {
                    assert!(message.contains("RETENTION_KEEP"), "{message}")
                }
                other => panic!("{value:?} was accepted: {other:?}"),
            }
        }
    }

    #[test]
    fn allowed_users_are_compared_without_case_and_spaces() {
        let allowed: AllowedUsers = " OctoCat , monalisa,,".parse().unwrap();
        assert!(allowed.allows("octocat"));
        assert!(allowed.allows("MonaLisa"));
        assert!(!allowed.allows("hubot"));
    }

    #[test]
    fn an_empty_allowlist_allows_no_one() {
        let allowed: AllowedUsers = " , ".parse().unwrap();
        assert!(allowed.is_empty());
        assert!(!allowed.allows(""));
        assert!(!AllowedUsers::default().allows("octocat"));
    }

    #[test]
    fn the_client_secret_is_not_in_the_debug_output() {
        let config = GitHubConfig {
            client_id: "Iv1.abc".into(),
            client_secret: Secret::new("s3cr3t-value".into()),
            allowed_users: AllowedUsers::default(),
        };
        let printed = format!("{config:?}");
        assert!(!printed.contains("s3cr3t-value"));
        assert!(printed.contains("[redacted]"));
    }
}
