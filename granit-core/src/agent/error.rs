#[derive(Debug, thiserror::Error, serde::Serialize)]
pub enum AgentError {
    #[error("Streaming error: {0}")]
    Stream(String),
    #[error("Streaming timed out: no response for {0} seconds")]
    StreamTimeout(u64),
    /// The provider refused the request because the conversation no longer
    /// fits the model's context window (rig's `is_context_overflow`). The
    /// provider's own message is kept for the log, not shown.
    #[error(
        "This conversation is too long for the model's context. Start a new conversation to go on."
    )]
    ContextOverflow(String),
    #[error("Agent not initialized — open a cave first")]
    NotInitialized,
    #[error("No providers configured")]
    NoProviders,
    #[error("Selected provider index {0} is out of range")]
    ProviderIndexOutOfRange(usize),
    #[error("Failed to list models: {0}")]
    ModelListing(String),
    #[error("Embedding error: {0}")]
    Embedding(String),
    #[error("Task error: {0}")]
    Task(String),
    /// The agent config does not validate.
    #[error("Failed to build agent: {0}")]
    Config(#[from] granit_types::ConfigError),
}

/// Building a provider client cannot fail since rig 0.43, so the only
/// provider error outside a stream is a failed model listing.
impl From<rig_core::error::ProviderError> for AgentError {
    fn from(e: rig_core::error::ProviderError) -> Self {
        Self::ModelListing(e.to_string())
    }
}

/// A failed run: [`AgentError::ContextOverflow`] when the provider said the
/// request does not fit the model's context window, else
/// [`AgentError::Stream`] with rig's message.
impl From<rig_agent::run::PromptError> for AgentError {
    fn from(e: rig_agent::run::PromptError) -> Self {
        use rig_agent::run::PromptError;
        let overflow = match &e {
            PromptError::Provider(error) => error.report().is_context_overflow(),
            PromptError::Report(report) => report.is_context_overflow(),
            _ => false,
        };
        if overflow {
            Self::ContextOverflow(e.to_string())
        } else {
            Self::Stream(e.to_string())
        }
    }
}
