//! Which of a provider's listed models the chat offers, and the picker's
//! search over them.
//!
//! A provider's model list holds more than chat models: OpenAI's and
//! Gemini's list their embedding, speech, image and video models too, and a
//! local Ollama its embedding models. The agent can only chat (with tools),
//! so [`chats`] leaves the others out. What rig 0.47 reports per model is
//! used first: a model kind (`type`) that is not a chat kind, or tool calls
//! reported as unsupported, drop the model. rig fills the kind from the
//! listing's `type` field on the OpenAI wire: Mistral sends `base` or
//! `fine-tuned` (chat models), and some OpenAI-compatible hosts (Together,
//! for one) `chat`, `language`, `image`, `embedding`, `rerank` or `audio`;
//! no listing of these providers reports tool-call support. So the rest is
//! a name filter per provider ([`non_chat_words`]): a model whose id
//! contains one of the provider's words as a whole part (the id split at
//! `-`, `_`, `.`, `/` and `:`) is left out. OpenRouter gets no name filter:
//! its listing holds only models that answer in text (some of them also
//! make images, with `image` in their ids), and its embedding models are
//! listed elsewhere.

use granit_types::ProviderConfig;
use rig_core::model::ModelInfo;

/// Words of a model id that mark a model that cannot chat, for every
/// provider whose list holds such models: embeddings, speech in and out,
/// image generation and moderation.
const COMMON_NON_CHAT: &[&str] = &[
    "embed",
    "embedding",
    "embeddings",
    "tts",
    "whisper",
    "transcribe",
    "dall-e",
    "image",
    "moderation",
];

/// OpenAI's own non-chat models beyond the common ones: the realtime and
/// audio models (speech over another API), the legacy completion models
/// (`davinci-002`, `babbage-002`) and Sora (video).
const OPENAI_NON_CHAT: &[&str] = &["realtime", "audio", "davinci", "babbage", "sora"];

/// Gemini's non-chat models beyond the common ones: Imagen (images), Veo
/// (video), Lyria (music), the attributed question answering model `aqa`
/// and the Live API models (`live`, `native-audio`), which only stream
/// speech.
const GEMINI_NON_CHAT: &[&str] = &["imagen", "veo", "lyria", "aqa", "live", "native-audio"];

/// Mistral's non-chat models beyond the common ones: OCR.
const MISTRAL_NON_CHAT: &[&str] = &["ocr"];

/// Model kinds rig may report (`ModelInfo::type`) that are not chat models.
const NON_CHAT_KINDS: &[&str] = &[
    "embedding",
    "embeddings",
    "image",
    "audio",
    "moderation",
    "rerank",
    "transcription",
    "tts",
    "video",
];

/// The words of a model id that leave the model out of `provider`'s list
/// (see the module docs). Anthropic lists only chat models and OpenRouter
/// only models that answer in text, so they have none.
pub fn non_chat_words(provider: &ProviderConfig) -> Vec<&'static str> {
    let extra: &[&str] = match provider {
        ProviderConfig::Anthropic { .. } | ProviderConfig::OpenRouter { .. } => return Vec::new(),
        ProviderConfig::OpenAi { .. } => OPENAI_NON_CHAT,
        ProviderConfig::Gemini { .. } => GEMINI_NON_CHAT,
        ProviderConfig::Mistral { .. } => MISTRAL_NON_CHAT,
        ProviderConfig::Ollama { .. } | ProviderConfig::OpenAiCompatible { .. } => &[],
    };
    COMMON_NON_CHAT.iter().chain(extra).copied().collect()
}

/// Whether the agent can chat with `model` of `provider`: rig reports no
/// non-chat kind and no missing tool calls for it, and its id has none of
/// the provider's [`non_chat_words`].
pub fn chats(provider: &ProviderConfig, model: &ModelInfo) -> bool {
    let kind = model.r#type.as_deref().map(str::to_lowercase);
    if kind.is_some_and(|kind| NON_CHAT_KINDS.contains(&kind.as_str())) {
        return false;
    }
    if model.supports_tool_calls == Some(false) {
        return false;
    }
    let parts = id_parts(&model.id);
    !non_chat_words(provider)
        .iter()
        .any(|word| contains_parts(&parts, &id_parts(word)))
}

