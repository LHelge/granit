---
id: 8nk
title: "chore(agent): review the default models of Anthropic, Mistral and Ollama"
status: open
priority: P3
created: "2026-11-29T08:09:50.285275447Z"
updated: "2026-11-29T08:09:50.285275447Z"
tags:
  - agent
---

## Summary
Noted in the agent epic (t8d.e4). The new providers' defaults were taken from rig 0.47.1's catalog, but the existing ones were left: Anthropic still defaults to `claude-sonnet-4-6` while the catalog has `claude-sonnet-5-5`; Mistral (`mistral-small-latest`) and Ollama (`qwen3.5:9b`) were not reviewed. A default only applies to a provider with no model selected.

## Acceptance Criteria
- [ ] Each default is a current model that supports tools; docs (`configuration.md`, `ai-agent.md`) list the same ids
- [ ] Note in the commit body that a cave with no selected model changes model