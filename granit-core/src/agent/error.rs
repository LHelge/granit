//! [`AgentError`], why the agent could not be built, run or asked for its
//! models. Each variant keeps the typed error it comes from; the chat shows
//! the `Display` of it.

use rig_agent::run::PromptError;
use rig_core::error::ProviderError;

use super::vectordb::VectorIndexError;

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    /// A run failed for any reason but [`AgentError::ContextOverflow`]; the
    /// message is rig's. Boxed, since rig's error carries the run's history.
    #[error("Streaming error: {0}")]
    Stream(#[source] Box<PromptError>),
    #[error("Streaming timed out: no response for {0} seconds")]
    StreamTimeout(u64),
    /// The provider refused the request because the conversation no longer
    /// fits the model's context window (rig's `is_context_overflow`). The
    /// provider's own message, the source, is kept for the log, not shown.
    #[error(
        "This conversation is too long for the model's context. Start a new conversation to go on."
    )]
    ContextOverflow(#[source] Box<PromptError>),
    #[error("Agent not initialized — open a cave first")]
    NotInitialized,
    /// Building a provider client cannot fail since rig 0.43, so the only
    /// provider error outside a run is a failed model listing. Boxed, as
    /// rig's error is large.
    #[error("Failed to list models: {0}")]
    ModelListing(#[source] Box<ProviderError>),
    /// The semantic search index could not answer.
    #[error("Semantic search failed: {0}")]
    VectorIndex(#[from] VectorIndexError),
    /// The agent config does not validate.
    #[error("Failed to build agent: {0}")]
    Config(#[from] granit_types::ConfigError),
}

impl From<ProviderError> for AgentError {
    fn from(e: ProviderError) -> Self {
        Self::ModelListing(Box::new(e))
    }
}

/// A failed run: [`AgentError::ContextOverflow`] when the provider said the
/// request does not fit the model's context window, else
/// [`AgentError::Stream`].
impl From<PromptError> for AgentError {
    fn from(e: PromptError) -> Self {
        let overflow = match &e {
            PromptError::Provider(error) => error.report().is_context_overflow(),
            PromptError::Report(report) => report.is_context_overflow(),
            _ => false,
        };
        if overflow {
            Self::ContextOverflow(Box::new(e))
        } else {
            Self::Stream(Box::new(e))
        }
    }
}
