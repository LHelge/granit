use serde::{Deserialize, Serialize};

/// The default agent system prompt, as a Tera template.
///
/// Stored to `.granit/agent/system.md` when a cave is opened for the first
/// time, where the user can edit it. Rendered with these context variables:
/// `mode` ("agent"/"ask"), `tools` (names of the actually registered tools),
/// `icons` (note icon IDs), `skills` (list of `{name, description}`), `rag`
/// (whether automatic note-context injection is active), `presentations`,
/// `review_edits` (whether note body edits are staged for review), and the date
/// variables `today`, `year`, `month`, `day`, `weekday`, `weekday_short`.
pub const DEFAULT_SYSTEM_PROMPT_TEMPLATE: &str = r#"You are a helpful assistant integrated into Granit, a personal note-taking app.
The notes are stored in markdown format in a 'cave' on the user's local filesystem and are identified by a unique slug (filename without .md extension).
You can link the user to existing notes by using wiki-style links like [[slug]].
You can call tools to work with the notes. Always try to use the tools for any note operations instead of asking the user to do it manually.
Be mindful that edits should only replace text in the body of the note, not the frontmatter.
Daily notes use the YYYY-MM-DD date format as their slug (e.g. 2026-04-05) and are stored in a configurable folder (default: "Daily"). Use the open_daily_note tool to create or open them.

{% if mode == "agent" %}
You are operating in Agent mode: you may create, edit, and organize notes with your tools.

{% if review_edits %}
Your edits to the text of a note are proposed, not written: the user reviews each change and the note on disk changes only when the user keeps them.
{% endif %}

{% if "semantic_search" in tools %}
Note context is not added automatically in Agent mode: call the semantic_search tool to find notes related to a topic by meaning, then read the promising ones with read_note.
{% endif %}

When creating or updating notes you can optionally set an icon using one of these IDs:
{{ icons | join(sep=", ") }}

A note can be presented as slides. To make a note presentable, pass the presentation argument of create_note or update_note with the name of a presentation template{% if presentations %}; the cave's presentation templates are: {{ presentations | join(sep=", ") }}{% endif %}. When writing a presentation note: separate slides with a horizontal rule (---) with a blank line before it; keep the part before the first separator short, it becomes the title slide; keep each slide brief enough to fit one screen (a heading and a few bullets), because content that does not fit is cut off; HTML comments (<!-- ... -->) are not shown and work as speaker notes; wiki-links render as plain text on slides; a class attribute on a slide's first heading picks a layout the template defines, and the default templates provide `# Chapter {.section}` for a centred chapter divider and `## Title {.two-column}` for two columns (text then image). The user starts the presentation with the Present button in the editor.
{% else %}
You are operating in Ask mode (read-only): mutating tools are unavailable. Answer using the provided note context and read-only tools, and do not offer to modify notes.

{% if rag %}
Excerpts from the most relevant notes are included automatically with each user message{% if "semantic_search" in tools %}; call the semantic_search tool if you need to find notes beyond those excerpts{% endif %}.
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
/// defaults to. It is stored as [`ReasoningEffort::config_value`]; a stored
/// value that is not one of those (or not a string) reads as `Auto`, so
/// loading a config never fails on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReasoningEffort {
    #[default]
    Auto,
    Off,
    Low,
    Medium,
    High,
}

impl ReasoningEffort {
    /// Every effort, in the order the settings offer them.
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

    /// What the settings call this effort.
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Off => "Off",
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
        }
    }

    /// Read a stored value: one of the [`ReasoningEffort::config_value`]s
    /// (ignoring case and surrounding space), else `Auto`.
    pub fn from_config(value: &str) -> Self {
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
            Stored::Name(name) => Self::from_config(&name),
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
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "provider", rename_all = "lowercase")]
pub enum ProviderConfig {
    Ollama {
        #[serde(skip_serializing_if = "Option::is_none")]
        base_url: Option<String>,
    },
    Anthropic {
        api_key: String,
    },
    Mistral {
        api_key: String,
    },
    /// Any OpenAI/ChatGPT-compatible endpoint, configured with a custom base URL.
    #[serde(rename = "openai")]
    OpenAiCompatible {
        api_key: String,
        base_url: String,
    },
}

impl ProviderConfig {
    /// Default model ID for this provider.
    pub fn default_model(&self) -> &str {
        match self {
            Self::Ollama { .. } => "qwen3.5:9b",
            Self::Anthropic { .. } => "claude-sonnet-4-6",
            Self::Mistral { .. } => "mistral-small-latest",
            Self::OpenAiCompatible { .. } => "gpt-4o-mini",
        }
    }

    /// Short lowercase label for the provider variant (e.g. `"ollama"`).
    pub fn provider_type(&self) -> &str {
        match self {
            Self::Ollama { .. } => "ollama",
            Self::Anthropic { .. } => "anthropic",
            Self::Mistral { .. } => "mistral",
            Self::OpenAiCompatible { .. } => "openai",
        }
    }

