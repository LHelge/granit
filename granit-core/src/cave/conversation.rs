//! The chat's current conversation, saved in the cave so it is still there
//! when the cave opens again: `.granit/conversation.json`.
//!
//! One conversation per cave. The file holds a format version
//! ([`CONVERSATION_VERSION`]), what it was held with (the selected
//! provider's type, the model and the mode: [`HeldWith`]), the transcript
//! as the chat showed it (self-contained Markdown, the model's thoughts
//! included as fenced blocks), the agent's history in whole turns (rig
//! `Message`s exactly as serde writes them, since signed reasoning must be
//! replayed unmodified) and the usage totals of the context meter.
//!
//! The functions take the cave's root rather than a [`Cave`], so a host can
//! write the file off its UI thread without holding the cave's lock. A file
//! that cannot be read back (it does not parse, has another version, or
//! holds messages rig no longer accepts) is removed with a log line and
//! reads as no conversation: opening a cave never fails because of it.

use std::path::{Path, PathBuf};

use granit_types::{AgentConfig, AgentMode};
use serde::{Deserialize, Serialize};

use super::Cave;
use crate::agent::{ConversationUsage, Message};

/// The file's name inside `.granit/`.
pub const CONVERSATION_FILE: &str = "conversation.json";

/// The format version this build writes and reads.
pub const CONVERSATION_VERSION: u32 = 1;

/// The largest file written: past it, the oldest turns of the history are
/// left out (never the transcript) until it fits.
pub const MAX_CONVERSATION_BYTES: usize = 2 * 1024 * 1024;

/// What went wrong writing or removing the file.
#[derive(Debug, thiserror::Error)]
pub enum ConversationError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Could not serialize the conversation: {0}")]
    Json(#[from] serde_json::Error),
}

/// The agent a conversation was held with; it is restored only into the
/// same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldWith {
    /// The selected provider's type ([`granit_types::ProviderConfig::provider_type`]).
    pub provider: String,
    /// The model the agent used: the selected one, else the provider's
    /// default.
    pub model: String,
    pub mode: AgentMode,
}

impl HeldWith {
    /// What `config` holds a conversation with; `None` without a selected
    /// provider.
    pub fn of(config: &AgentConfig) -> Option<Self> {
        let entry = config.providers.get(config.selected_provider)?;
        let model = config
            .selected_model
            .clone()
            .unwrap_or_else(|| entry.provider.default_model().to_string());
        Some(Self {
            provider: entry.provider.provider_type().to_string(),
            model,
            mode: config.mode,
        })
    }
}

/// A saved conversation, as `.granit/conversation.json` holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedConversation {
    /// [`CONVERSATION_VERSION`] when written.
    pub version: u32,
    pub held_with: HeldWith,
    /// The chat's transcript, the Markdown document it shows.
    pub transcript: String,
    /// The agent's history, oldest turn first, each turn the messages one
    /// run committed.
    pub history: Vec<Vec<Message>>,
    /// The context meter's totals.
    pub usage: ConversationUsage,
}

impl SavedConversation {
    /// A conversation of the current format.
    pub fn new(
        held_with: HeldWith,
        transcript: String,
        history: Vec<Vec<Message>>,
        usage: ConversationUsage,
    ) -> Self {
        Self {
            version: CONVERSATION_VERSION,
            held_with,
            transcript,
            history,
            usage,
        }
    }

    /// Whether it may be restored with `config`: the same provider type,
    /// model and mode as it was held with.
    pub fn fits(&self, config: &AgentConfig) -> bool {
        HeldWith::of(config).as_ref() == Some(&self.held_with)
    }

