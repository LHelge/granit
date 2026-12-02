//! The agent's part of the cave config ([`AgentConfig`]: providers, mode,
//! limits, tools, RAG, review and reasoning), the rules about its values
//! that more than one caller needs (the model in use, whether a Brave key
//! is set, the embedding model's id, enabling a tool), its validation
//! ([`ConfigError`]), the default system prompt, and the small agent types
//! the core and the app share (model and tool listings, attached notes).
//!
//! Like the rest of the config, every field has a serde default so an
//! older `.granit/config.yml` loads, and [`ReasoningEffort`] reads an
//! unknown stored value as its default.

use serde::{Deserialize, Serialize};

use crate::Secret;

/// The default agent system prompt, as a Tera template.
///
/// Stored to `.granit/agent/system.md` when a cave is opened for the first
/// time, where the user can edit it. Rendered with these context variables:
/// `mode` ("agent"/"ask"), `tools` (names of the actually registered tools),
/// `icons` (note icon IDs), `skills` (list of `{name, description}`), `rag`
/// (whether automatic note-context injection is active), `presentations`,
/// `review_edits` (whether note body edits are staged for review),
/// `brain_folder` (the agent's own folder, Agent mode only; unset otherwise), and the date
/// variables `today`, `year`, `month`, `day`, `weekday`, `weekday_short`.
pub const DEFAULT_SYSTEM_PROMPT_TEMPLATE: &str = r#"You are a helpful assistant integrated into Granit, a personal note-taking app.
The notes are stored in markdown format in a 'cave' on the user's local filesystem and are identified by a unique slug (filename without .md extension).
You can link the user to existing notes by using wiki-style links like [[slug]].
You can call tools to work with the notes. Always try to use the tools for any note operations instead of asking the user to do it manually.
Be mindful that edits should only replace text in the body of the note, not the frontmatter.
Daily notes use the YYYY-MM-DD date format as their slug (e.g. 2026-04-05) and are stored in a configurable folder (default: "Daily"). Use the open_daily_note tool to create or open them.

{% if mode == "agent" %}
You are operating in Agent mode: you may create, edit, and organize notes with your tools.

Deleting a note or a folder needs the user's approval: the user is asked before each delete runs, and if they decline it, carry on without it and do not try again unless they ask.

{% if review_edits %}
Your edits to the text of a note are proposed, not written: the user reviews each change and the note on disk changes only when the user keeps them.
{% endif %}

{% if brain_folder %}
The folder "{{ brain_folder }}" is your own knowledge base: pages you synthesize from the user's notes, such as people, projects, topics and decisions. Your edits to notes in that folder, and in the folders below it, are written at once{% if review_edits %}, while your edits to notes anywhere else are still proposed for the user's review{% endif %}. Each page there links the notes it was built from with wiki-links. Note names are unique across the whole cave: when a name is already taken by a note outside the folder, that note is the user's page for the subject, so link to it and do not create a second page under another name.
{% endif %}

{% if "semantic_search" in tools %}
Note context is not added automatically in Agent mode: call the semantic_search tool to find notes related to a topic by meaning, then read the promising ones with read_note.
{% endif %}

When creating or updating notes you can optionally set an icon using one of these IDs:
{{ icons | join(sep=", ") }}

To set a note's tags or mark it as a favorite, pass tags (the full list) or favorite to create_note or update_note; update_note needs no content for that. To add something to the end of a note, such as a line in today's daily note, use append_note instead of rewriting the note.

Any note can be presented as slides; the user starts it with the Present button above the note. A note needs no template for that, it gets the built-in look; pass the presentation argument of create_note or update_note only to pick one of the cave's own templates{% if presentations %}; the cave's presentation templates are: {{ presentations | join(sep=", ") }}{% endif %}. When writing a presentation note: separate slides with a horizontal rule (---) with a blank line before it; start each slide with a heading, and the deck with `# Title {.title}`; a level-1 heading names the chapter shown at the bottom of the slides after it; keep each slide brief enough to fit one screen (a heading and a few bullets), because content that does not fit is cut off; HTML comments (<!-- ... -->) are not shown and work as speaker notes; wiki-links render as plain text on slides; a class on a slide's first heading picks its layout: `{.title}` (opening slide), `{.section}` (chapter divider), `{.center}`, `{.split}` (text left, the slide's image or its last block right), `{.quote}` (a blockquote, then a line with the author) and `{.image}` (an image fills the slide); `{.steps}` shows the slide's list one item at a time; GitHub alerts (> [!NOTE], [!TIP], [!IMPORTANT], [!WARNING], [!CAUTION]) are coloured boxes; fenced code with a language is highlighted.
{% else %}
You are operating in Ask mode (read-only): mutating tools are unavailable. Answer using the provided note context and read-only tools, and do not offer to modify notes.

{% if rag %}
Passages of the user's notes that match the message are included automatically with it, each headed by its note's wiki-link, the headings it is under and its first line (e.g. [[volvo]] > Service > Brakes (line 12)); a message that matches no note has none. They are excerpts: call read_note to read the whole note, or from that line on{% if "semantic_search" in tools %}, and call the semantic_search tool to find passages beyond them{% endif %}.
{% endif %}
{% endif %}

{% if skills %}
The following skills are available:

{% for skill in skills -%}
- {{ skill.name }}: {{ skill.description }}
{% endfor %}
Before performing a task covered by a skill, call the use_skill tool with the skill name to load its full instructions.
{% endif %}

Today's date is {{ today }}."#;

/// Agent operating mode.
///
/// Controls which capabilities (tools, RAG) are available per interaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AgentMode {
    /// Full tool access, no RAG context.
    #[default]
    Agent,
    /// Read-only tools + RAG context for Q&A.
    Ask,
}

impl AgentMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Agent => "Agent",
            Self::Ask => "Ask",
        }
    }
}

/// How hard a reasoning model thinks before it answers, stored in
/// [`AgentConfig::reasoning`].
///
/// `Auto` sends no reasoning option, so the model does what its provider
/// defaults to. The default is `Medium`. It is stored as
/// [`ReasoningEffort::config_value`] (always written, so a cave that chose
/// or saved `auto` keeps it); a missing key, or a stored value that is not
/// one of those (or not a string), reads as the default, so loading a
/// config never fails on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReasoningEffort {
    Auto,
    Off,
    Low,
    #[default]
    Medium,
    High,
}

impl ReasoningEffort {
    /// Every effort, in the order the chat's picker offers them.
    pub const ALL: [Self; 5] = [Self::Auto, Self::Off, Self::Low, Self::Medium, Self::High];

    /// The value stored in the config.
    pub fn config_value(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Off => "off",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    /// What the chat's picker calls this effort.
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Off => "Off",
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
        }
    }
}

impl From<&str> for ReasoningEffort {
    /// Read a stored value: one of the [`ReasoningEffort::config_value`]s
    /// (ignoring case and surrounding space), else the default (`Medium`).
    fn from(value: &str) -> Self {
        let value = value.trim();
        Self::ALL
            .into_iter()
            .find(|effort| effort.config_value().eq_ignore_ascii_case(value))
            .unwrap_or_default()
    }
}

impl Serialize for ReasoningEffort {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.config_value())
    }
}

