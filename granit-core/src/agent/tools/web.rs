//! The web tools: `web_fetch` (a page as markdown, at most
//! `MAX_BODY_SIZE` of HTML, cut to `max_output_chars`) and `web_search`
//! through Brave Search, registered only when Brave is the search
//! (`super::web_search_source`). Both are read-only, so Ask mode has them.
//! They share one error, [`WebError`], whose message is what the model
//! reads, so it never holds the Brave key.

use granit_types::{Secret, WebFetchConfig, WebSearchConfig};
use html_to_markdown_rs::{convert, ConversionOptions, PreprocessingPreset};
use rig_core::tool::{Tool, ToolContext, ToolExecutionError};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

use super::model_error;

const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BODY_SIZE: usize = 512 * 1024; // 512 KB

/// Why `web_fetch` or `web_search` failed; its message is what the model
/// reads. reqwest's errors name the URL, never a header, so the Brave key
/// (a header) never shows.
#[derive(Debug, thiserror::Error)]
pub enum WebError {
    #[error("HTTP request failed: {0}")]
    Request(#[from] reqwest::Error),
    #[error("The server returned status {0}")]
    Status(reqwest::StatusCode),
    #[error("Expected text/html, got: {content_type}")]
    NotHtml { content_type: String },
    #[error("Response body too large ({bytes} bytes, max {MAX_BODY_SIZE})")]
    TooLarge { bytes: usize },
    #[error("HTML to markdown conversion failed: {0}")]
    Conversion(#[from] html_to_markdown_rs::error::ConversionError),
    /// The conversion, run off the async runtime, panicked or was
    /// cancelled.
    #[error("HTML to markdown conversion stopped before it finished: {0}")]
    Task(#[from] tokio::task::JoinError),
}

// ── web_fetch ──────────────────────────────────────────────────────

#[derive(Clone)]
pub(super) struct WebFetchTool {
    client: reqwest::Client,
    max_output_chars: usize,
}

impl WebFetchTool {
    pub(super) fn new(config: &WebFetchConfig) -> Result<Self, reqwest::Error> {
        let client = reqwest::Client::builder()
            .user_agent("Granit/1.0")
            .timeout(TIMEOUT)
            .build()?;

        Ok(Self {
            client,
            max_output_chars: config.max_output_chars,
        })
    }
}

#[derive(Deserialize)]
pub struct WebFetchArgs {
    url: String,
}

impl Tool for WebFetchTool {
    const NAME: &'static str = "web_fetch";
    type Error = WebError;
    type Args = WebFetchArgs;
    type Output = String;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        "Fetch a webpage and return its content as markdown. Use this to read \
                          the full content of a specific URL found via web search."
            .to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "url": {
                    "type": "string",
                    "description": "The URL of the webpage to fetch"
                }
            },
            "required": ["url"]
        })
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        let response = self.client.get(&args.url).send().await?;

        if !response.status().is_success() {
            return Err(WebError::Status(response.status()));
        }

        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");

        if !content_type.contains("text/html") {
            return Err(WebError::NotHtml {
                content_type: content_type.to_string(),
            });
        }

        let bytes = response.bytes().await?;

        if bytes.len() > MAX_BODY_SIZE {
            return Err(WebError::TooLarge { bytes: bytes.len() });
        }

        // Converting up to `MAX_BODY_SIZE` of HTML is CPU work: off the
        // async runtime.
        let markdown = tokio::task::spawn_blocking(move || html_to_markdown(&bytes)).await??;

        Ok(truncate_page(markdown, self.max_output_chars))
    }
}

/// The page `html` (UTF-8, invalid bytes replaced) as markdown, without
/// navigation, forms, images and embedded media.
fn html_to_markdown(html: &[u8]) -> Result<String, WebError> {
    let html = String::from_utf8_lossy(html);

    let mut options = ConversionOptions::default();
    options.preprocessing.preset = PreprocessingPreset::Aggressive;
    options.preprocessing.remove_navigation = true;
    options.preprocessing.remove_forms = true;
    options.skip_images = true;
    options.strip_tags = vec![
        "svg".to_string(),
        "iframe".to_string(),
        "video".to_string(),
        "audio".to_string(),
        "canvas".to_string(),
        "noscript".to_string(),
    ];

    let result = convert(&html, Some(options))?;
    Ok(result.content.unwrap_or_default())
}

/// Appended to a page [`truncate_page`] had to cut, so the model knows it
/// did not see all of it.
const TRUNCATED_NOTICE: &str = "[Page truncated: the rest of the page was cut off.]";

