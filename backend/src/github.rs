//! The two GitHub calls of an OAuth sign-in: exchanging the code GitHub
//! sent the browser back with for an access token, and reading the profile
//! of the account that token belongs to.
//!
//! The sign-in requests no scope, so the token can read public profile
//! information only; it is used for the one `GET /user` and dropped. Neither
//! the client secret, the code nor the token is ever logged or put in an
//! error, and request errors are stripped of their URL before they are kept.

use std::time::Duration;

use serde::Deserialize;

use crate::config::GitHubConfig;
use crate::secret::Secret;

/// Where browsers are sent to authorize, and where the code is exchanged.
const GITHUB_WEB: &str = "https://github.com";
/// The REST API the profile is read from.
const GITHUB_API: &str = "https://api.github.com";

/// How long one call to GitHub may take.
const TIMEOUT: Duration = Duration::from_secs(15);

/// Errors of the calls to GitHub.
#[derive(Debug, thiserror::Error)]
pub enum GitHubError {
    #[error("cannot set up the HTTP client for GitHub: {0}")]
    Client(#[source] reqwest::Error),
    #[error("GitHub could not be reached: {0}")]
    Request(#[source] reqwest::Error),
    #[error("GitHub answered {0}")]
    Status(reqwest::StatusCode),
    /// GitHub refused the code exchange; the value is its error code (such
    /// as `bad_verification_code`), never the code itself.
    #[error("GitHub refused the sign-in: {0}")]
    Refused(String),
    #[error("GitHub's answer could not be read")]
    InvalidResponse,
}

impl From<reqwest::Error> for GitHubError {
    fn from(err: reqwest::Error) -> Self {
        Self::Request(err.without_url())
    }
}

/// The GitHub account that signed in.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GitHubUser {
    /// The account's numeric id, which never changes.
    pub id: i64,
    pub login: String,
    /// The display name, when the account has one.
    pub name: Option<String>,
}

/// The token endpoint's answer: a token, or an error code with status 200.
/// No `Debug`, since it holds the token.
#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    error: Option<String>,
}

/// A client of the OAuth app configured for this server.
#[derive(Debug)]
pub struct GitHub {
    http: reqwest::Client,
    client_id: String,
    client_secret: Secret,
    web_base: String,
    api_base: String,
}

impl GitHub {
    /// A client of github.com for the configured OAuth app.
    pub fn new(config: &GitHubConfig) -> Result<Self, GitHubError> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("granit-server/", env!("CARGO_PKG_VERSION")))
            .timeout(TIMEOUT)
            .build()
            .map_err(GitHubError::Client)?;
        Ok(Self::with_client(
            http,
            config,
            GITHUB_WEB.to_string(),
            GITHUB_API.to_string(),
        ))
    }

    /// A client of a fake GitHub at `web_base` and `api_base`, for tests.
    /// It ignores proxy settings, since the fake is on the loopback.
    #[cfg(test)]
    pub fn with_base_urls(config: &GitHubConfig, web_base: &str, api_base: &str) -> Self {
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(TIMEOUT)
            .build()
            .unwrap();
        Self::with_client(http, config, web_base.to_string(), api_base.to_string())
    }

    fn with_client(
        http: reqwest::Client,
        config: &GitHubConfig,
        web_base: String,
        api_base: String,
    ) -> Self {
        Self {
            http,
            client_id: config.client_id.clone(),
            client_secret: config.client_secret.clone(),
            web_base,
            api_base,
        }
    }

    /// The URL to send the browser to: GitHub asks the user to authorize the
    /// app and then redirects to `redirect_uri` with a code and `state`. No
    /// scope is requested, which grants read access to public profile
    /// information only.
    pub fn authorize_url(&self, state: &str, redirect_uri: &str) -> String {
        let mut url = format!("{}/login/oauth/authorize", self.web_base);
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("client_id", &self.client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("state", state)
            .append_pair("allow_signup", "false")
            .finish();
        url.push('?');
        url.push_str(&query);
        url
    }

    /// The account that authorized the app with `code`.
    pub async fn user_for_code(
        &self,
        code: &str,
        redirect_uri: &str,
    ) -> Result<GitHubUser, GitHubError> {
        let token = self.exchange(code, redirect_uri).await?;
        let response = self
            .http
            .get(format!("{}/user", self.api_base))
            .bearer_auth(&token)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(GitHubError::Status(response.status()));
        }
        response
            .json()
            .await
            .map_err(|_| GitHubError::InvalidResponse)
    }

    /// Exchange `code` for an access token.
    async fn exchange(&self, code: &str, redirect_uri: &str) -> Result<String, GitHubError> {
        let response = self
            .http
            .post(format!("{}/login/oauth/access_token", self.web_base))
            .header(reqwest::header::ACCEPT, "application/json")
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.expose()),
                ("code", code),
                ("redirect_uri", redirect_uri),
            ])
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(GitHubError::Status(response.status()));
        }
        let answer: TokenResponse = response
            .json()
            .await
            .map_err(|_| GitHubError::InvalidResponse)?;
        match (answer.access_token, answer.error) {
            (Some(token), None) => Ok(token),
            (_, Some(error)) => Err(GitHubError::Refused(error)),
            (None, None) => Err(GitHubError::InvalidResponse),
        }
    }
}