    /// The file's bytes: the oldest turns of the history are left out while
    /// it is larger than `limit` (the transcript always stays whole).
    fn to_json(&self, limit: usize) -> Result<Vec<u8>, serde_json::Error> {
        let mut json = serde_json::to_vec(self)?;
        if json.len() <= limit {
            return Ok(json);
        }
        let mut trimmed = self.clone();
        while json.len() > limit && !trimmed.history.is_empty() {
            trimmed.history.remove(0);
            json = serde_json::to_vec(&trimmed)?;
        }
        Ok(json)
    }
}

/// Where the conversation of the cave at `cave_root` is saved.
pub fn conversation_path(cave_root: &Path) -> PathBuf {
    cave_root.join(".granit").join(CONVERSATION_FILE)
}

impl Cave {
    /// Where this cave's conversation is saved.
    pub fn conversation_path(&self) -> PathBuf {
        conversation_path(self.path())
    }
}

/// Save `conversation` for the cave at `cave_root`, atomically. Past
/// [`MAX_CONVERSATION_BYTES`] the oldest turns of its history are left out.
/// The cave's `.granit/` must exist: it is never created here.
pub fn save_conversation(
    cave_root: &Path,
    conversation: &SavedConversation,
) -> Result<(), ConversationError> {
    save_within(cave_root, conversation, MAX_CONVERSATION_BYTES)
}

fn save_within(
    cave_root: &Path,
    conversation: &SavedConversation,
    limit: usize,
) -> Result<(), ConversationError> {
    let path = conversation_path(cave_root);
    // An open cave has its `.granit/`; one that is gone (moved aside by an
    // in-place restore) must not get a new one from a late write.
    let dir = cave_root.join(".granit");
    if !dir.is_dir() {
        return Err(ConversationError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("{} does not exist", dir.display()),
        )));
    }
    let json = conversation.to_json(limit)?;
    super::write_atomic(&path, json)?;
    Ok(())
}

/// Remove the saved conversation of the cave at `cave_root`; none saved is
/// no error.
pub fn delete_conversation(cave_root: &Path) -> Result<(), ConversationError> {
    match std::fs::remove_file(conversation_path(cave_root)) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
        _ => Ok(()),
    }
}

/// The saved conversation of the cave at `cave_root`, `None` when there is
/// none. A file that cannot be read back is removed, with a log line.
pub fn load_conversation(cave_root: &Path) -> Option<SavedConversation> {
    let path = conversation_path(cave_root);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            log::warn!("Could not read {}: {err}", path.display());
            return None;
        }
    };
    match parse(&bytes) {
        Ok(conversation) => Some(conversation),
        Err(reason) => {
            log::warn!(
                "Ignoring the saved conversation {}: {reason}; removing it",
                path.display()
            );
            if let Err(err) = std::fs::remove_file(&path) {
                log::warn!("Could not remove {}: {err}", path.display());
            }
            None
        }
    }
}

/// Why a saved file cannot be read back; only logged.
#[derive(Debug, thiserror::Error)]
enum ParseError {
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error("format version {0}, not {CONVERSATION_VERSION}")]
    Version(u32),
}

