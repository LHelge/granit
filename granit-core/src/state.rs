//! [`CoreState`], the state a host keeps for the open cave, and
//! [`with_shared_cave`], the one way into a [`SharedCave`].
//!
//! Each part of the state sits behind its own mutex, so that a caller locks
//! only what it needs: the config, the cave, the agent (with the restored
//! history waiting for it), the RAG index, the agent's staged edits and the
//! probed reasoning facts. A caller takes one lock, reads or changes what it
//! needs and drops the guard; the config, cave and agent locks are never
//! held together.
//!
//! **Lock order**, where two locks are held at once: the cave, then the
//! staged edits (the installed cave shares the core's [`SharedPendingEdits`]),
//! never the reverse; the agent, then the restored history. No lock is held
//! across an `.await`.
//!
//! The reasons behind this layout are in `architecture/core.md`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use parking_lot::{Mutex, MutexGuard};

use crate::agent::reasoning::{self, ModelReasoning};
use crate::agent::vectordb::CaveVectorIndex;
use crate::agent::{Agent, AgentError, Message};
use crate::backup::OperationGuard;
use crate::cave::{Cave, CaveError, PendingEdits, SharedPendingEdits};
use granit_types::{AppConfig, ProviderConfig};

/// Shared handle to the currently open cave, used by `CoreState` and agent tools.
pub type SharedCave = Arc<Mutex<Option<Cave>>>;

/// Lock a `SharedCave`, ensure it is scanned, and run a closure on it.
///
/// This is the single implementation used by both `CoreState::with_cave`
/// and the agent tool helpers. It is free rather than a method because
/// [`SharedCave`] is a type alias of a foreign type, which can have no
/// inherent methods, and the agent's tools hold the handle without a
/// `CoreState`.
pub fn with_shared_cave<F, T>(cave: &SharedCave, f: F) -> Result<T, CaveError>
where
    F: FnOnce(&mut Cave) -> Result<T, CaveError>,
{
    let mut guard = cave.lock();
    let cave = guard.as_mut().ok_or(CaveError::NoCaveOpen)?;
    cave.ensure_scanned()?;
    f(cave)
}

/// The host-agnostic state of a running Granit app: the cave config, the open
/// cave (which also holds the active note), the lazily built agent with its
/// generation counter, and the RAG vector index — each behind its own mutex —
/// plus the guard that keeps backups and restores from overlapping.
///
/// A UI host keeps one of these for the app's lifetime and adds its own
/// window, event and plugin state around it.
pub struct CoreState {
    config: Mutex<AppConfig>,
    cave: SharedCave,
    agent: Mutex<Option<Agent>>,
    agent_generation: AtomicU64,
    /// A saved conversation's history, waiting for the agent to be built
    /// ([`Self::restore_history`]). Lock order: `agent`, then this.
    restored_history: Mutex<Option<Vec<Vec<Message>>>>,
    vector_index: Mutex<Option<CaveVectorIndex>>,
    /// The agent's staged note edits, shared with the installed cave.
    pending_edits: SharedPendingEdits,
    /// Held by the running backup or restore (`backup_guard`).
    pub(crate) backup_guard: OperationGuard,
    /// What Ollama daemons said of their models' reasoning, by
    /// [`reasoning::probe_key`].
    probed_reasoning: Mutex<HashMap<String, ModelReasoning>>,
}

impl CoreState {
    pub fn new(config: AppConfig) -> Self {
        Self {
            config: Mutex::new(config),
            cave: Arc::new(Mutex::new(None)),
            agent: Mutex::new(None),
            agent_generation: AtomicU64::new(0),
            restored_history: Mutex::new(None),
            vector_index: Mutex::new(None),
            pending_edits: SharedPendingEdits::default(),
            backup_guard: OperationGuard::default(),
            probed_reasoning: Mutex::new(HashMap::new()),
        }
    }

    /// The selected provider and the model in use (the selected one, else
    /// the provider's default), if there is a selected provider.
    pub fn selected_model(&self) -> Option<(ProviderConfig, String)> {
        let config = self.lock_config();
        let (provider, model) = config.agent.selected_model()?;
        Some((provider.clone(), model.to_string()))
    }

    /// What is known of the reasoning of the model in use: the efforts the
    /// chat's picker offers ([`ModelReasoning::choices`]) and the one the
    /// stored setting comes to on it ([`ModelReasoning::effective`]).
    /// Builds the model's client to read rig's catalog, so a host keeps
    /// the answer rather than asking on every frame.
    pub fn model_reasoning(&self) -> ModelReasoning {
        match self.selected_model() {
            Some((provider, model)) => {
                let probed = self.probed_for(&provider, &model);
                ModelReasoning::of(&provider, &model, probed.as_ref())
            }
            None => ModelReasoning::Unknown,
        }
    }