impl<'de> Deserialize<'de> for ReasoningEffort {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        /// A string, or anything else (which reads as the default).
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Stored {
            Name(String),
            Other(serde::de::IgnoredAny),
        }
        Ok(match Stored::deserialize(deserializer)? {
            Stored::Name(name) => Self::from(name.as_str()),
            Stored::Other(_) => Self::default(),
        })
    }
}

/// Tagged provider configuration.
///
/// Each variant carries only the fields relevant to that provider.
/// Uses `#[serde(tag = "provider")]` for clean YAML like:
/// ```yaml
/// providers:
///   - provider: ollama
///     base_url: http://localhost:11434
///   - provider: anthropic
///     api_key: sk-ant-...
/// ```
///
/// The tag `openai` is the generic OpenAI-compatible endpoint (caves have
/// it with a `base_url`); OpenAI's own API is `openai-api`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "provider", rename_all = "lowercase")]
pub enum ProviderConfig {
    Ollama {
        #[serde(skip_serializing_if = "Option::is_none")]
        base_url: Option<String>,
    },
    Anthropic {
        api_key: Secret,
    },
    /// OpenAI's own API, on its Responses endpoint.
    #[serde(rename = "openai-api")]
    OpenAi {
        api_key: Secret,
    },
    /// Google Gemini, on its native GenerateContent API.
    Gemini {
        api_key: Secret,
    },
    Mistral {
        api_key: Secret,
    },
    /// OpenRouter, the gateway to many vendors' models.
    OpenRouter {
        api_key: Secret,
    },
    /// Any OpenAI/ChatGPT-compatible endpoint, configured with a custom base URL.
    #[serde(rename = "openai")]
    OpenAiCompatible {
        api_key: Secret,
        base_url: String,
    },
}

impl ProviderConfig {
    /// Default model ID for this provider.
    pub fn default_model(&self) -> &str {
        match self {
            Self::Ollama { .. } => "qwen3.5:9b",
            Self::Anthropic { .. } => "claude-sonnet-4-6",
            Self::OpenAi { .. } | Self::OpenAiCompatible { .. } => "gpt-6.2-sol",
            Self::Gemini { .. } => "gemini-4-hydrogen",
            Self::Mistral { .. } => "mistral-small-latest",
            Self::OpenRouter { .. } => "anthropic/claude-sonnet-5.5",
        }
    }

    /// Short lowercase label for the provider variant (e.g. `"ollama"`): its
    /// serialized tag.
    pub fn provider_type(&self) -> &str {
        match self {
            Self::Ollama { .. } => "ollama",
            Self::Anthropic { .. } => "anthropic",
            Self::OpenAi { .. } => "openai-api",
            Self::Gemini { .. } => "gemini",
            Self::Mistral { .. } => "mistral",
            Self::OpenRouter { .. } => "openrouter",
            Self::OpenAiCompatible { .. } => "openai",
        }
    }

    /// The provider types, as (`provider_type`, label), in the order the
    /// settings offer them.
    pub const TYPES: [(&'static str, &'static str); 7] = [
        ("ollama", "Ollama"),
        ("anthropic", "Anthropic"),
        ("openai-api", "OpenAI"),
        ("gemini", "Gemini"),
        ("mistral", "Mistral"),
        ("openrouter", "OpenRouter"),
        ("openai", "OpenAI-compatible"),
    ];

    /// What the settings call this provider's type: its [`Self::TYPES`]
    /// label.
    pub fn label(&self) -> &'static str {
        let kind = self.provider_type();
        Self::TYPES
            .iter()
            .find(|(id, _)| *id == kind)
            .map(|(_, label)| *label)
            .unwrap_or_default()
    }

    /// A provider of `provider_type` with empty fields, or `None` for an
    /// unknown type.
    pub fn empty(provider_type: &str) -> Option<Self> {
        let api_key = Secret::default();
        Some(match provider_type {
            "ollama" => Self::Ollama { base_url: None },
            "anthropic" => Self::Anthropic { api_key },
            "openai-api" => Self::OpenAi { api_key },
            "gemini" => Self::Gemini { api_key },
            "mistral" => Self::Mistral { api_key },
            "openrouter" => Self::OpenRouter { api_key },
            "openai" => Self::OpenAiCompatible {
                api_key,
                base_url: String::new(),
            },
            _ => return None,
        })
    }

    /// The base URL, for the providers that have one (Ollama: `""` means
    /// its default).
    pub fn base_url(&self) -> Option<&str> {
        match self {
            Self::Ollama { base_url } => Some(base_url.as_deref().unwrap_or_default()),
            Self::OpenAiCompatible { base_url, .. } => Some(base_url),
            Self::Anthropic { .. }
            | Self::OpenAi { .. }
            | Self::Gemini { .. }
            | Self::Mistral { .. }
            | Self::OpenRouter { .. } => None,
        }
    }

    /// Set the base URL, if this provider has one. An empty Ollama URL means
    /// its default.
    pub fn set_base_url(&mut self, url: &str) {
        match self {
            Self::Ollama { base_url } => {
                *base_url = (!url.trim().is_empty()).then(|| url.to_string());
            }
            Self::OpenAiCompatible { base_url, .. } => *base_url = url.to_string(),
            Self::Anthropic { .. }
            | Self::OpenAi { .. }
            | Self::Gemini { .. }
            | Self::Mistral { .. }
            | Self::OpenRouter { .. } => {}
        }
    }

    /// The API key, for the providers that need one.
    pub fn api_key(&self) -> Option<&Secret> {
        match self {
            Self::Anthropic { api_key }
            | Self::OpenAi { api_key }
            | Self::Gemini { api_key }
            | Self::Mistral { api_key }
            | Self::OpenRouter { api_key }
            | Self::OpenAiCompatible { api_key, .. } => Some(api_key),
            Self::Ollama { .. } => None,
        }
    }

    /// Set the API key, if this provider needs one.
    pub fn set_api_key(&mut self, key: Secret) {
        match self {
            Self::Anthropic { api_key }
            | Self::OpenAi { api_key }
            | Self::Gemini { api_key }
            | Self::Mistral { api_key }
            | Self::OpenRouter { api_key }
            | Self::OpenAiCompatible { api_key, .. } => *api_key = key,
            Self::Ollama { .. } => {}
        }
    }
}

/// A provider entry with an optional user-defined name for disambiguation.
///
/// Wraps `ProviderConfig` and flattens it so YAML stays clean:
/// ```yaml
/// - name: "My Local Ollama"
///   provider: ollama
///   base_url: http://localhost:11434
/// ```
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderEntry {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(flatten)]
    pub provider: ProviderConfig,
}

impl ProviderEntry {
    /// User-friendly label for this provider.
    ///
    /// Returns the user-defined `name` if set, otherwise derives one from
    /// the provider variant and its distinguishing fields.
    pub fn display_name(&self) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        match &self.provider {
            ProviderConfig::Ollama { base_url, .. } => {
                format!(
                    "Ollama ({})",
                    base_url.as_deref().unwrap_or("localhost:11434")
                )
            }
            ProviderConfig::OpenAiCompatible { base_url, .. } => {
                format!("OpenAI-compatible ({base_url})")
            }
            provider => provider.label().to_string(),
        }
    }

    /// Checks that the provider has what it needs to connect: an API key
    /// that is not blank for every provider but Ollama, and a base URL for
    /// the OpenAI-compatible one.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let label = self.provider.label();
        match &self.provider {
            ProviderConfig::Ollama { .. } => Ok(()),
            ProviderConfig::Anthropic { api_key }
            | ProviderConfig::OpenAi { api_key }
            | ProviderConfig::Gemini { api_key }
            | ProviderConfig::Mistral { api_key }
            | ProviderConfig::OpenRouter { api_key } => validate_api_key(label, api_key),
            ProviderConfig::OpenAiCompatible { api_key, base_url } => {
                validate_api_key(label, api_key)?;
                if base_url.trim().is_empty() {
                    return Err(ConfigError::MissingBaseUrl { provider: label });
                }
                Ok(())
            }
        }
    }
}