/// Parse the file's bytes, checking the version before the rest.
fn parse(bytes: &[u8]) -> Result<SavedConversation, ParseError> {
    #[derive(Deserialize)]
    struct Version {
        version: u32,
    }
    let version = serde_json::from_slice::<Version>(bytes)?.version;
    if version != CONVERSATION_VERSION {
        return Err(ParseError::Version(version));
    }
    Ok(serde_json::from_slice(bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::TokenCounts;
    use granit_types::{ProviderConfig, ProviderEntry};

    fn config(model: Option<&str>, mode: AgentMode) -> AgentConfig {
        AgentConfig {
            selected_model: model.map(str::to_string),
            mode,
            ..AgentConfig::default()
        }
    }

    fn conversation() -> SavedConversation {
        SavedConversation::new(
            HeldWith::of(&config(Some("m1"), AgentMode::Agent)).unwrap(),
            "> [!user]\n> Hi\n\n```granit-thought 2\nHm.\n```\n\nHello.".into(),
            vec![
                vec![Message::user("Hi"), Message::assistant("Hello.")],
                vec![Message::user("More"), Message::assistant("Sure.")],
            ],
            ConversationUsage {
                tokens: TokenCounts {
                    input: Some(120),
                    ..TokenCounts::default()
                },
                context: Some(80),
                turns: 2,
                ..ConversationUsage::default()
            },
        )
    }

    #[test]
    fn a_saved_conversation_reads_back_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_conversation(dir.path()), None);
        let saved = conversation();
        // A cave without `.granit/` (one moved aside) does not get one.
        assert!(save_conversation(dir.path(), &saved).is_err());
        assert!(!dir.path().join(".granit").exists());

        std::fs::create_dir(dir.path().join(".granit")).unwrap();
        save_conversation(dir.path(), &saved).unwrap();
        assert!(dir.path().join(".granit/conversation.json").is_file());
        assert_eq!(load_conversation(dir.path()), Some(saved));

        delete_conversation(dir.path()).unwrap();
        assert_eq!(load_conversation(dir.path()), None);
        delete_conversation(dir.path()).unwrap();
    }

    #[test]
    fn it_fits_only_the_provider_type_model_and_mode_it_was_held_with() {
        let saved = conversation();
        assert!(saved.fits(&config(Some("m1"), AgentMode::Agent)));
        assert!(!saved.fits(&config(Some("m2"), AgentMode::Agent)));
        assert!(!saved.fits(&config(Some("m1"), AgentMode::Ask)));
        let mut other = config(Some("m1"), AgentMode::Agent);
        other.providers = vec![ProviderEntry {
            name: None,
            provider: ProviderConfig::Anthropic {
                api_key: granit_types::Secret::default(),
            },
        }];
        assert!(!saved.fits(&other));
        other.providers.clear();
        assert!(!saved.fits(&other), "no provider fits nothing");
    }

    #[test]
    fn an_unreadable_file_is_ignored_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = conversation_path(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let other_version = serde_json::to_string(&SavedConversation {
            version: CONVERSATION_VERSION + 1,
            ..conversation()
        })
        .unwrap();
        let bad_message =
            serde_json::to_string(&conversation())
                .unwrap()
                .replacen("\"user\"", "\"nobody\"", 1);
        for contents in ["{ not json", other_version.as_str(), bad_message.as_str()] {
            std::fs::write(&path, contents).unwrap();
            assert_eq!(load_conversation(dir.path()), None, "{contents}");
            assert!(!path.exists(), "removed: {contents}");
        }
    }

    #[test]
    fn another_format_version_is_refused_before_the_rest_is_parsed() {
        let other = CONVERSATION_VERSION + 1;
        let bytes = format!(r#"{{"version": {other}, "transcript": 3}}"#);
        let err = parse(bytes.as_bytes()).unwrap_err();
        assert!(
            matches!(err, ParseError::Version(v) if v == other),
            "{err:?}"
        );
        assert!(matches!(parse(b"{ not json"), Err(ParseError::Json(_))));
    }

    #[test]
    fn a_file_too_large_leaves_out_the_oldest_turns() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".granit")).unwrap();
        let mut saved = conversation();
        saved.history = (0..10)
            .map(|turn| vec![Message::user(format!("{turn} {}", "x".repeat(1000)))])
            .collect();
        let whole = serde_json::to_vec(&saved).unwrap().len();
        save_within(dir.path(), &saved, whole - 1500).unwrap();
        let loaded = load_conversation(dir.path()).unwrap();
        assert_eq!(loaded.history, saved.history[2..].to_vec());
        assert_eq!(loaded.transcript, saved.transcript, "the transcript stays");

        // Even without any history left, the transcript is written.
        save_within(dir.path(), &saved, 10).unwrap();
        let loaded = load_conversation(dir.path()).unwrap();
        assert!(loaded.history.is_empty());
        assert_eq!(loaded.transcript, saved.transcript);
    }
}