/// The parts of a model id, lowercased, split at `-`, `_`, `.`, `/`, `:`
/// and spaces.
fn id_parts(id: &str) -> Vec<String> {
    id.split(['-', '_', '.', '/', ':', ' '])
        .filter(|part| !part.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Whether `needle` occurs in `parts` as consecutive parts.
fn contains_parts(parts: &[String], needle: &[String]) -> bool {
    !needle.is_empty() && parts.windows(needle.len()).any(|window| window == needle)
}

/// Whether the model picker's search `query` finds `model`: its name or its
/// id contains the query, ignoring case. An empty (or blank) query finds
/// every model.
pub fn model_matches(model: &granit_types::ModelInfo, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || model.id.to_lowercase().contains(&query)
        || model
            .name
            .as_deref()
            .is_some_and(|name| name.to_lowercase().contains(&query))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(kind: &str) -> ProviderConfig {
        let api_key = granit_types::Secret::from("key".to_string());
        match kind {
            "ollama" => ProviderConfig::Ollama { base_url: None },
            "anthropic" => ProviderConfig::Anthropic { api_key },
            "openai" => ProviderConfig::OpenAi { api_key },
            "gemini" => ProviderConfig::Gemini { api_key },
            "mistral" => ProviderConfig::Mistral { api_key },
            "openrouter" => ProviderConfig::OpenRouter { api_key },
            _ => ProviderConfig::OpenAiCompatible {
                api_key,
                base_url: "http://localhost".into(),
            },
        }
    }

    /// The ids of `ids` that `kind`'s filter keeps.
    fn kept<'a>(kind: &str, ids: &[&'a str]) -> Vec<&'a str> {
        let provider = provider(kind);
        ids.iter()
            .copied()
            .filter(|id| chats(&provider, &ModelInfo::from_id(*id)))
            .collect()
    }

    #[test]
    fn openai_keeps_its_chat_models_only() {
        let ids = [
            "gpt-6.2-sol",
            "gpt-4o-mini",
            "o3",
            "chatgpt-4o-latest",
            "text-embedding-3-small",
            "tts-1-hd",
            "gpt-4o-mini-tts",
            "whisper-1",
            "gpt-4o-transcribe",
            "dall-e-3",
            "gpt-image-1",
            "omni-moderation-latest",
            "gpt-4o-realtime-preview",
            "gpt-4o-audio-preview",
            "davinci-002",
            "babbage-002",
            "sora-2",
        ];
        assert_eq!(
            kept("openai", &ids),
            ["gpt-6.2-sol", "gpt-4o-mini", "o3", "chatgpt-4o-latest"]
        );
    }

    #[test]
    fn gemini_keeps_its_chat_models_only() {
        let ids = [
            "gemini-4-hydrogen",
            "gemini-2.5-flash",
            "gemma-3-27b-it",
            "gemini-embedding-001",
            "text-embedding-004",
            "embedding-001",
            "gemini-2.5-flash-preview-tts",
            "gemini-2.5-flash-image",
            "imagen-4.0-generate-001",
            "veo-3.0-generate-001",
            "lyria-realtime-exp",
            "aqa",
            "gemini-2.0-flash-live-001",
            "gemini-2.5-flash-native-audio-latest",
        ];
        assert_eq!(
            kept("gemini", &ids),
            ["gemini-4-hydrogen", "gemini-2.5-flash", "gemma-3-27b-it"]
        );
    }

    #[test]
    fn mistral_ollama_and_compatible_drop_embeddings_and_speech() {
        assert_eq!(
            kept(
                "mistral",
                &[
                    "mistral-small-latest",
                    "codestral-latest",
                    "mistral-embed",
                    "codestral-embed",
                    "mistral-moderation-latest",
                    "mistral-ocr-latest",
                    "voxtral-mini-transcribe",
                ]
            ),
            ["mistral-small-latest", "codestral-latest"]
        );
        assert_eq!(
            kept(
                "ollama",
                &["qwen3.5:9b", "nomic-embed-text:latest", "mxbai-embed-large"]
            ),
            ["qwen3.5:9b"]
        );
        assert_eq!(
            kept(
                "compatible",
                &["llama-3.3-70b-versatile", "whisper-large-v3", "playai-tts"]
            ),
            ["llama-3.3-70b-versatile"]
        );
    }

    /// Words match whole parts of the id, so a model that only contains
    /// one inside a longer word stays.
    #[test]
    fn a_word_inside_a_longer_part_does_not_drop_a_model() {
        assert_eq!(
            kept("gemini", &["gemini-olive-pro", "deliver-1"]),
            ["gemini-olive-pro", "deliver-1"]
        );
        assert_eq!(
            kept("openai", &["gpt-imagery-chat", "audiophile-1"]),
            ["gpt-imagery-chat", "audiophile-1"]
        );
        // Provider-specific words only apply to their provider.
        assert_eq!(
            kept("openrouter", &["vendor/live-chat"]),
            ["vendor/live-chat"]
        );
    }

    #[test]
    fn anthropic_keeps_everything_it_lists() {
        assert_eq!(
            kept("anthropic", &["claude-sonnet-5.5", "claude-embed-test"]),
            ["claude-sonnet-5.5", "claude-embed-test"]
        );
    }

    /// OpenRouter lists only models that answer in text, some of which also
    /// make images: no name filter hides them.
    #[test]
    fn openrouter_keeps_everything_it_lists() {
        let ids = [
            "anthropic/claude-sonnet-5.5",
            "openai/gpt-5-image",
            "openai/gpt-5-image-mini",
            "google/gemini-2.5-flash-image-preview",
            "google/gemini-3-pro-image-preview",
        ];
        assert_eq!(kept("openrouter", &ids), ids);
    }

    /// What rig reports for a model comes first: a non-chat kind or tool
    /// calls reported as unsupported leave it out, whatever its name.
    #[test]
    fn what_rig_reports_leaves_a_model_out() {
        let provider = provider("openrouter");
        let mut embedding = ModelInfo::from_id("vendor/plain-name");
        embedding.r#type = Some("Embedding".into());
        assert!(!chats(&provider, &embedding));

        let mut no_tools = ModelInfo::from_id("vendor/plain-name");
        no_tools.supports_tool_calls = Some(false);
        assert!(!chats(&provider, &no_tools));

        let mut chat = ModelInfo::from_id("vendor/plain-name");
        chat.r#type = Some("chat".into());
        chat.supports_tool_calls = Some(true);
        assert!(chats(&provider, &chat));
        // Mistral reports `base` or `fine-tuned`, which are chat models.
        let mut base = ModelInfo::from_id("mistral-large-latest");
        base.r#type = Some("base".into());
        assert!(chats(&super::tests::provider("mistral"), &base));
    }

    #[test]
    fn the_search_matches_name_and_id_ignoring_case() {
        let model = granit_types::ModelInfo {
            id: "anthropic/claude-sonnet-5.5".into(),
            name: Some("Anthropic: Claude Sonnet 5.5".into()),
        };
        for query in [
            "",
            "  ",
            "sonnet",
            "SONNET",
            "anthropic/",
            "claude-son",
            "c: cl",
        ] {
            assert!(model_matches(&model, query), "{query:?}");
        }
        for query in ["haiku", "gpt", "sonnet 6"] {
            assert!(!model_matches(&model, query), "{query:?}");
        }
        let unnamed = granit_types::ModelInfo {
            id: "qwen3.5:9b".into(),
            name: None,
        };
        assert!(model_matches(&unnamed, "Qwen3"));
        assert!(!model_matches(&unnamed, "llama"));
    }
}
