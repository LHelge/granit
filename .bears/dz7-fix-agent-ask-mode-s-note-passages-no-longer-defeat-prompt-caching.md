---
id: dz7
title: "fix(agent): Ask mode's note passages no longer defeat prompt caching"
status: open
priority: P3
created: "2026-11-29T08:09:50.165690365Z"
updated: "2026-11-29T08:09:50.165690365Z"
tags:
  - agent
  - backend
---

## Summary
Found in the agent epic (t8d.cz). rig 0.47 places a request's context documents at the first non-system position (`insert_after_leading_system` in rig-core `completion/request.rs`), so Ask mode's passages go in front of the whole history. They change with every message, so the provider's cached prefix ends right after the system prompt and long Ask conversations are paid for in full each time.

## Acceptance Criteria
- [ ] In Ask mode the passages for a message travel with that message (e.g. added to the prompt message on the run-start hook) instead of before the history, so earlier turns stay a stable prefix
- [ ] A request-body test shows the history unchanged between two consecutive Ask messages with different passages
- [ ] The recorded history keeps each turn's passages with its user message, or leaves them out consistently; say which and why
- [ ] Docs: CLAUDE.md (Modes, RAG)

## Implementation Notes
- `granit-core/src/agent/context.rs` (`PassageContext`), `agent/mod.rs` `configure_agent`.