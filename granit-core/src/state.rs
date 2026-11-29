use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use parking_lot::{Mutex, MutexGuard};

use crate::agent::vectordb::CaveVectorIndex;
use crate::agent::{Agent, AgentError, Message};
use crate::backup::OperationGuard;
use crate::cave::{Cave, CaveError, PendingEdits, SharedPendingEdits};
use granit_types::AppConfig;

/// Shared handle to the currently open cave, used by `CoreState` and agent tools.
pub type SharedCave = Arc<Mutex<Option<Cave>>>;

/// Lock a `SharedCave`, ensure it is scanned, and run a closure on it.
///
/// This is the single implementation used by both `CoreState::with_cave`
/// and the agent tool helpers.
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
        }
    }

    /// The agent's staged, unreviewed note edits of the open cave. Read
    /// what you need and drop the guard: never call into the cave while
    /// holding it (the cave's own operations take this lock under theirs).
    pub fn pending_edits(&self) -> MutexGuard<'_, PendingEdits> {
        self.pending_edits.lock()
    }

    pub fn lock_config(&self) -> MutexGuard<'_, AppConfig> {
        self.config.lock()
    }

    pub fn lock_cave(&self) -> MutexGuard<'_, Option<Cave>> {
        self.cave.lock()
    }

    pub fn shared_cave(&self) -> SharedCave {
        self.cave.clone()
    }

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

    pub fn ensure_agent(&self) -> Result<(), AgentError> {
        if self.lock_agent().is_some() {
            return Ok(());
        }
        let agent_config = self.lock_config().agent.clone();
        let vector_index = self.vector_index();
        let agent = Agent::from_config(&agent_config, self.cave.clone(), vector_index)?;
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
