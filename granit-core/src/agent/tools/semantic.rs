//! `semantic_search`: passages of notes related to a query by meaning,
//! from the RAG index (`CaveVectorIndex::search_passages`), each with the
//! line `read_note` can read on from. It is registered only while the cave
//! has an index, and reads no cave itself, so it does not go through
//! `on_cave`.

use rig_core::tool::{Tool, ToolContext, ToolExecutionError};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::model_error;
use crate::agent::vectordb::{CaveVectorIndex, PassageMatch};
use crate::agent::AgentError;

// ── semantic_search ────────────────────────────────────────────────

/// At most this many passages of one note are returned, so one long note
/// cannot fill the results.
const PASSAGES_PER_NOTE: usize = 2;

/// A snippet is cut after this many characters.
const SNIPPET_CHARS: usize = 600;

#[derive(Deserialize)]
pub struct SemanticSearchArgs {
    /// Natural-language description of what to find.
    query: String,
    /// Maximum number of results (defaults to the configured RAG top_n).
    max_results: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct SemanticMatch {
    slug: String,
    /// The headings the passage lies under (`Volvo > Service`); empty
    /// before the note's first heading.
    heading: String,
    /// The passage's first body line, 1-based: `read_note`'s `offset`.
    line: usize,
    /// The passage's text, cut after [`SNIPPET_CHARS`] characters.
    snippet: String,
    /// `snippet` was cut.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    snippet_truncated: bool,
    /// Cosine similarity in [-1, 1]; higher is more similar.
    score: f64,
}

impl From<PassageMatch> for SemanticMatch {
    fn from(found: PassageMatch) -> Self {
        let (snippet, snippet_truncated) = match found.text.char_indices().nth(SNIPPET_CHARS) {
            Some((at, _)) => (format!("{}…", &found.text[..at]), true),
            None => (found.text, false),
        };
        Self {
            slug: found.slug,
            heading: found.heading_path.join(" > "),
            line: found.line,
            snippet,
            snippet_truncated,
            score: found.score,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct SemanticSearchOutput {
    results: Vec<SemanticMatch>,
}

pub(super) struct SemanticSearchTool {
    pub(super) index: CaveVectorIndex,
    pub(super) default_top_n: usize,
}

impl Tool for SemanticSearchTool {
    const NAME: &'static str = "semantic_search";
    type Error = AgentError;
    type Args = SemanticSearchArgs;
    type Output = SemanticSearchOutput;

    fn map_error(&self, error: Self::Error) -> ToolExecutionError {
        model_error(error)
    }

    fn description(&self) -> String {
        format!(
            "Find passages of notes semantically related to a query using vector embeddings, best first. \
             Use this to locate content by meaning when keyword search (list_notes/search_content) is too \
             literal. Each result is one passage: the note's slug, the heading it is under, line (its first \
             body line, 1-based: pass it to read_note as offset to read on from there), a snippet of its \
             text (cut after {SNIPPET_CHARS} characters) and a similarity score; at most \
             {PASSAGES_PER_NOTE} passages per note. Results may be incomplete while the cave is still being \
             indexed."
        )
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "Natural-language description of the content to find."
                },
                "max_results": {
                    "type": "integer",
                    "description": "Maximum number of passages to return."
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
        let n = args.max_results.unwrap_or(self.default_top_n).max(1);
        let results = self
            .index
            .search_passages(&args.query, n, PASSAGES_PER_NOTE, None)
            .await?
            .into_iter()
            .map(SemanticMatch::from)
            .collect();
        Ok(SemanticSearchOutput { results })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> PassageMatch {
        PassageMatch {
            slug: "volvo".into(),
            heading_path: vec!["Service".into(), "Brakes".into()],
            line: 12,
            line_count: 4,
            text: text.into(),
            score: 0.61,
        }
    }

    #[test]
    fn a_result_names_the_passage() {
        let result = serde_json::to_value(SemanticMatch::from(found("Pads replaced."))).unwrap();
        assert_eq!(
            result,
            json!({
                "slug": "volvo",
                "heading": "Service > Brakes",
                "line": 12,
                "snippet": "Pads replaced.",
                "score": 0.61,
            })
        );
    }

    #[test]
    fn a_long_snippet_is_cut() {
        let text = "å".repeat(SNIPPET_CHARS + 5);
        let result = SemanticMatch::from(found(&text));
        assert!(result.snippet_truncated);
        assert_eq!(result.snippet.chars().count(), SNIPPET_CHARS + 1);
        let exact = SemanticMatch::from(found(&"a".repeat(SNIPPET_CHARS)));
        assert!(!exact.snippet_truncated);
    }
}
