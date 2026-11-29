---
id: gve.4n
title: "feat(agent): the agent may take 100 tool-call rounds per message by default"
status: done
priority: P2
created: "2026-11-29T13:31:29.551335211Z"
updated: "2026-11-29T15:12:28.270156634Z"
tags:
  - agent
  - backend
attempts: 1
---

## Summary

The default of `agent.max_turns` (the settings' "Max turns": how many rounds of tool calls one message may take) goes from 10 to 100. A run that reads and updates many notes, such as folding a day's notes into the brain, needs far more than 10 rounds, and a reply that hits the limit fails and is not recorded in the history.

## Acceptance Criteria

- [ ] `default_max_turns()` in `granit-types/src/agent.rs` returns 100, and `AgentConfig::default()` agrees; a test pins the value.
- [ ] A `config.yml` without `max_turns` reads as 100; one that has a value keeps it (no migration: a stored 10 cannot be told from a deliberate one).
- [ ] The settings field accepts the new default (check any maximum or step on the "Max turns" number field in `granit-app/src/settings/agent.rs`) and its description says a round may hold several tool calls and that a reply reaching the limit fails.
- [ ] Tests that build an `AgentConfig` with `max_turns: 10` on purpose are left alone; only tests asserting the default change.
- [ ] Docs: `docs/content/wiki/configuration.md` (the example `max_turns: 10` and the field's "default `10`" line) and any other wiki page stating the default; `CLAUDE.md` only if it states the number.

## Implementation Notes

- The value reaches rig in `granit-core/src/agent/mod.rs` (`.max_turns(self.max_turns)`); `max_turns == 0` is already refused by validation there.
- The commit body should say that existing caves keep the value written in their `config.yml` and where to change it (Settings → Agent → Max turns), since release notes come from commit messages.

## Edge Cases

- A model that loops now runs up to 100 rounds before failing; the chat's stop button and the providers' context limits are the brakes. No new limit or setting is added.