/// Cuts `text` to at most `limit` bytes, on a character boundary, and
/// appends [`TRUNCATED_NOTICE`] when anything was cut. A limit smaller than
/// the first character leaves only the notice.
fn truncate_page(mut text: String, limit: usize) -> String {
    if text.len() <= limit {
        return text;
    }
    text.truncate(text.floor_char_boundary(limit));
    if text.is_empty() {
        TRUNCATED_NOTICE.to_string()
    } else {
        text.push_str("\n\n");
        text.push_str(TRUNCATED_NOTICE);
        text
    }
}

// ── web_search ─────────────────────────────────────────────────────

#[derive(Clone)]
pub(super) struct WebSearchTool {
    client: reqwest::Client,
    api_key: Secret,
    max_results: usize,
}

#[derive(Deserialize, Debug)]
struct BraveResponse {
    web: Option<BraveWebResults>,
}

#[derive(Deserialize, Debug)]
struct BraveWebResults {
    results: Vec<BraveWebResult>,
}

#[derive(Deserialize, Debug)]
struct BraveWebResult {
    title: String,
    url: String,
    description: String,
}

impl WebSearchTool {
    pub(super) fn new(config: &WebSearchConfig) -> Result<Self, reqwest::Error> {
        let client = reqwest::Client::builder()
            .user_agent("Granit/1.0")
            .build()?;

        Ok(Self {
            client,
            api_key: config.api_key.clone().unwrap_or_default(),
            max_results: config.max_results,
        })
    }
}

#[derive(Deserialize)]
pub struct WebSearchArgs {
    query: String,
}

impl Tool for WebSearchTool {
    const NAME: &'static str = "web_search";
    type Error = WebError;
    type Args = WebSearchArgs;
    type Output = String;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        "Search the web using Brave Search. Returns a list of relevant results \
                          with titles, URLs, and descriptions."
            .to_string()
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "The search query to look up on the web"
                }
            },
            "required": ["query"]
        })
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        let response = self
            .client
            .get("https://api.search.brave.com/res/v1/web/search")
            .header("X-Subscription-Token", self.api_key.expose())
            .query(&[("q", &args.query), ("count", &self.max_results.to_string())])
            .send()
            .await?;

        if !response.status().is_success() {
            return Err(WebError::Status(response.status()));
        }

        let brave: BraveResponse = response.json().await?;

        let results = brave.web.map(|w| w.results).unwrap_or_default();

        if results.is_empty() {
            return Ok("No results found.".to_string());
        }

        let formatted = results
            .iter()
            .enumerate()
            .map(|(i, r)| format!("{}. {}\n   {}\n   {}", i + 1, r.title, r.url, r.description))
            .collect::<Vec<_>>()
            .join("\n\n");

        Ok(formatted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_tool_constructors_succeed_with_default_config() {
        assert!(WebFetchTool::new(&WebFetchConfig::default()).is_ok());
        assert!(WebSearchTool::new(&WebSearchConfig::default()).is_ok());
    }

    #[test]
    fn short_page_is_returned_unchanged() {
        assert_eq!(truncate_page("hello".to_string(), 5), "hello");
        assert_eq!(truncate_page("hello".to_string(), 100), "hello");
        assert_eq!(truncate_page(String::new(), 0), "");
    }

    #[test]
    fn long_page_is_cut_with_a_notice() {
        let out = truncate_page("abcdefgh".to_string(), 3);
        assert_eq!(out, format!("abc\n\n{TRUNCATED_NOTICE}"));
    }

    #[test]
    fn cut_inside_a_multibyte_character_falls_back_to_its_start() {
        // "å" is two bytes, so a limit of 7 falls inside the fourth one.
        let page = "å".repeat(10);
        let out = truncate_page(page, 7);
        let text = out
            .strip_suffix(&format!("\n\n{TRUNCATED_NOTICE}"))
            .expect("the notice ends the text");
        assert_eq!(text, "ååå");
        assert!(text.len() <= 7);
    }

    #[test]
    fn every_limit_cuts_multibyte_text_without_panicking() {
        let page = "aå€😀".repeat(5);
        for limit in 0..=page.len() + 1 {
            let out = truncate_page(page.clone(), limit);
            let text = out
                .strip_suffix(TRUNCATED_NOTICE)
                .map(|t| t.trim_end_matches('\n'))
                .unwrap_or(&out);
            assert!(text.len() <= limit, "limit {limit}: {text:?}");
            assert!(page.starts_with(text));
        }
    }

    #[test]
    fn limit_below_one_character_leaves_only_the_notice() {
        assert_eq!(truncate_page("😀".to_string(), 0), TRUNCATED_NOTICE);
        assert_eq!(truncate_page("😀".to_string(), 3), TRUNCATED_NOTICE);
    }
}