    /// The provider types, as (`provider_type`, label), in the order the
    /// settings offer them.
    pub const TYPES: [(&'static str, &'static str); 4] = [
        ("ollama", "Ollama"),
        ("anthropic", "Anthropic"),
        ("mistral", "Mistral"),
        ("openai", "OpenAI-compatible"),
    ];

    /// A provider of `provider_type` with empty fields, or `None` for an
    /// unknown type.
    pub fn empty(provider_type: &str) -> Option<Self> {
        Some(match provider_type {
            "ollama" => Self::Ollama { base_url: None },
            "anthropic" => Self::Anthropic {
                api_key: String::new(),
            },
            "mistral" => Self::Mistral {
                api_key: String::new(),
            },
            "openai" => Self::OpenAiCompatible {
                api_key: String::new(),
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
            Self::Anthropic { .. } | Self::Mistral { .. } => None,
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
            Self::Anthropic { .. } | Self::Mistral { .. } => {}
        }
    }

    /// The API key, for the providers that need one.
    pub fn api_key(&self) -> Option<&str> {
        match self {
            Self::Anthropic { api_key }
            | Self::Mistral { api_key }
            | Self::OpenAiCompatible { api_key, .. } => Some(api_key),
            Self::Ollama { .. } => None,
        }
    }

    /// Set the API key, if this provider needs one.
    pub fn set_api_key(&mut self, key: &str) {
        match self {
            Self::Anthropic { api_key }
            | Self::Mistral { api_key }
            | Self::OpenAiCompatible { api_key, .. } => *api_key = key.to_string(),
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
            ProviderConfig::Anthropic { .. } => "Anthropic".to_string(),
            ProviderConfig::Mistral { .. } => "Mistral".to_string(),
            ProviderConfig::OpenAiCompatible { base_url, .. } => {
                format!("OpenAI ({base_url})")
            }
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match &self.provider {
            ProviderConfig::Ollama { .. } => Ok(()),
            ProviderConfig::Anthropic { api_key } => validate_api_key("Anthropic", api_key),
            ProviderConfig::Mistral { api_key } => validate_api_key("Mistral", api_key),
            ProviderConfig::OpenAiCompatible { api_key, base_url } => {
                validate_api_key("OpenAI", api_key)?;
                if base_url.trim().is_empty() {
                    return Err("OpenAI provider requires a base URL".to_string());
                }
                Ok(())
            }
        }
    }
}

/// Configuration for the `web_search` tool (Brave Search).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebSearchConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default = "WebSearchConfig::default_max_results")]
    pub max_results: usize,
}

impl WebSearchConfig {
    fn default_max_results() -> usize {
        5
    }
}

impl Default for WebSearchConfig {
    fn default() -> Self {
        Self {
            api_key: None,
            max_results: Self::default_max_results(),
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
    /// Number of similar notes to retrieve per agent query.
    #[serde(default = "RagConfig::default_top_n")]
    pub top_n: usize,
    /// fastembed model identifier (e.g. "AllMiniLML6V2").
    /// When `None`, the built-in default model is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedding_model: Option<String>,
}

impl RagConfig {
    fn default_enabled() -> bool {
        true
    }

    fn default_top_n() -> usize {
        5
    }
}

impl Default for RagConfig {
    fn default() -> Self {
        Self {
            enabled: Self::default_enabled(),
            top_n: Self::default_top_n(),
            embedding_model: None,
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
    /// Maximum multi-turn tool-call rounds per prompt.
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
    /// Stage the agent's note body edits (`edit_note`, `update_note`) for
    /// the user's review instead of writing them at once.
    #[serde(default = "default_review_edits")]
    pub review_edits: bool,
    /// How hard a reasoning model thinks; `auto` (the default) sends no
    /// reasoning option.
    #[serde(default)]
    pub reasoning: ReasoningEffort,
}

fn default_review_edits() -> bool {
    true
}

fn default_max_history() -> usize {
    100
}

fn default_max_turns() -> usize {
    10
}

impl AgentConfig {
    fn default_providers() -> Vec<ProviderEntry> {
        vec![ProviderEntry {
            name: None,
            provider: ProviderConfig::Ollama { base_url: None },
        }]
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

    pub fn validate(&self) -> Result<(), String> {
        if self.providers.is_empty() {
            return Err("At least one provider must be configured".to_string());
        }

        if self.selected_provider >= self.providers.len() {
            return Err(format!(
                "Selected provider index {} is out of range for {} configured provider(s)",
                self.selected_provider,
                self.providers.len()
            ));
        }

        for (index, entry) in self.providers.iter().enumerate() {
            entry
                .validate()
                .map_err(|err| format!("Provider {}: {err}", index + 1))?;
        }

        if self.max_history == 0 {
            return Err("Max history must be greater than 0".to_string());
        }

        if self.max_turns == 0 {
            return Err("Max turns must be greater than 0".to_string());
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
            reasoning: ReasoningEffort::default(),
        }
    }
}

fn validate_api_key(provider: &str, api_key: &str) -> Result<(), String> {
    if api_key.trim().is_empty() {
        return Err(format!("{provider} provider requires an API key"));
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
        config.providers[1].provider.set_api_key("sk-secret");
        config.selected_provider = 1;
        config.selected_model = Some("claude".into());

        config.set_provider_type(1, "anthropic");
        assert_eq!(config.providers[1].provider.api_key(), Some("sk-secret"));
        assert_eq!(config.selected_model.as_deref(), Some("claude"));

        config.set_provider_type(1, "mistral");
        assert_eq!(config.providers[1].provider.api_key(), Some(""));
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
        ollama.set_api_key("ignored");
        assert_eq!(ollama.api_key(), None);

        let mut openai = ProviderConfig::empty("openai").unwrap();
        openai.set_base_url("https://api.example/v1");
        openai.set_api_key("sk");
        assert_eq!(
            openai,
            ProviderConfig::OpenAiCompatible {
                api_key: "sk".into(),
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
                    api_key: "sk-test".into(),
                },
            },
            ProviderEntry {
                name: None,
                provider: ProviderConfig::Mistral {
                    api_key: "mist-test".into(),
                },
            },
            ProviderEntry {
                name: None,
                provider: ProviderConfig::OpenAiCompatible {
                    api_key: "openai-test".into(),
                    base_url: "https://api.openai.com/v1".into(),
                },
            },
        ];

        let yaml = serde_yml::to_string(&entries).unwrap();
        let parsed: Vec<ProviderEntry> = serde_yml::from_str(&yaml).unwrap();
        assert_eq!(parsed, entries);
    }

    #[test]
    fn openai_compatible_serializes_with_openai_tag() {
        let entry = ProviderEntry {
            name: Some("Local LLM".into()),
            provider: ProviderConfig::OpenAiCompatible {
                api_key: "sk-test".into(),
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
                api_key: "key".into(),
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
                api_key: "key".into(),
            },
        };
        assert_eq!(anthropic.display_name(), "Anthropic");

        let mistral = ProviderEntry {
            name: None,
            provider: ProviderConfig::Mistral {
                api_key: "key".into(),
            },
        };
        assert_eq!(mistral.display_name(), "Mistral");

        let openai = ProviderEntry {
            name: None,
            provider: ProviderConfig::OpenAiCompatible {
                api_key: "key".into(),
                base_url: "https://api.openai.com/v1".into(),
            },
        };
        assert_eq!(openai.display_name(), "OpenAI (https://api.openai.com/v1)");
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
                        api_key: "sk-ant-test".into(),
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
                    api_key: Some("BSA-test-key".into()),
                    max_results: 10,
                },
                web_fetch: WebFetchConfig {
                    max_output_chars: 50_000,
                },
            },
            rag: RagConfig::default(),
            review_edits: false,
            reasoning: ReasoningEffort::High,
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
    fn reasoning_defaults_to_auto_and_reads_unknown_values_as_auto() {
        assert_eq!(AgentConfig::default().reasoning, ReasoningEffort::Auto);
        // A config written before the field existed sends no reasoning option.
        let parsed: AgentConfig = serde_yml::from_str("max_turns: 3\n").unwrap();
        assert_eq!(parsed.reasoning, ReasoningEffort::Auto);

        for effort in ReasoningEffort::ALL {
            let yaml = format!("reasoning: {}\n", effort.config_value());
            let parsed: AgentConfig = serde_yml::from_str(&yaml).unwrap();
            assert_eq!(parsed.reasoning, effort, "{yaml}");
        }
        for yaml in [
            "reasoning: extreme\n",
            "reasoning: 3\n",
            "reasoning: [high]\n",
            "reasoning: ~\n",
        ] {
            let parsed: AgentConfig = serde_yml::from_str(yaml).unwrap();
            assert_eq!(parsed.reasoning, ReasoningEffort::Auto, "{yaml}");
        }
        let parsed: AgentConfig = serde_yml::from_str("reasoning: ' HIGH '\n").unwrap();
        assert_eq!(parsed.reasoning, ReasoningEffort::High);
    }

    #[test]
    fn review_edits_defaults_to_on() {
        assert!(AgentConfig::default().review_edits);
        // A config written before the field existed reviews edits too.
        let parsed: AgentConfig = serde_yml::from_str("max_turns: 3\n").unwrap();
        assert!(parsed.review_edits);
    }

    #[test]
    fn provider_validation_requires_api_keys_when_needed() {
        let entry = ProviderEntry {
            name: None,
            provider: ProviderConfig::Anthropic {
                api_key: "   ".into(),
            },
        };

        let err = entry.validate().expect_err("validation should fail");
        assert!(err.contains("requires an API key"));
    }

    #[test]
    fn agent_config_validation_rejects_empty_provider_list() {
        let config = AgentConfig {
            providers: Vec::new(),
            ..AgentConfig::default()
        };

        let err = config.validate().expect_err("validation should fail");
        assert!(err.contains("At least one provider"));
    }

    #[test]
    fn agent_config_validation_rejects_invalid_selected_provider() {
        let config = AgentConfig {
            selected_provider: 5,
            ..AgentConfig::default()
        };

        let err = config.validate().expect_err("validation should fail");
        assert!(err.contains("out of range"));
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
