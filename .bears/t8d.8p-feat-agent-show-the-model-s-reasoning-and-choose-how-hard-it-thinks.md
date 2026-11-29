---
id: t8d.8p
title: "feat(agent): show the model's reasoning and choose how hard it thinks"
status: done
priority: P2
created: "2026-11-29T00:58:54.104728657Z"
updated: "2026-11-29T02:06:35.190643046Z"
tags:
  - agent
  - frontend
  - backend
depends_on:
  - t8d.8w
attempts: 1
---

## Summary
Reasoning models stream their thinking before the answer; today it is dropped. Show it: live in the status row while the model thinks, and afterwards as one collapsed "Thought for N s" line above the reply that opens to the full text. Add a setting for how hard the model thinks. The look is a visual design task for the orchestrator.

## Acceptance Criteria
- [ ] `granit-types`: `AgentConfig.reasoning` (`ReasoningEffort`: `auto`, `off`, `low`, `medium`, `high`; serde default `auto`; an unknown value reads as `auto`). `auto` sends no reasoning option, so existing caves behave exactly as before
- [ ] Core: the effort maps to rig's `GenerationOptions::reasoning(Reasoning::{Off, Effort(..)})` with unsupported options **ignored** (`OnUnsupported::Ignore`), so a model without reasoning still answers. A change of the setting resets the agent like other agent config
- [ ] Core: `AgentStreamItem::Reasoning(String)` carries reasoning deltas (`StreamEvent::Reasoning`)
- [ ] Chat, while thinking: the status row shows "Thinking…" and under it the last lines of the reasoning as they arrive (muted, `TEXT_META`, at most about 4 lines, no layout jump)
- [ ] Chat, afterwards: when reply text or a tool call follows, the transcript gets one muted line "Thought for N s" above it. A click opens the full reasoning of that turn (muted, in the chat font) and a second click closes it. Reasoning is never mixed into the reply text and is not copied into the agent's prompt by the app
- [ ] Settings → Agent: "Reasoning" as a `ui::segmented` control (Auto / Off / Low / Medium / High), saved at once through `SettingsCtx::setter`
- [ ] Redacted or empty reasoning shows "Thought for N s" with nothing to open
- [ ] Tests: the option mapping per effort (core); a canned stream with reasoning deltas shows them in the row, then the collapsed line, and opening shows the text (chat); the config default and unknown value (types)
- [ ] Docs: `CLAUDE.md` (AI agent, `chat/`, settings Agent page), `docs/content/wiki/ai-agent.md`, `configuration.md`

## Implementation Notes
- The transcript is one append-only Markdown document in a GPUI Kit `TextView` (`granit-app/src/chat/transcript.rs`, surfaces in `super::SURFACES`). A collapsible block inside it is the hard part. First look at what the Kit offers (`collapsible.rs`, `TextView` block surfaces and `markdown_extensions`, link clicks via `on_link_click`); if a block cannot fold in place, keep each turn's reasoning in the `Transcript`, mark the line with a link like `thought:<n>`, and rebuild the view's text with that turn's reasoning expanded or not. Whatever is chosen, selection across messages and follow-the-bottom must keep working.
- Per provider (rig 0.47 `TYPED_OPTIONS.md`): Anthropic effort = adaptive thinking; Ollama native = `think`; OpenAI Chat/Responses = `reasoning_effort`; some models refuse `Off` (hence ignore-unsupported).
- With the remembered turns of the earlier task, rig replays reasoning itself; do not strip it from `PromptResponse.messages`.

## Edge Cases
- Models that interleave reasoning and tool calls produce several thoughts per turn: one line each, in order.
- A stopped or failed reply keeps the thoughts that arrived.
- "New conversation" and a cave switch clear them with the transcript.