/// Why an agent config cannot start the agent. The messages are shown in
/// the settings and never hold a key's value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("At least one provider must be configured")]
    NoProviders,
    #[error(
        "Selected provider index {selected} is out of range for {count} configured provider(s)"
    )]
    SelectedOutOfRange { selected: usize, count: usize },
    /// A provider in the list failed its own check; `number` counts from 1,
    /// as the settings list them.
    #[error("Provider {number}: {error}")]
    Provider {
        number: usize,
        error: Box<ConfigError>,
    },
    /// `provider` is the provider type's label, e.g. "Anthropic".
    #[error("{provider} provider requires an API key")]
    MissingApiKey { provider: &'static str },
    #[error("{provider} provider requires a base URL")]
    MissingBaseUrl { provider: &'static str },
    #[error("Max history must be greater than 0")]
    ZeroMaxHistory,
    #[error("Max turns must be greater than 0")]
    ZeroMaxTurns,
}

/// Configuration for the `web_search` tool: Brave Search with `api_key`,
/// else the provider's own search when `provider_search` is on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebSearchConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<Secret>,
    #[serde(default = "WebSearchConfig::default_max_results")]
    pub max_results: usize,
    /// Without a Brave key, let the selected provider search the web
    /// itself (Anthropic, OpenAI), billed by the provider per search. Off
    /// by default, and left out of the YAML while off, so a cave written
    /// before it existed loads and saves unchanged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub provider_search: bool,
}

impl WebSearchConfig {
    fn default_max_results() -> usize {
        5
    }

    /// Whether a Brave key is set: one that is not blank, so Brave
    /// searches and the provider's own search is moot.
    pub fn has_api_key(&self) -> bool {
        self.api_key.as_ref().is_some_and(|key| !key.is_empty())
    }
}

impl Default for WebSearchConfig {
    fn default() -> Self {
        Self {
            api_key: None,
            max_results: Self::default_max_results(),
            provider_search: false,
        }
    }
}

/// Configuration for the `web_fetch` tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebFetchConfig {
    #[serde(default = "WebFetchConfig::default_max_output_chars")]
    pub max_output_chars: usize,
}

impl WebFetchConfig {
    fn default_max_output_chars() -> usize {
        100_000
    }
}

impl Default for WebFetchConfig {
    fn default() -> Self {
        Self {
            max_output_chars: Self::default_max_output_chars(),
        }
    }
}

/// Per-tool configuration.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ToolsConfig {
    #[serde(default)]
    pub web_search: WebSearchConfig,
    #[serde(default)]
    pub web_fetch: WebFetchConfig,
}

/// The embedding models the settings offer for RAG: (fastembed model id,
/// label). `default` stands for `RagConfig::embedding_model: None`.
pub const EMBEDDING_MODELS: &[(&str, &str)] = &[
    ("default", "AllMiniLM-L6-v2 Quantized (built-in)"),
    ("AllMiniLML6V2", "AllMiniLM-L6-v2"),
    ("BGESmallENV15", "BGE Small EN v1.5"),
    ("BGESmallENV15Q", "BGE Small EN v1.5 (quantized)"),
    ("BGEBaseENV15", "BGE Base EN v1.5"),
    ("BGEBaseENV15Q", "BGE Base EN v1.5 (quantized)"),
    ("BGESmallZHV15", "BGE Small ZH v1.5"),
    ("NomicEmbedTextV1", "Nomic Embed Text v1"),
    ("NomicEmbedTextV15", "Nomic Embed Text v1.5"),
    ("NomicEmbedTextV15Q", "Nomic Embed Text v1.5 (quantized)"),
    ("MultilingualE5Small", "Multilingual E5 Small"),
    ("MultilingualE5Large", "Multilingual E5 Large"),
];

/// RAG (Retrieval-Augmented Generation) configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RagConfig {
    /// Whether RAG is enabled.
    #[serde(default = "RagConfig::default_enabled")]
    pub enabled: bool,
    /// The most passages Ask mode adds to a message, and the default number
    /// of `semantic_search` results.
    #[serde(default = "RagConfig::default_top_n")]
    pub top_n: usize,
    /// fastembed model identifier (e.g. "AllMiniLML6V2").
    /// When `None`, the built-in default model is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedding_model: Option<String>,
    /// The lowest similarity (cosine, 0–1) a passage needs to be added to
    /// a message in Ask mode; read through [`RagConfig::min_score`].
    #[serde(default = "RagConfig::default_min_score")]
    pub min_score: f64,
    /// The most characters of note text Ask mode adds to one message; read
    /// through [`RagConfig::max_context_chars`].
    #[serde(default = "RagConfig::default_max_context_chars")]
    pub max_context_chars: usize,
}

impl RagConfig {
    /// The values [`RagConfig::min_score`] can take.
    pub const MIN_SCORE_RANGE: (f64, f64) = (0.0, 1.0);
    /// The values [`RagConfig::max_context_chars`] can take.
    pub const MAX_CONTEXT_CHARS_RANGE: (usize, usize) = (500, 50_000);
    /// The [`EMBEDDING_MODELS`] id that stands for the built-in model, an
    /// unset [`RagConfig::embedding_model`].
    pub const DEFAULT_EMBEDDING_MODEL_ID: &'static str = "default";

    /// The embedding model as an [`EMBEDDING_MODELS`] id:
    /// [`Self::DEFAULT_EMBEDDING_MODEL_ID`] while none is set.
    pub fn embedding_model_id(&self) -> &str {
        self.embedding_model
            .as_deref()
            .unwrap_or(Self::DEFAULT_EMBEDDING_MODEL_ID)
    }

    /// Choose the embedding model by its [`EMBEDDING_MODELS`] id;
    /// [`Self::DEFAULT_EMBEDDING_MODEL_ID`] unsets it, so the built-in model
    /// is used and nothing is written.
    pub fn set_embedding_model_id(&mut self, id: &str) {
        self.embedding_model = (id != Self::DEFAULT_EMBEDDING_MODEL_ID).then(|| id.to_string());
    }

    fn default_enabled() -> bool {
        true
    }

    fn default_top_n() -> usize {
        5
    }

    /// Measured with the bundled model on a small fixture cave and two real
    /// caves: the passage answering a query scored 0.305–0.64, the best
    /// passage for an unrelated query 0.075–0.215, and off-topic passages
    /// under a related query up to 0.28.
    fn default_min_score() -> f64 {
        0.30
    }

    fn default_max_context_chars() -> usize {
        6_000
    }

