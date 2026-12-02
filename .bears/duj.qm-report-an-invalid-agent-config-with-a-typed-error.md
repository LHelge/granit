---
id: duj.qm
title: Report an invalid agent config with a typed error
status: done
priority: P2
created: "2026-12-02T20:17:51.876111150Z"
updated: "2026-12-02T21:04:27.424450141Z"
tags:
  - backend
  - agent
depends_on:
  - duj.9a
attempts: 1
---

## Summary
`ProviderEntry::validate`, `AgentConfig::validate` and `validate_api_key` (`granit-types/src/agent.rs:375,699,751`) return `Result<(), String>`, and `granit-core/src/agent/mod.rs:126` wraps the string with `map_err(AgentError::Build)`.

## Acceptance Criteria
- [ ] `granit-types` gets `thiserror` (`cargo add -p granit-types thiserror`, the version the other crates use) and a `ConfigError` enum: `NoProviders`, `SelectedOutOfRange`, `MissingApiKey { provider }`, `MissingBaseUrl`, `ZeroMaxHistory`, … one variant per check that exists today, with today's messages.
- [ ] The three functions return `Result<(), ConfigError>` and each has a `///` saying what it checks.
- [ ] `AgentError` joins it with `#[from]`, so `provider.validate()?` works in `agent/mod.rs`.
- [ ] The settings view shows the same messages as before (it calls `to_string()` where it sets its error line). Existing validation tests pass, matching on variants instead of substrings where they did.
- [ ] Docs: `architecture/agent.md` if it describes validation.

## Implementation Notes
- No error message names a key's value (the field is a `Secret` after the Secret task).