    /// Whether the Ollama daemon must still be asked about the model in
    /// use ([`ModelReasoning::probe`]): it is one the catalog does not
    /// describe, and nothing is recorded for it.
    pub fn needs_reasoning_probe(&self) -> Option<(ProviderConfig, String)> {
        let (provider, model) = self.selected_model()?;
        let key = reasoning::probe_key(&provider, &model)?;
        (!self.probed_reasoning.lock().contains_key(&key)).then_some((provider, model))
    }

    /// Record what the daemon said of `model` of `provider`. When it is the
    /// model in use and the facts changed, the agent is rebuilt with them on
    /// the same conversation ([`Self::refresh_agent`]).
    pub fn record_reasoning_probe(
        &self,
        provider: &ProviderConfig,
        model: &str,
        facts: ModelReasoning,
    ) {
        let Some(key) = reasoning::probe_key(provider, model) else {
            return;
        };
        let changed = self.probed_reasoning.lock().insert(key, facts.clone()) != Some(facts);
        let in_use = self
            .selected_model()
            .is_some_and(|(selected, name)| selected == *provider && name == model);
        if changed && in_use {
            self.refresh_agent();
        }
    }

    fn probed_for(&self, provider: &ProviderConfig, model: &str) -> Option<ModelReasoning> {
        let key = reasoning::probe_key(provider, model)?;
        self.probed_reasoning.lock().get(&key).cloned()
    }