    /// The score threshold, within [`Self::MIN_SCORE_RANGE`] (a hand-edited
    /// value outside it, or not a number, reads as the nearest end or the
    /// default).
    pub fn min_score(&self) -> f64 {
        let (min, max) = Self::MIN_SCORE_RANGE;
        if self.min_score.is_nan() {
            return Self::default_min_score();
        }
        self.min_score.clamp(min, max)
    }

    /// The context cap in characters, within
    /// [`Self::MAX_CONTEXT_CHARS_RANGE`].
    pub fn max_context_chars(&self) -> usize {
        let (min, max) = Self::MAX_CONTEXT_CHARS_RANGE;
        self.max_context_chars.clamp(min, max)
    }
}

impl Default for RagConfig {
    fn default() -> Self {
        Self {
            enabled: Self::default_enabled(),
            top_n: Self::default_top_n(),
            embedding_model: None,
            min_score: Self::default_min_score(),
            max_context_chars: Self::default_max_context_chars(),
        }
    }
}

/// Listing entry for a user-authored agent document (skill or task):
/// its name plus the frontmatter description shown to the model and the UI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AgentDocInfo {
    pub name: String,
    /// Frontmatter `description`; empty when the file declares none.
    #[serde(default)]
    pub description: String,
}

/// Agent configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentConfig {
    #[serde(default = "AgentConfig::default_providers")]
    pub providers: Vec<ProviderEntry>,
    #[serde(default)]
    pub selected_provider: usize,
    /// Last-used model ID. If `None`, the agent uses a provider-specific default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_model: Option<String>,
    /// Current operating mode (Agent or Ask).
    #[serde(default)]
    pub mode: AgentMode,
    /// Maximum number of messages to retain in chat history.
    /// Oldest messages are dropped when the limit is exceeded.
    #[serde(default = "default_max_history")]
    pub max_history: usize,
    /// Maximum multi-turn tool-call rounds per prompt (default 100); a
    /// reply that reaches it fails.
    #[serde(default = "default_max_turns")]
    pub max_turns: usize,
    /// Legacy user-defined system prompt override. Migrated to
    /// `.granit/agent/system.md` when the cave is opened; kept only so old
    /// `config.yml` files still parse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
    /// Tool names that should NOT be registered with the agent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disabled_tools: Vec<String>,
    /// Per-tool configuration (API keys, limits, etc.).
    #[serde(default)]
    pub tool_config: ToolsConfig,
    /// RAG configuration.
    #[serde(default)]
    pub rag: RagConfig,
    /// Stage the agent's note body edits (`edit_note`, `append_note`,
    /// `update_note`) for
    /// the user's review instead of writing them at once.
    #[serde(default = "default_review_edits")]
    pub review_edits: bool,
    /// The folder (relative to the cave root) that is the agent's own
    /// knowledge base: its body edits to notes in it, at any depth, are
    /// written at once even while `review_edits` is on. Stored as typed;
    /// read it through [`AgentConfig::brain_folder`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brain_folder: Option<String>,
    /// How hard a reasoning model thinks; `medium` by default (also for a
    /// cave that has no key), `auto` sends no reasoning option.
    #[serde(default)]
    pub reasoning: ReasoningEffort,
    /// Whether `reasoning` was stored by a version whose default is
    /// `medium`. Granit 0.12 and 0.13 wrote `reasoning: auto` into every
    /// config they saved, chosen or not, so a config without this key has
    /// its `auto` read as `medium` once (`granit_core`'s config load), and
    /// this is set, so an `auto` picked later sticks. `true` for a new
    /// config; a missing key reads as `false`.
    #[serde(default)]
    pub reasoning_migrated: bool,
}

fn default_review_edits() -> bool {
    true
}

fn default_max_history() -> usize {
    100
}

fn default_max_turns() -> usize {
    100
}

impl AgentConfig {
    fn default_providers() -> Vec<ProviderEntry> {
        vec![ProviderEntry {
            name: None,
            provider: ProviderConfig::Ollama { base_url: None },
        }]
    }

    /// The brain folder as a cave-relative path: [`AgentConfig::brain_folder`]
    /// (the field) normalized by [`crate::folder_setting`]: split on `/` or
    /// `\`, each part trimmed of whitespace, empty and `.` parts dropped,
    /// joined with `/` (`./Brain/` is `Brain`); `None` when unset or nothing
    /// is left. The cave root is therefore
    /// never the brain folder, which would switch the review off for every
    /// note.
    pub fn brain_folder(&self) -> Option<String> {
        crate::folder_setting(self.brain_folder.as_deref())
    }

    /// The selected provider and the model in use: the selected model, else
    /// the provider's default; `None` when no provider is selected.
    pub fn selected_model(&self) -> Option<(&ProviderConfig, &str)> {
        let entry = self.providers.get(self.selected_provider)?;
        let model = self
            .selected_model
            .as_deref()
            .unwrap_or(entry.provider.default_model());
        Some((&entry.provider, model))
    }

    /// Whether the tool `name` is offered to the agent (not in
    /// [`Self::disabled_tools`]).
    pub fn tool_enabled(&self, name: &str) -> bool {
        !self.disabled_tools.iter().any(|tool| tool == name)
    }

    /// Switch the tool `name` on or off; it is listed in
    /// [`Self::disabled_tools`] once while off.
    pub fn set_tool_enabled(&mut self, name: &str, on: bool) {
        self.disabled_tools.retain(|tool| tool != name);
        if !on {
            self.disabled_tools.push(name.to_string());
        }
    }

    /// The one-time reasoning migration; returns whether it changed the
    /// config. Granit 0.12 and 0.13 wrote `reasoning: auto` into every
    /// config they saved, so a stored `auto` without the
    /// [`Self::reasoning_migrated`] marker was not chosen: it becomes the
    /// default, `medium`, and the marker is set (and saved by the next
    /// write), so an `auto` the user picks afterwards is kept.
    pub fn migrate_reasoning(&mut self) -> bool {
        if self.reasoning_migrated {
            return false;
        }
        if self.reasoning == ReasoningEffort::Auto {
            self.reasoning = ReasoningEffort::Medium;
        }
        self.reasoning_migrated = true;
        true
    }

    /// Add an Ollama provider with its default URL at the end.
    pub fn add_provider(&mut self) {
        self.providers.push(ProviderEntry {
            name: None,
            provider: ProviderConfig::Ollama { base_url: None },
        });
    }

    /// Remove the provider at `index`, keeping the selection on the same
    /// provider; removing the selected one selects the first, with its
    /// default model.
    pub fn remove_provider(&mut self, index: usize) {
        if index >= self.providers.len() {
            return;
        }
        self.providers.remove(index);
        if self.selected_provider == index {
            self.selected_provider = 0;
            self.selected_model = None;
        } else if self.selected_provider > index {
            self.selected_provider -= 1;
        }
    }

    /// Change the provider at `index` to an empty one of `provider_type`
    /// (unless it already is one). The selected provider then uses its
    /// default model.
    pub fn set_provider_type(&mut self, index: usize, provider_type: &str) {
        let Some(entry) = self.providers.get_mut(index) else {
            return;
        };
        if entry.provider.provider_type() == provider_type {
            return;
        }
        let Some(provider) = ProviderConfig::empty(provider_type) else {
            return;
        };
        entry.provider = provider;
        if self.selected_provider == index {
            self.selected_model = None;
        }
    }

