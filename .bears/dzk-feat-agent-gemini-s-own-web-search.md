---
id: dzk
title: "feat(agent): Gemini's own web search"
status: open
priority: P3
created: "2026-11-29T08:09:50.261999949Z"
updated: "2026-11-29T08:09:50.261999949Z"
tags:
  - agent
  - backend
---

## Summary
Left out of the agent epic (t8d.4q) on its stop condition. With rig 0.47.1: `ProviderToolDefinition` forces a `type` key, which makes `googleSearch` malformed; Gemini grounding streams no call or result item (only `groundingMetadata`, and the decoder closes text blocks before citing them), so the chat cannot show a "Searching…" row or a tool line; and Gemini 2.x refuses built-in search next to function declarations, which every Granit request carries.

## Acceptance Criteria
- [ ] Revisit when rig gains grounding call/result events, or do it with raw `additional_params` and a Gemini 3-only gate
- [ ] Follows the existing opt-in switch (`agent.tool_config.web_search.provider_search`) and the selection rule in `tools::web_search_backend`
- [ ] The settings hint and docs name Gemini once it works