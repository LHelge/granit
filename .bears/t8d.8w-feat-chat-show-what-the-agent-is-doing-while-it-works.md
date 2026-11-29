---
id: t8d.8w
title: "feat(chat): show what the agent is doing while it works"
status: done
priority: P1
created: "2026-11-29T00:58:29.739133905Z"
updated: "2026-11-29T01:37:44.692713438Z"
tags:
  - agent
  - frontend
depends_on:
  - t8d.bh
attempts: 1
---

## Summary
While a reply runs and no text arrives (the model is thinking, or a tool is running), the chat shows nothing but the stop button. Add an animated status row that says what is happening, and make a tool call's line in the transcript say whether it worked. This is a visual design task: the look is the orchestrator's to decide and check in the running app.

## Acceptance Criteria
- [ ] Core: `AgentStreamItem` tells a tool call's start and its end apart, with the call's id and, at the end, whether it failed (from rig's `ToolExecutionStarted` / `ToolResultItem`); `Text` is unchanged. The payload-less `ToolResult` is replaced
- [ ] A status row is pinned between the transcript and the review card / composer while a reply runs and nothing is streaming into the transcript. It is not part of the transcript document
- [ ] The row shows an animated mark (GPUI Kit `Spinner` or a `Shimmer` over the label, in the accent or muted colour) and a label: "Thinking…" before the first item and between tool calls, and a verb phrase for a running tool with its main argument, e.g. "Reading Volvo…", "Searching notes for "brakes"…", "Fetching example.com…". Every tool of the catalogue has a phrase; an unknown tool shows its name
- [ ] The row disappears as soon as reply text streams, and when the reply ends, fails or is stopped; it never leaves a gap or makes the transcript jump (the transcript keeps following the bottom)
- [ ] The transcript's `[!tool]` line is appended when the call **ends**; a failed call is marked as failed (muted danger colour or a short "failed" suffix), a successful one looks as today
- [ ] The cave refresh on a tool result (`CaveEvent::NotesChanged`, `announce_staged`) still happens on every tool end
- [ ] Tests (`granit-app/src/chat/tests.rs`, canned `AgentStream::from_items`): the row is shown with "Thinking…" after send, shows the tool phrase between a tool start and end, is gone once text arrives and after `stop_reply`; a failed tool call's line says so. The label logic is a pure function with unit tests
- [ ] The animation does not keep the window repainting once the reply has ended
- [ ] Docs: `CLAUDE.md` (`chat/` layout), `docs/content/wiki/ai-agent.md`

## Implementation Notes
- `granit-app/src/chat/mod.rs`: `run_stream`, `on_tool_call`, `render` (where the review card is pinned), `ChatPanel::running`; `transcript.rs` `push_tool_call`; `granit-core/src/agent/mod.rs` `map_item`, `build_tool_call_info` (already extracts each tool's main argument: build the phrases beside it, in the core, so the tool catalogue and its phrases stay in one place).
- Sizes and surfaces from `granit-app/src/ui.rs` (`TEXT_META`, muted foreground, `ROW_HEIGHT`); add a builder there if the row needs a new one.
- `gpui-component` 0.10: `spinner.rs`, `shimmer.rs` (both use `with_animation`).
- The repo owner is less experienced with GPUI: say in the hand-back how the animation is driven and when it stops.

## Edge Cases
- Several tool calls in one model turn (parallel calls): the row names the one started last, or "Running N tools…".
- A tool that waits long (web fetch) keeps the row animated; `AgentStream::ITEM_TIMEOUT` is unchanged.
- A provider that streams text before a tool call: the row hides while text streams and returns when the tool starts.