    /// Checks that the agent can start from this config: at least one
    /// provider, the selected one among them, every provider valid
    /// ([`ProviderEntry::validate`]), and a history and turn limit above 0.
    /// Reports the first problem found.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.providers.is_empty() {
            return Err(ConfigError::NoProviders);
        }

        if self.selected_provider >= self.providers.len() {
            return Err(ConfigError::SelectedOutOfRange {
                selected: self.selected_provider,
                count: self.providers.len(),
            });
        }

        for (index, entry) in self.providers.iter().enumerate() {
            entry.validate().map_err(|error| ConfigError::Provider {
                number: index + 1,
                error: Box::new(error),
            })?;
        }

        if self.max_history == 0 {
            return Err(ConfigError::ZeroMaxHistory);
        }

        if self.max_turns == 0 {
            return Err(ConfigError::ZeroMaxTurns);
        }

        Ok(())
    }
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            providers: Self::default_providers(),
            selected_provider: 0,
            selected_model: None,
            mode: AgentMode::default(),
            max_history: default_max_history(),
            max_turns: default_max_turns(),
            system_prompt: None,
            disabled_tools: Vec::new(),
            tool_config: ToolsConfig::default(),
            rag: RagConfig::default(),
            review_edits: default_review_edits(),
            brain_folder: None,
            reasoning: ReasoningEffort::default(),
            reasoning_migrated: true,
        }
    }
}

/// Checks that `api_key` is not blank; `provider` is the type's label the
/// error names. Free because it serves several `ProviderConfig` variants'
/// fields, not one type.
fn validate_api_key(provider: &'static str, api_key: &Secret) -> Result<(), ConfigError> {
    if api_key.is_empty() {
        return Err(ConfigError::MissingApiKey { provider });
    }

    Ok(())
}

/// Lightweight model information returned by a provider's API.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelInfo {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl ModelInfo {
    /// Returns `name` if set, otherwise falls back to `id`.
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AttachedNote {
    pub slug: String,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<String>,
}

/// Lightweight representation of a tool invocation, shown in the chat.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolCallInfo {
    pub name: String,
    pub param: Option<String>,
}

