#[derive(Debug, thiserror::Error, serde::Serialize)]
pub enum AgentError {
    #[error("Failed to build agent: {0}")]
    Build(String),
    #[error("Streaming error: {0}")]
    Stream(String),
    #[error("Streaming timed out: no response for {0} seconds")]
    StreamTimeout(u64),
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
}

/// Building a provider client cannot fail since rig 0.43, so the only
/// provider error outside a stream is a failed model listing.
impl From<rig_core::error::ProviderError> for AgentError {
    fn from(e: rig_core::error::ProviderError) -> Self {
        Self::ModelListing(e.to_string())
    }
}
