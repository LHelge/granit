---
id: t8d.ch
title: "fix(agent): the model is told why a tool failed"
status: done
priority: P1
created: "2026-11-29T01:20:05.927568643Z"
updated: "2026-11-29T01:34:56.014977226Z"
tags:
  - agent
  - backend
depends_on:
  - t8d.tz
attempts: 1
---

## Summary
When an agent tool returns an error, rig gives the model only "the tool failed": the default `Tool::map_error` (`ToolExecutionError::from_error`, `rig-core-0.47.1/src/tool/contextual.rs`) hides the message. So "note not found", "`old_text` not found" and `CaveError::TodoInStagedNote` (which is written to point the model at `edit_note`) never reach the model, and it cannot correct itself. This predates the rig upgrade. Pass the error text on.

## Acceptance Criteria
- [ ] Every tool of `granit-core/src/agent/tools/` hands its error message to the model (override `map_error`, e.g. `ToolExecutionError::other(e.to_string())` or `with_model_feedback`; check in the rig 0.47 source which of them the model actually receives), through one shared helper rather than a copy per tool
- [ ] The messages the model gets are the `Display` of the tool error (`CaveError`, `AgentError`, the web tools errors) and say what to do where the error type already does (`TodoInStagedNote`)
- [ ] Nothing secret can leak this way: check the web tools (`web_search` must not echo the Brave API key or request headers in an error) and fix what is found
- [ ] Tests: a failing call of a cave tool (unknown slug), of `edit_note` (`old_text` not found) and of `toggle_todo` on a staged note yields a model-visible result containing the message; go through the same path rig uses to build the tool result, not only `call`
- [ ] Docs: `CLAUDE.md` (Tools) says errors reach the model; fix the sentence about `TodoInStagedNote` if needed

## Implementation Notes
- Found during `t8d.mv`; confirmed by its reviewer in the rig source for 0.42 and 0.47.
- Do this before the tools are reshaped (`t8d.57`), so the new tools inherit it.

## Edge Cases
- Absolute paths of the user machine in an error (`CaveError::Io` with a path): prefer cave-relative paths in what the model sees where that is cheap; do not rewrite the error types for it.