    /// The agent's staged, unreviewed note edits of the open cave. Read
    /// what you need and drop the guard: never call into the cave while
    /// holding it (the cave's own operations take this lock under theirs).
    pub fn pending_edits(&self) -> MutexGuard<'_, PendingEdits> {
        self.pending_edits.lock()
    }

    /// The config. Lock order: the config, the cave and the agent are
    /// never held together; take one, read or change what you need and
    /// drop the guard before taking another (or calling a method that
    /// takes one). Never hold it across an await.
    pub fn lock_config(&self) -> MutexGuard<'_, AppConfig> {
        self.config.lock()
    }

    /// The open cave, unscanned perhaps: prefer [`Self::with_cave`]. Same
    /// lock order as [`Self::lock_config`]; under it, only the pending
    /// edits may be taken (cave, then pending edits, never the reverse).
    pub fn lock_cave(&self) -> MutexGuard<'_, Option<Cave>> {
        self.cave.lock()
    }

    pub fn shared_cave(&self) -> SharedCave {
        self.cave.clone()
    }

    /// The built agent, if any. Same lock order as [`Self::lock_config`];
    /// under it, only the restored history waiting for the agent is taken
    /// (agent, then restored history).
    pub fn lock_agent(&self) -> MutexGuard<'_, Option<Agent>> {
        self.agent.lock()
    }

    pub fn active_cave_path(&self) -> Option<std::path::PathBuf> {
        self.lock_cave().as_ref().map(|c| c.path().to_path_buf())
    }

    /// Replace the open cave (`None` closes it). The staged edits belong to
    /// the old cave and are dropped; a new cave shares the core's staging
    /// area.
    pub fn set_cave(&self, cave: Option<Cave>) {
        let mut guard = self.lock_cave();
        *guard = cave.map(|mut cave| {
            cave.attach_pending_edits(self.pending_edits.clone());
            cave
        });
        self.pending_edits.lock().clear();
    }

    /// Replace the RAG index (`None` drops it). The index it replaces has
    /// its rebuild cancelled, so it stops embedding and never writes over
    /// the new index's cache file.
    pub fn set_vector_index(&self, index: Option<CaveVectorIndex>) {
        let old = {
            let mut guard = self.vector_index.lock();
            std::mem::replace(&mut *guard, index)
        };
        // Abort any in-flight rebuild on the superseded index so it stops
        // embedding and never overwrites the new index's cache file.
        if let Some(old) = old {
            old.cancel();
        }
    }

    pub fn vector_index(&self) -> Option<CaveVectorIndex> {
        self.vector_index.lock().clone()
    }

    /// Drop the agent, its history and a restored history that waits for
    /// it, and bump the generation: the conversation starts over (a config,
    /// provider, model, mode, skill or cave change).
    pub fn reset_agent(&self) {
        self.agent_generation.fetch_add(1, Ordering::Relaxed);
        *self.lock_agent() = None;
        *self.restored_history.lock() = None;
    }

    /// Drop the built agent so the next [`Self::ensure_agent`] builds it
    /// again (with the vector index that just arrived), keeping the
    /// conversation: its history waits for the new agent as a restored one
    /// would (a waiting one stays), and the generation is unchanged, so a
    /// reply streaming meanwhile is still recorded ([`Self::record_turn`]).
    pub fn refresh_agent(&self) {
        let mut agent = self.lock_agent();
        if let Some(old) = agent.take() {
            *self.restored_history.lock() = Some(old.history_turns());
        }
    }

    /// Record a finished or stopped turn of this generation's conversation:
    /// in the agent when it is built, else after the history waiting for it
    /// (the agent was refreshed while the reply streamed), so the next agent
    /// holds it. An empty turn records nothing.
    pub fn record_turn(&self, messages: Vec<Message>) {
        if messages.is_empty() {
            return;
        }
        let mut agent = self.lock_agent();
        match agent.as_mut() {
            Some(agent) => agent.record_turn(messages),
            None => self
                .restored_history
                .lock()
                .get_or_insert_with(Vec::new)
                .push(messages),
        }
    }

    pub fn agent_generation(&self) -> u64 {
        self.agent_generation.load(Ordering::Relaxed)
    }

    /// Build the agent from the current config, the vector index as it is
    /// now and the recorded reasoning probe, unless one is built; a restored
    /// history waiting for it goes into it. Fails when the agent config
    /// does not validate or the model's client cannot be built, leaving no
    /// agent.
    pub fn ensure_agent(&self) -> Result<(), AgentError> {
        if self.lock_agent().is_some() {
            return Ok(());
        }
        let agent_config = self.lock_config().agent.clone();
        let vector_index = self.vector_index();
        let probed = self
            .selected_model()
            .and_then(|(provider, model)| self.probed_for(&provider, &model));
        let agent = Agent::from_config_probed(
            &agent_config,
            self.cave.clone(),
            vector_index,
            probed.as_ref(),
        )?;
        self.install_agent(agent);
        Ok(())
    }

    /// Install `agent` as the core's agent (what [`Self::ensure_agent`]
    /// does with the one it builds; a host or test may bring its own),
    /// filling its history with a restored one that waits.
    pub fn install_agent(&self, mut agent: Agent) {
        let mut slot = self.lock_agent();
        if let Some(turns) = self.restored_history.lock().take() {
            agent.load_history(turns);
        }
        *slot = Some(agent);
    }

    /// Give the agent of this generation the history `turns` of a saved
    /// conversation: at once when it is built, else once
    /// [`Self::ensure_agent`] builds it. A reset drops it.
    pub fn restore_history(&self, turns: Vec<Vec<Message>>) {
        let mut agent = self.lock_agent();
        match agent.as_mut() {
            Some(agent) => agent.load_history(turns),
            None => *self.restored_history.lock() = Some(turns),
        }
    }

    /// The agent's history in turns, oldest first, or the restored one
    /// waiting for the agent to be built: what a saved conversation keeps.
    pub fn history_turns(&self) -> Vec<Vec<Message>> {
        let agent = self.lock_agent();
        match agent.as_ref() {
            Some(agent) => agent.history_turns(),
            None => self.restored_history.lock().clone().unwrap_or_default(),
        }
    }

    /// Forget the conversation: the agent's history and a restored one
    /// waiting for it ("New conversation").
    pub fn clear_history(&self) {
        let mut agent = self.lock_agent();
        if let Some(agent) = agent.as_mut() {
            agent.clear_history();
        }
        *self.restored_history.lock() = None;
    }

    pub fn with_cave<F, T>(&self, f: F) -> Result<T, CaveError>
    where
        F: FnOnce(&mut Cave) -> Result<T, CaveError>,
    {
        with_shared_cave(&self.cave, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turns() -> Vec<Vec<Message>> {
        vec![vec![Message::user("Hi"), Message::assistant("Hello.")]]
    }

    #[tokio::test]
    async fn a_restored_history_fills_the_agent_once_it_is_built() {
        let core = CoreState::new(AppConfig::default());
        core.restore_history(turns());
        assert_eq!(core.history_turns(), turns(), "waiting for the agent");

        core.ensure_agent().unwrap();
        let history = core.lock_agent().as_ref().unwrap().history_turns();
        assert_eq!(history, turns(), "the built agent holds it");
        assert_eq!(core.history_turns(), turns());

        // Into a built agent it goes at once.
        core.restore_history(Vec::new());
        assert!(core.history_turns().is_empty());
        core.restore_history(turns());
        core.clear_history();
        assert!(core.history_turns().is_empty());
    }

    fn more() -> Vec<Message> {
        vec![Message::user("More"), Message::assistant("Sure.")]
    }

    #[tokio::test]
    async fn a_refresh_keeps_a_built_agents_history_and_the_generation() {
        let core = CoreState::new(AppConfig::default());
        core.ensure_agent().unwrap();
        core.record_turn(turns()[0].clone());
        let generation = core.agent_generation();

        core.refresh_agent();
        assert!(core.lock_agent().is_none(), "rebuilt on the next message");
        assert_eq!(core.agent_generation(), generation);
        assert_eq!(core.history_turns(), turns(), "waiting for the new agent");

        // A reply that streamed across the refresh is still recorded.
        core.record_turn(more());
        core.ensure_agent().unwrap();
        let history = core.lock_agent().as_ref().unwrap().history_turns();
        assert_eq!(history, vec![turns()[0].clone(), more()]);
    }

    /// A core whose model in use is an Ollama model rig's catalog does not
    /// describe, served at `base_url`.
    fn unlisted_ollama(base_url: Option<String>) -> CoreState {
        let mut config = AppConfig::default();
        config.agent.providers[0].provider = ProviderConfig::Ollama { base_url };
        config.agent.selected_model = Some("my-model:7b".into());
        CoreState::new(config)
    }

    #[tokio::test]
    async fn a_daemons_answer_refreshes_the_agent_of_the_model_in_use_only() {
        // Nothing listens on port 9 of the loopback address.
        let core = unlisted_ollama(Some("http://127.0.0.1:9".into()));
        let (provider, model) = core.needs_reasoning_probe().expect("to be asked");
        assert_eq!(model, "my-model:7b");
        assert_eq!(core.model_reasoning(), ModelReasoning::Unknown);
        core.ensure_agent().unwrap();
        core.record_turn(turns()[0].clone());
        let generation = core.agent_generation();

        // No answer (no daemon): a host records nothing, so it is still to
        // be asked.
        assert_eq!(ModelReasoning::probe(&provider, &model).await, None);
        assert!(core.needs_reasoning_probe().is_some());

        // An answer about another model rebuilds nothing.
        core.record_reasoning_probe(&provider, "other:1b", ModelReasoning::OllamaThinking);
        assert!(core.lock_agent().is_some());
        assert!(core.needs_reasoning_probe().is_some());

        // An answer that changes the facts of the model in use: rebuilt on
        // the same conversation, and not asked again.
        core.record_reasoning_probe(&provider, &model, ModelReasoning::OllamaThinking);
        assert!(core.lock_agent().is_none(), "rebuilt on the next message");
        assert_eq!(core.agent_generation(), generation);
        assert_eq!(core.history_turns(), turns());
        assert_eq!(core.model_reasoning(), ModelReasoning::OllamaThinking);
        assert!(core.needs_reasoning_probe().is_none());

        // The same answer again rebuilds nothing.
        core.ensure_agent().unwrap();
        core.record_reasoning_probe(&provider, &model, ModelReasoning::OllamaThinking);
        assert!(core.lock_agent().is_some());
        assert_eq!(core.history_turns(), turns());
    }

    #[tokio::test]
    async fn the_rebuilt_agent_turns_thinking_on() {
        let (base, server) = crate::agent::reasoning::tests::serve_status_once(
            "400 Bad Request",
            r#"{"error":"stop here"}"#,
        );
        let core = unlisted_ollama(Some(base));
        let (provider, model) = core.selected_model().unwrap();
        core.record_reasoning_probe(&provider, &model, ModelReasoning::OllamaThinking);
        core.ensure_agent().unwrap();
        let (agent, history) = core.lock_agent().as_ref().unwrap().snapshot();
        // The request fails at the loopback server, which keeps its body.
        if let Ok(mut stream) = agent.stream_with_history("Hi", history).await {
            let _ = stream.collect_with(|_| {}, |_| {}).await;
        }
        let request = server.join().unwrap();
        let body = &request[request.find("\r\n\r\n").unwrap() + 4..];
        let body: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["think"], serde_json::json!(true), "{body}");
    }

    #[tokio::test]
    async fn a_refresh_keeps_a_waiting_restored_history() {
        let core = CoreState::new(AppConfig::default());
        core.restore_history(turns());
        core.refresh_agent();
        assert_eq!(core.history_turns(), turns());
        core.ensure_agent().unwrap();
        assert_eq!(core.lock_agent().as_ref().unwrap().history_turns(), turns());
    }

    #[tokio::test]
    async fn a_refresh_without_agent_or_history_changes_nothing() {
        let core = CoreState::new(AppConfig::default());
        let generation = core.agent_generation();
        core.refresh_agent();
        assert_eq!(core.agent_generation(), generation);
        assert!(core.history_turns().is_empty());
        core.ensure_agent().unwrap();
        assert!(core.history_turns().is_empty());
    }

    #[tokio::test]
    async fn a_reset_drops_a_restored_history() {
        let core = CoreState::new(AppConfig::default());
        core.restore_history(turns());
        core.reset_agent();
        assert!(core.history_turns().is_empty());
        core.ensure_agent().unwrap();
        assert!(core.history_turns().is_empty());

        core.reset_agent();
        core.restore_history(turns());
        core.clear_history();
        core.ensure_agent().unwrap();
        assert!(core.history_turns().is_empty(), "New conversation drops it");
    }
}
