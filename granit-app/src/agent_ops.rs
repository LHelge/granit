//! Agent settings and prompts of the UI, on top of the core.
//!
//! Selecting the provider, model, mode and reasoning effort, listing
//! models, and the `/task` prompts: each selection changes the cave's
//! config and saves it to `.granit/config.yml`. A provider, model or mode
//! change resets the agent, so the next message builds a new one (with
//! empty history); an effort change rebuilds it on the same history.

use gpui::App;
use granit_core::cave::CaveError;
use granit_types::{AgentDocInfo, AgentMode, AppConfig, ProviderConfig, ReasoningEffort};

use crate::config_ops;
use crate::host::Host;

/// Why an agent pick could not be made.
#[derive(Debug, thiserror::Error)]
pub enum AgentOpsError {
    /// The picked provider's place in the list is past its end (the list
    /// changed under the picker).
    #[error("The provider picked is no longer in the settings; pick another one")]
    NoSuchProvider { index: usize },

    /// The config could not be saved.
    #[error(transparent)]
    Config(#[from] CaveError),
}

/// Change the config with `f` through the one config write path
/// ([`config_ops::update_config_quietly`]: settings edits still pending are
/// committed first, then the change is saved and the agent reset when its
/// config changed). The chat applies its own reset, so no `ConfigEvent` is
/// sent for the pick. `f` validates before it changes anything; on its
/// error nothing changes. `f` returns whether it changed anything: when
/// not, nothing is saved, the agent (and its history) is kept, and this
/// returns `Ok(false)`.
fn update_agent_config(
    cx: &mut App,
    f: impl FnOnce(&mut AppConfig) -> Result<bool, AgentOpsError>,
) -> Result<bool, AgentOpsError> {
    // Run `f` on a copy first, so a validation error or a no-op changes
    // nothing and commits nothing.
    let mut next = Host::core(cx).lock_config().clone();
    if !f(&mut next)? {
        return Ok(false);
    }
    Ok(config_ops::update_config_quietly(cx, |config| {
        *config = next
    })?)
}

/// Use the provider at `index`; its default model until one is picked.
/// Returns whether the selection changed.
pub fn select_provider(index: usize, cx: &mut App) -> Result<bool, AgentOpsError> {
    update_agent_config(cx, |config| {
        if index >= config.agent.providers.len() {
            return Err(AgentOpsError::NoSuchProvider { index });
        }
        if config.agent.selected_provider == index {
            return Ok(false);
        }
        config.agent.selected_provider = index;
        config.agent.selected_model = None;
        Ok(true)
    })
}

/// Use the model `id` of the selected provider. Returns whether the
/// selection changed.
pub fn select_model(id: String, cx: &mut App) -> Result<bool, AgentOpsError> {
    update_agent_config(cx, |config| {
        if config.agent.selected_model.as_deref() == Some(id.as_str()) {
            return Ok(false);
        }
        config.agent.selected_model = Some(id);
        Ok(true)
    })
}

/// Switch between Ask and Agent mode. Returns whether the mode changed.
pub fn select_mode(mode: AgentMode, cx: &mut App) -> Result<bool, AgentOpsError> {
    update_agent_config(cx, |config| {
        if config.agent.mode == mode {
            return Ok(false);
        }
        config.agent.mode = mode;
        Ok(true)
    })
}

/// Use the reasoning effort `effort`. Returns whether it changed. Unlike
/// the other picks this keeps the conversation: the core rebuilds the
/// agent on the same history (`CoreState::refresh_agent`), so a reply
/// streaming meanwhile goes on at the old effort and the next message
/// uses the new one.
pub fn select_reasoning(effort: ReasoningEffort, cx: &mut App) -> Result<bool, AgentOpsError> {
    update_agent_config(cx, |config| {
        if config.agent.reasoning == effort {
            return Ok(false);
        }
        config.agent.reasoning = effort;
        Ok(true)
    })
}

/// The reasoning effort in use.
pub fn reasoning(cx: &App) -> ReasoningEffort {
    Host::core(cx).lock_config().agent.reasoning
}

/// Remember whether the chat panel is shown, in the cave's config. Does not
/// touch the agent.
pub fn set_chat_visible(visible: bool, cx: &mut App) -> Result<(), CaveError> {
    config_ops::update_config_quietly(cx, |config| config.agent_panel.visible = visible)?;
    Ok(())
}

/// The selected provider, for listing its models.
pub fn selected_provider(cx: &App) -> Option<ProviderConfig> {
    let core = Host::core(cx);
    let config = core.lock_config();
    config
        .agent
        .providers
        .get(config.agent.selected_provider)
        .map(|entry| entry.provider.clone())
}

/// The `/task` prompts of the open cave (none without one).
pub fn list_tasks(cx: &App) -> Vec<AgentDocInfo> {
    Host::core(cx)
        .with_cave(|cave| cave.list_tasks())
        .unwrap_or_default()
}

/// Render the task `name` with `input` into the prompt to send.
pub fn render_task(name: &str, input: &str, cx: &App) -> Result<String, CaveError> {
    Host::core(cx).with_cave(|cave| cave.render_task(name, input))
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::tests::{fixture_cave, App};

    #[gpui::test]
    fn a_provider_past_the_list_is_refused_and_nothing_changes(cx: &mut TestAppContext) {
        let dir = fixture_cave();
        let _app = App::with_cave(dir.path(), cx);
        let before = cx.update(|cx| Host::core(cx).lock_config().clone());

        let result = cx.update(|cx| select_provider(99, cx));

        assert!(
            matches!(result, Err(AgentOpsError::NoSuchProvider { index: 99 })),
            "{result:?}"
        );
        let after = cx.update(|cx| Host::core(cx).lock_config().clone());
        assert!(after == before, "the config did not change");
    }
}
