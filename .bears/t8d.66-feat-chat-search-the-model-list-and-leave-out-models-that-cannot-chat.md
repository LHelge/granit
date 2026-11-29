---
id: t8d.66
title: "feat(chat): search the model list, and leave out models that cannot chat"
status: done
priority: P2
created: "2026-11-29T02:24:53.012927272Z"
updated: "2026-11-29T07:32:14.614077704Z"
tags:
  - agent
  - frontend
depends_on:
  - t8d.pp
attempts: 1
---

## Summary
The chat composer's model picker is a plain scrolling `PopupMenu` built from every model of the provider on each render. With OpenRouter (hundreds of models) and with OpenAI and Gemini (whose lists include embedding, image and speech models) it is hard to use. Make it searchable and keep models that cannot chat out of it.

## Acceptance Criteria
- [ ] The model picker is a searchable list (GPUI Kit searchable `Select` / `List`, as `settings/fields.rs` `font_field` uses): typing filters by model name and id, case-insensitively; Up/Down/Enter/Escape work; the selected model is marked and scrolled into view when it opens
- [ ] The rows are not rebuilt from the whole model list on every render of the chat panel
- [ ] Models that cannot chat are left out in the core (`list_models`): use what rig reports (`ModelInfo` capabilities such as `supports_tool_calls` or the model kind, if rig 0.47 exposes them) and otherwise a small, documented name filter per provider (embedding, tts, whisper, dall-e, image, moderation). The currently selected model is always listed even if the filter would drop it
- [ ] The picker's button still truncates before the send button moves, and shows the provider icon and model name as before
- [ ] Tests: filtering by typing, choosing with the keyboard, the non-chat filter per provider (core), the selected model survives the filter
- [ ] Docs: `CLAUDE.md` (`chat/` layout), `docs/content/wiki/ai-agent.md`

## Implementation Notes
- `granit-app/src/chat/mod.rs` (`render_input`, `load_models`, `select_model`), `granit-core/src/agent/mod.rs` (`list_models`, `dedup_model_infos`, `sort_by_name`).
- Found during `t8d.e4`; the look is the orchestrator's to check.

## Edge Cases
- A provider whose list fails to load keeps today's behaviour (the label says so, sending is disabled).
- An empty filter result shows one muted line, not an empty popup.