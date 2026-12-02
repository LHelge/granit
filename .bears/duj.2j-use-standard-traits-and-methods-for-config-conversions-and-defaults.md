---
id: duj.2j
title: Use standard traits and methods for config conversions and defaults
status: done
priority: P3
created: "2026-12-02T20:19:03.306266394Z"
updated: "2026-12-02T23:13:33.813245266Z"
tags:
  - backend
depends_on:
  - duj.qm
  - duj.4n
attempts: 1
---

## Summary
Named conversion and default functions in `granit-types` and `granit-core` that the rules ask to be standard traits or methods on the owning type. The config file format does not change.

## Acceptance Criteria
- [ ] `SidebarConfig::sidebar_default()` and `PanelConfig::agent_default()` (`granit-types/src/config.rs:340,360`) become `impl Default`; their `#[serde(default = "…")]` become `#[serde(default)]`. (`FontConfig` has three defaults: leave it.)
- [ ] `from_config(&str) -> Self` on `ThemeChoice`, `DarkFlavour`, `Accent` (`config.rs:93,168,293`) and `ReasoningEffort` (`agent.rs:131`) become `impl From<&str>`; `ReviewPolicy::from_config(&AgentConfig)` (`granit-core/src/cave/pending.rs:127`) becomes `impl From<&AgentConfig>`.
- [ ] `AgentConfig::selected_model(&self) -> Option<(&ProviderConfig, &str)>` replaces the two copies of "the selected provider and model, else the provider's default" (`cave/conversation.rs:61-72`, `state.rs:71-80`).
- [ ] Rules about config values that the settings view owns move onto the types: `WebSearchConfig::has_api_key()` (used by `granit-app/src/settings/agent.rs:440-448` and the core's `web_search_backend`, `agent/tools/mod.rs:231-236`), `RagConfig::embedding_model_id()` / `set_embedding_model_id()` (the `"default"` ⇔ `None` rule, `settings/agent.rs:35,271-283`), `AgentConfig::set_tool_enabled(name, on)` (`settings/agent.rs:308-314`).
- [ ] `cave/mod.rs:615` `migrate_config(&mut AppConfig)` becomes a method on the config type it changes (e.g. `AgentConfig::migrate_reasoning(&mut self) -> bool`).
- [ ] `open.rs:65,85` `sync_vector_index(state: &Arc<CoreState>, …)` and `build_vector_index` become `CoreState` methods (two app call sites: `cave_ops.rs:71`, `config_ops.rs:224`); `open.rs:146` `ensure_system_prompt_file(cave, config)` becomes a `Cave` method. `with_shared_cave` (`state.rs:20`) stays free and its doc says why (`SharedCave` is an alias).
- [ ] `///` added: `CoreState::set_vector_index` (cancels the old index's rebuild), `ensure_agent`, `lock_config`/`lock_cave`/`lock_agent` (the lock order), `AppMetadata`.
- [ ] Every file in `granit-types/src/` has a `//!` (all seven lack one).
- [ ] An existing `.granit/config.yml` loads and saves identically: the round-trip tests pass, and unknown theme, accent and reasoning values still fall back as before.
- [ ] Docs: `architecture/core.md` for the moved entry points.

## Judged fine, leave alone
The `label()` methods returning `&'static str`; the three identical `Deserialize` impls.