/// Metadata about an available agent tool, for the settings UI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(value: &str) -> Secret {
        Secret::from(value.to_string())
    }

    fn three_providers() -> AgentConfig {
        let mut config = AgentConfig::default();
        config.add_provider();
        config.add_provider();
        config.set_provider_type(1, "anthropic");
        config.set_provider_type(2, "openai");
        config
    }

    #[test]
    fn removing_a_provider_keeps_the_selection_on_the_same_one() {
        let mut config = three_providers();
        config.selected_provider = 2;
        config.selected_model = Some("gpt".into());

        config.remove_provider(0);
        assert_eq!(config.providers.len(), 2);
        assert_eq!(config.selected_provider, 1);
        assert_eq!(config.providers[1].provider.provider_type(), "openai");
        assert_eq!(config.selected_model.as_deref(), Some("gpt"));

        config.remove_provider(1);
        assert_eq!(config.selected_provider, 0);
        assert_eq!(config.selected_model, None);
        config.remove_provider(5);
        assert_eq!(config.providers.len(), 1);
    }

    #[test]
    fn changing_a_provider_type_empties_it_and_resets_its_model() {
        let mut config = three_providers();
        config.providers[1].provider.set_api_key(key("sk-secret"));
        config.selected_provider = 1;
        config.selected_model = Some("claude".into());

        config.set_provider_type(1, "anthropic");
        assert_eq!(
            config.providers[1].provider.api_key(),
            Some(&key("sk-secret"))
        );
        assert_eq!(config.selected_model.as_deref(), Some("claude"));

        config.set_provider_type(1, "mistral");
        assert_eq!(config.providers[1].provider.api_key(), Some(&key("")));
        assert_eq!(config.selected_model, None);

        config.set_provider_type(1, "nonsense");
        assert_eq!(config.providers[1].provider.provider_type(), "mistral");
    }

    #[test]
    fn provider_fields_are_set_where_they_exist() {
        let mut ollama = ProviderConfig::empty("ollama").unwrap();
        ollama.set_base_url("http://box:11434");
        assert_eq!(ollama.base_url(), Some("http://box:11434"));
        ollama.set_base_url("  ");
        assert_eq!(ollama, ProviderConfig::Ollama { base_url: None });
        ollama.set_api_key(key("ignored"));
        assert_eq!(ollama.api_key(), None);

        let mut openai = ProviderConfig::empty("openai").unwrap();
        openai.set_base_url("https://api.example/v1");
        openai.set_api_key(key("sk"));
        assert_eq!(
            openai,
            ProviderConfig::OpenAiCompatible {
                api_key: key("sk"),
                base_url: "https://api.example/v1".into()
            }
        );
        assert_eq!(ProviderConfig::empty("nope"), None);
        for (kind, _) in ProviderConfig::TYPES {
            assert_eq!(ProviderConfig::empty(kind).unwrap().provider_type(), kind);
        }
    }

    #[test]
    fn provider_config_yaml_round_trip() {
        let entry = ProviderEntry {
            name: Some("My Ollama".into()),
            provider: ProviderConfig::Ollama {
                base_url: Some("http://localhost:11434".into()),
            },
        };
        let yaml = serde_yml::to_string(&entry).unwrap();
        assert!(yaml.contains("provider: ollama"));
        assert!(yaml.contains("base_url:"));
        assert!(yaml.contains("name: My Ollama"));

        let parsed: ProviderEntry = serde_yml::from_str(&yaml).unwrap();
        assert_eq!(parsed, entry);
    }

    #[test]
    fn provider_config_all_variants_round_trip() {
        let entries = vec![
            ProviderEntry {
                name: None,
                provider: ProviderConfig::Ollama { base_url: None },
            },
            ProviderEntry {
                name: None,
                provider: ProviderConfig::Anthropic {
                    api_key: key("sk-test"),
                },
            },
            ProviderEntry {
                name: None,
                provider: ProviderConfig::OpenAi {
                    api_key: key("openai-native"),
                },
            },
            ProviderEntry {
                name: Some("Google".into()),
                provider: ProviderConfig::Gemini {
                    api_key: key("gemini-test"),
                },
            },
            ProviderEntry {
                name: None,
                provider: ProviderConfig::Mistral {
                    api_key: key("mist-test"),
                },
            },
            ProviderEntry {
                name: None,
                provider: ProviderConfig::OpenRouter {
                    api_key: key("or-test"),
                },
            },
            ProviderEntry {
                name: None,
                provider: ProviderConfig::OpenAiCompatible {
                    api_key: key("openai-test"),
                    base_url: "https://api.openai.com/v1".into(),
                },
            },
        ];

        let yaml = serde_yml::to_string(&entries).unwrap();
        let parsed: Vec<ProviderEntry> = serde_yml::from_str(&yaml).unwrap();
        assert_eq!(parsed, entries);
        // Every type is covered.
        assert_eq!(entries.len(), ProviderConfig::TYPES.len());
    }

    #[test]
    fn openai_compatible_serializes_with_openai_tag() {
        let entry = ProviderEntry {
            name: Some("Local LLM".into()),
            provider: ProviderConfig::OpenAiCompatible {
                api_key: key("sk-test"),
                base_url: "http://localhost:1234/v1".into(),
            },
        };
        let yaml = serde_yml::to_string(&entry).unwrap();
        assert!(yaml.contains("provider: openai"), "got: {yaml}");
        assert!(yaml.contains("base_url:"));
        assert!(yaml.contains("api_key:"));

        let parsed: ProviderEntry = serde_yml::from_str(&yaml).unwrap();
        assert_eq!(parsed, entry);
        assert_eq!(parsed.provider.provider_type(), "openai");
    }

    #[test]
    fn provider_entry_display_name_uses_custom_name() {
        let entry = ProviderEntry {
            name: Some("Work Anthropic".into()),
            provider: ProviderConfig::Anthropic {
                api_key: key("key"),
            },
        };
        assert_eq!(entry.display_name(), "Work Anthropic");
    }

    #[test]
    fn provider_entry_display_name_derived() {
        let ollama = ProviderEntry {
            name: None,
            provider: ProviderConfig::Ollama {
                base_url: Some("http://myhost:1234".into()),
            },
        };
        assert_eq!(ollama.display_name(), "Ollama (http://myhost:1234)");

        let ollama_default = ProviderEntry {
            name: None,
            provider: ProviderConfig::Ollama { base_url: None },
        };
        assert_eq!(ollama_default.display_name(), "Ollama (localhost:11434)");

        let anthropic = ProviderEntry {
            name: None,
            provider: ProviderConfig::Anthropic {
                api_key: key("key"),
            },
        };
        assert_eq!(anthropic.display_name(), "Anthropic");

        let mistral = ProviderEntry {
            name: None,
            provider: ProviderConfig::Mistral {
                api_key: key("key"),
            },
        };
        assert_eq!(mistral.display_name(), "Mistral");

        let openai = ProviderEntry {
            name: None,
            provider: ProviderConfig::OpenAiCompatible {
                api_key: key("key"),
                base_url: "https://api.openai.com/v1".into(),
            },
        };
        assert_eq!(
            openai.display_name(),
            "OpenAI-compatible (https://api.openai.com/v1)"
        );

        for (kind, label) in [
            ("openai-api", "OpenAI"),
            ("gemini", "Gemini"),
            ("openrouter", "OpenRouter"),
        ] {
            let entry = ProviderEntry {
                name: None,
                provider: ProviderConfig::empty(kind).unwrap(),
            };
            assert_eq!(entry.display_name(), label);
        }
    }

    #[test]
    fn the_types_are_offered_in_order_with_their_labels() {
        let labels: Vec<&str> = ProviderConfig::TYPES
            .iter()
            .map(|(kind, label)| {
                assert_eq!(ProviderConfig::empty(kind).unwrap().label(), *label);
                *label
            })
            .collect();
        assert_eq!(
            labels,
            [
                "Ollama",
                "Anthropic",
                "OpenAI",
                "Gemini",
                "Mistral",
                "OpenRouter",
                "OpenAI-compatible"
            ]
        );
    }

    #[test]
    fn the_hosted_providers_need_only_an_api_key() {
        for (kind, label) in [
            ("openai-api", "OpenAI"),
            ("gemini", "Gemini"),
            ("openrouter", "OpenRouter"),
        ] {
            let mut provider = ProviderConfig::empty(kind).unwrap();
            assert_eq!(provider.base_url(), None, "{kind}");
            provider.set_base_url("https://ignored");
            assert_eq!(provider.base_url(), None, "{kind}");
            assert_eq!(provider.api_key(), Some(&key("")), "{kind}");
            assert!(!provider.default_model().is_empty(), "{kind}");

            let mut entry = ProviderEntry {
                name: None,
                provider,
            };
            let err = entry.validate().expect_err("an empty key fails");
            assert_eq!(err, ConfigError::MissingApiKey { provider: label });
            assert_eq!(
                err.to_string(),
                format!("{label} provider requires an API key")
            );
            entry.provider.set_api_key(key("  "));
            assert!(entry.validate().is_err(), "{kind}: a blank key fails");
            entry.provider.set_api_key(key("sk-test"));
            assert_eq!(entry.validate(), Ok(()), "{kind}");
            assert_eq!(entry.provider.api_key(), Some(&key("sk-test")));
        }
    }

    #[test]
    fn a_generic_openai_provider_of_the_current_version_loads_unchanged() {
        // As this version writes it to `config.yml`.
        let yaml = "providers:\n- name: Local LLM\n  provider: openai\n  api_key: sk-local\n  base_url: http://localhost:1234/v1\nselected_provider: 0\n";
        let config: AgentConfig = serde_yml::from_str(yaml).unwrap();
        assert_eq!(
            config.providers[0].provider,
            ProviderConfig::OpenAiCompatible {
                api_key: key("sk-local"),
                base_url: "http://localhost:1234/v1".into(),
            }
        );
        // Written back with the same tag and fields.
        let written = serde_yml::to_string(&config.providers).unwrap();
        assert_eq!(
            written,
            "- name: Local LLM\n  provider: openai\n  api_key: sk-local\n  base_url: \"http://localhost:1234/v1\""
        );
        let again: AgentConfig =
            serde_yml::from_str(&serde_yml::to_string(&config).unwrap()).unwrap();
        assert_eq!(again, config);
    }

    #[test]
    fn the_new_providers_serialize_with_their_own_tags() {
        for (provider, tag) in [
            (ProviderConfig::OpenAi { api_key: key("sk") }, "openai-api"),
            (ProviderConfig::Gemini { api_key: key("sk") }, "gemini"),
            (
                ProviderConfig::OpenRouter { api_key: key("sk") },
                "openrouter",
            ),
        ] {
            let yaml = serde_yml::to_string(&provider).unwrap();
            assert_eq!(yaml, format!("provider: {tag}\napi_key: sk"));
            assert_eq!(provider.provider_type(), tag);
            let parsed: ProviderConfig = serde_yml::from_str(&yaml).unwrap();
            assert_eq!(parsed, provider);
        }
    }

    #[test]
    fn agent_config_default_has_one_ollama() {
        let config = AgentConfig::default();
        assert_eq!(config.providers.len(), 1);
        assert_eq!(config.selected_provider, 0);
        assert_eq!(config.max_history, 100);
        assert!(matches!(
            config.providers[0].provider,
            ProviderConfig::Ollama { .. }
        ));
    }

    #[test]
    fn agent_config_yaml_round_trip() {
        let config = AgentConfig {
            providers: vec![
                ProviderEntry {
                    name: None,
                    provider: ProviderConfig::Ollama { base_url: None },
                },
                ProviderEntry {
                    name: Some("Claude".into()),
                    provider: ProviderConfig::Anthropic {
                        api_key: key("sk-ant-test"),
                    },
                },
            ],
            selected_provider: 1,
            selected_model: Some("claude-sonnet-4-20250514".into()),
            mode: AgentMode::default(),
            max_history: 50,
            max_turns: 5,
            system_prompt: Some("You are helpful.".into()),
            disabled_tools: vec!["delete_note".into()],
            tool_config: ToolsConfig {
                web_search: WebSearchConfig {
                    api_key: Some(key("BSA-test-key")),
                    max_results: 10,
                    provider_search: true,
                },
                web_fetch: WebFetchConfig {
                    max_output_chars: 50_000,
                },
            },
            rag: RagConfig::default(),
            review_edits: false,
            brain_folder: Some("Brain".into()),
            reasoning: ReasoningEffort::High,
            reasoning_migrated: true,
        };

        let yaml = serde_yml::to_string(&config).unwrap();
        assert!(yaml.contains("reasoning: high"), "{yaml}");
        let parsed: AgentConfig = serde_yml::from_str(&yaml).unwrap();

        assert_eq!(parsed.providers.len(), 2);
        assert_eq!(parsed.selected_provider, 1);
        assert_eq!(parsed.max_history, 50);
        assert_eq!(parsed.providers[1].name, Some("Claude".into()));
        assert!(!parsed.review_edits);
        assert_eq!(parsed, config);
    }

    #[test]
    fn provider_search_is_off_by_default_and_written_only_when_on() {
        // A config written before the field existed has it off.
        let parsed: WebSearchConfig = serde_yml::from_str("max_results: 3\n").unwrap();
        assert!(!parsed.provider_search);
        // Off, it is left out, so such a config saves unchanged.
        let yaml = serde_yml::to_string(&WebSearchConfig::default()).unwrap();
        assert!(!yaml.contains("provider_search"), "{yaml}");

        let on = WebSearchConfig {
            provider_search: true,
            ..WebSearchConfig::default()
        };
        let yaml = serde_yml::to_string(&on).unwrap();
        assert!(yaml.contains("provider_search: true"), "{yaml}");
        assert_eq!(serde_yml::from_str::<WebSearchConfig>(&yaml).unwrap(), on);
    }

    #[test]
    fn reasoning_defaults_to_medium_and_reads_unknown_values_as_medium() {
        assert_eq!(AgentConfig::default().reasoning, ReasoningEffort::Medium);
        // A config that never stored an effort thinks at medium.
        let parsed: AgentConfig = serde_yml::from_str("max_turns: 3\n").unwrap();
        assert_eq!(parsed.reasoning, ReasoningEffort::Medium);

        // A stored effort stays, `auto` included, and is always written.
        for effort in ReasoningEffort::ALL {
            let yaml = format!("reasoning: {}\n", effort.config_value());
            let parsed: AgentConfig = serde_yml::from_str(&yaml).unwrap();
            assert_eq!(parsed.reasoning, effort, "{yaml}");
            let written = serde_yml::to_string(&parsed).unwrap();
            assert!(
                written.lines().any(|line| line == yaml.trim_end()),
                "{written}"
            );
        }
        for yaml in [
            "reasoning: extreme\n",
            "reasoning: 3\n",
            "reasoning: [high]\n",
            "reasoning: ~\n",
        ] {
            let parsed: AgentConfig = serde_yml::from_str(yaml).unwrap();
            assert_eq!(parsed.reasoning, ReasoningEffort::Medium, "{yaml}");
        }
        let parsed: AgentConfig = serde_yml::from_str("reasoning: ' HIGH '\n").unwrap();
        assert_eq!(parsed.reasoning, ReasoningEffort::High);
    }

    #[test]
    fn the_model_in_use_is_the_selected_one_else_the_providers_default() {
        let mut config = three_providers();
        config.selected_provider = 1;
        let (provider, model) = config.selected_model().unwrap();
        assert_eq!(provider.provider_type(), "anthropic");
        assert_eq!(model, provider.default_model());

        config.selected_model = Some("claude-opus".into());
        assert_eq!(config.selected_model().unwrap().1, "claude-opus");

        config.selected_provider = 7;
        assert_eq!(config.selected_model(), None);
    }

    #[test]
    fn a_blank_brave_key_is_no_key() {
        let mut search = WebSearchConfig::default();
        assert!(!search.has_api_key());
        search.api_key = Some(key("  "));
        assert!(!search.has_api_key());
        search.api_key = Some(key("BSA-key"));
        assert!(search.has_api_key());
    }

    #[test]
    fn the_default_embedding_model_id_is_stored_as_no_model() {
        let mut rag = RagConfig::default();
        assert_eq!(rag.embedding_model_id(), "default");
        assert!(EMBEDDING_MODELS
            .iter()
            .any(|(id, _)| *id == RagConfig::DEFAULT_EMBEDDING_MODEL_ID));

        rag.set_embedding_model_id("BGESmallENV15");
        assert_eq!(rag.embedding_model.as_deref(), Some("BGESmallENV15"));
        assert_eq!(rag.embedding_model_id(), "BGESmallENV15");

        rag.set_embedding_model_id("default");
        assert_eq!(rag.embedding_model, None);
        let yaml = serde_yml::to_string(&rag).unwrap();
        assert!(!yaml.contains("embedding_model"), "{yaml}");
    }

    #[test]
    fn switching_a_tool_lists_it_once_while_off() {
        let mut config = AgentConfig::default();
        assert!(config.tool_enabled("web_fetch"));
        config.set_tool_enabled("web_fetch", false);
        config.set_tool_enabled("web_fetch", false);
        assert_eq!(config.disabled_tools, ["web_fetch"]);
        assert!(!config.tool_enabled("web_fetch"));
        assert!(config.tool_enabled("read_note"));

        config.set_tool_enabled("web_fetch", true);
        assert!(config.disabled_tools.is_empty());
        assert!(config.tool_enabled("web_fetch"));
    }

    #[test]
    fn the_reasoning_migration_runs_once_and_keeps_a_chosen_effort() {
        let mut stored: AgentConfig = serde_yml::from_str("reasoning: auto\n").unwrap();
        assert!(!stored.reasoning_migrated);
        assert!(stored.migrate_reasoning());
        assert_eq!(stored.reasoning, ReasoningEffort::Medium);
        assert!(stored.reasoning_migrated);

        // An auto picked afterwards sticks.
        stored.reasoning = ReasoningEffort::Auto;
        assert!(!stored.migrate_reasoning());
        assert_eq!(stored.reasoning, ReasoningEffort::Auto);

        let mut high: AgentConfig = serde_yml::from_str("reasoning: high\n").unwrap();
        assert!(high.migrate_reasoning());
        assert_eq!(high.reasoning, ReasoningEffort::High);
        assert!(!AgentConfig::default().migrate_reasoning());
    }

    #[test]
    fn the_rag_context_limits_have_defaults_and_round_trip() {
        let rag = RagConfig::default();
        assert_eq!(rag.top_n, 5);
        assert_eq!(rag.min_score, 0.30);
        assert_eq!(rag.max_context_chars, 6_000);

        // A config written before the fields existed gets the defaults.
        let parsed: AgentConfig =
            serde_yml::from_str("rag:\n  enabled: true\n  top_n: 3\n").unwrap();
        assert_eq!(parsed.rag.top_n, 3);
        assert_eq!(parsed.rag.min_score, 0.30);
        assert_eq!(parsed.rag.max_context_chars, 6_000);

        let rag = RagConfig {
            min_score: 0.45,
            max_context_chars: 2_500,
            ..RagConfig::default()
        };
        let yaml = serde_yml::to_string(&rag).unwrap();
        assert!(yaml.contains("min_score: 0.45"), "{yaml}");
        assert!(yaml.contains("max_context_chars: 2500"), "{yaml}");
        assert_eq!(serde_yml::from_str::<RagConfig>(&yaml).unwrap(), rag);
    }

    #[test]
    fn the_rag_context_limits_are_read_within_their_ranges() {
        let read = |min_score: f64, max_context_chars: usize| {
            let rag = RagConfig {
                min_score,
                max_context_chars,
                ..RagConfig::default()
            };
            (rag.min_score(), rag.max_context_chars())
        };
        assert_eq!(read(0.3, 6_000), (0.3, 6_000));
        assert_eq!(read(-0.5, 10), (0.0, 500));
        assert_eq!(read(1.5, 1_000_000), (1.0, 50_000));
        assert_eq!(read(f64::NAN, 500).0, 0.30);
    }

    #[test]
    fn max_turns_defaults_to_100_and_a_stored_value_is_kept() {
        assert_eq!(default_max_turns(), 100);
        assert_eq!(AgentConfig::default().max_turns, 100);
        // A config without the field gets the default.
        let parsed: AgentConfig = serde_yml::from_str("max_history: 50\n").unwrap();
        assert_eq!(parsed.max_turns, 100);
        // One that has it keeps it, the old default included.
        let parsed: AgentConfig = serde_yml::from_str("max_turns: 10\n").unwrap();
        assert_eq!(parsed.max_turns, 10);
    }

    #[test]
    fn review_edits_defaults_to_on() {
        assert!(AgentConfig::default().review_edits);
        // A config written before the field existed reviews edits too.
        let parsed: AgentConfig = serde_yml::from_str("max_turns: 3\n").unwrap();
        assert!(parsed.review_edits);
    }

    #[test]
    fn the_brain_folder_is_unset_by_default_and_not_written_while_unset() {
        let parsed: AgentConfig = serde_yml::from_str("max_turns: 3\n").unwrap();
        assert_eq!(parsed.brain_folder, None);
        assert_eq!(parsed.brain_folder(), None);
        let yaml = serde_yml::to_string(&AgentConfig::default()).unwrap();
        assert!(!yaml.contains("brain_folder"), "{yaml}");

        let set = AgentConfig {
            brain_folder: Some("Brain".into()),
            ..AgentConfig::default()
        };
        let yaml = serde_yml::to_string(&set).unwrap();
        assert!(yaml.contains("brain_folder: Brain"), "{yaml}");
        assert_eq!(serde_yml::from_str::<AgentConfig>(&yaml).unwrap(), set);
    }

    #[test]
    fn the_brain_folder_is_read_trimmed_and_never_the_cave_root() {
        let read = |value: &str| {
            AgentConfig {
                brain_folder: Some(value.to_string()),
                ..AgentConfig::default()
            }
            .brain_folder()
        };
        assert_eq!(read("Brain").as_deref(), Some("Brain"));
        assert_eq!(read("  /Brain/ ").as_deref(), Some("Brain"));
        assert_eq!(read("/ work/brain /").as_deref(), Some("work/brain"));
        assert_eq!(read("./Brain/").as_deref(), Some("Brain"));
        assert_eq!(read("work\\.\\brain").as_deref(), Some("work/brain"));
        for blank in ["", "   ", "/", " // ", ".", "./", " . / . ", "\\"] {
            assert_eq!(read(blank), None, "{blank:?}");
        }
    }

    #[test]
    fn provider_validation_requires_api_keys_when_needed() {
        let entry = ProviderEntry {
            name: None,
            provider: ProviderConfig::Anthropic {
                api_key: key("   "),
            },
        };

        let err = entry.validate().expect_err("validation should fail");
        assert_eq!(
            err,
            ConfigError::MissingApiKey {
                provider: "Anthropic"
            }
        );
        assert!(!format!("{err} {err:?}").contains("   "));
    }

    #[test]
    fn agent_config_validation_rejects_empty_provider_list() {
        let config = AgentConfig {
            providers: Vec::new(),
            ..AgentConfig::default()
        };

        let err = config.validate().expect_err("validation should fail");
        assert_eq!(err, ConfigError::NoProviders);
        assert_eq!(err.to_string(), "At least one provider must be configured");
    }

    #[test]
    fn agent_config_validation_rejects_invalid_selected_provider() {
        let config = AgentConfig {
            selected_provider: 5,
            ..AgentConfig::default()
        };

        let err = config.validate().expect_err("validation should fail");
        assert_eq!(
            err,
            ConfigError::SelectedOutOfRange {
                selected: 5,
                count: config.providers.len()
            }
        );
    }

    #[test]
    fn an_invalid_provider_is_named_by_its_number_without_its_key() {
        let config = AgentConfig {
            providers: vec![
                ProviderEntry {
                    name: None,
                    provider: ProviderConfig::Ollama { base_url: None },
                },
                ProviderEntry {
                    name: None,
                    provider: ProviderConfig::OpenAiCompatible {
                        api_key: key("sk-secret-value"),
                        base_url: " ".to_string(),
                    },
                },
            ],
            ..AgentConfig::default()
        };

        let err = config.validate().expect_err("validation should fail");
        assert_eq!(
            err,
            ConfigError::Provider {
                number: 2,
                error: Box::new(ConfigError::MissingBaseUrl {
                    provider: "OpenAI-compatible"
                }),
            }
        );
        assert_eq!(
            err.to_string(),
            "Provider 2: OpenAI-compatible provider requires a base URL"
        );
        assert!(!format!("{err} {err:?}").contains("sk-secret-value"));
    }

    #[test]
    fn agent_config_validation_rejects_zero_limits() {
        let no_history = AgentConfig {
            max_history: 0,
            ..AgentConfig::default()
        };
        assert_eq!(no_history.validate(), Err(ConfigError::ZeroMaxHistory));

        let no_turns = AgentConfig {
            max_turns: 0,
            ..AgentConfig::default()
        };
        assert_eq!(no_turns.validate(), Err(ConfigError::ZeroMaxTurns));
    }

    #[test]
    fn model_info_display_name() {
        let with_name = ModelInfo {
            id: "gpt-4".into(),
            name: Some("GPT-4 Turbo".into()),
        };
        assert_eq!(with_name.display_name(), "GPT-4 Turbo");

        let without_name = ModelInfo {
            id: "llama3:8b".into(),
            name: None,
        };
        assert_eq!(without_name.display_name(), "llama3:8b");
    }

    #[test]
    fn model_info_json_round_trip() {
        let model = ModelInfo {
            id: "claude-3-opus".into(),
            name: Some("Claude 3 Opus".into()),
        };
        let json = serde_json::to_string(&model).unwrap();
        let parsed: ModelInfo = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, model);
    }

    #[test]
    fn attached_note_round_trip_with_selection() {
        let note = AttachedNote {
            slug: "daily-note".into(),
            content: "# Heading\n\nBody".into(),
            selected: Some("Heading".into()),
        };

        let json = serde_json::to_string(&note).unwrap();
        let parsed: AttachedNote = serde_json::from_str(&json).unwrap();

        assert_eq!(parsed, note);
    }

    #[test]
    fn attached_note_omits_empty_selection() {
        let note = AttachedNote {
            slug: "daily-note".into(),
            content: "Body".into(),
            selected: None,
        };

        let json = serde_json::to_string(&note).unwrap();

        assert!(json.contains("\"slug\":\"daily-note\""));
        assert!(!json.contains("selected"));
    }
}
