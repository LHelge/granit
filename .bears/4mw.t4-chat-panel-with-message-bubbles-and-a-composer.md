---
id: 4mw.t4
title: Chat panel with message bubbles and a composer
status: done
priority: P2
created: "2026-11-28T21:23:00.579633857Z"
updated: "2026-11-28T22:19:51.552958130Z"
tags:
  - frontend
  - agent
  - theme
depends_on:
  - 4mw.xz
attempts: 1
---

## Summary
Visual-design task (the orchestrator does this one). Restyle the chat panel as on the canvas: a 44 px header ("Agent", the Ask/Agent mode as a segmented control, New conversation), the transcript with user messages as right-aligned bubbles and tool calls as compact one-line rows (status icon, monospace tool name, short argument), and a composer card at the bottom holding the attached-note chips, the input, the provider/model picker and an accent send button.

## Today
The panel has a provider dropdown top-left and a New conversation button top-right, an italic "Ask me anything about your notes…" hint, and at the bottom a bordered input with a model dropdown, a mode dropdown (Ask/Agent) and a small send icon in its footer. There is no panel title, and nothing separates the header from the transcript.

## Acceptance Criteria
- [ ] Header: mode is a two-segment control wired to the existing mode change in `agent_ops` (which still cancels the reply and clears the chat)
- [ ] User messages render as bubbles (`surface0`, max 85 % width, right-aligned) and tool calls as compact muted rows, by restyling the `[!user]` / `[!tool]` / `[!error]` block surfaces of the single-`TextView` transcript; selection across messages keeps working. If the Kit's block surfaces cannot right-align or size a block, keep full-width blocks with the new colours and say so in the commit body
- [ ] Composer: one bordered card (radius 12, `base` on the `mantle` panel) with attachment chips on top (accent tint, `×`), the multi-line input, and a footer row with the provider and model dropdowns side by side on the left (the provider moves down from the header; both stay the existing `agent_ops` pickers) and the send button (stop button while a reply streams) on the right; Enter sends, Shift-Enter makes a newline, as today
- [ ] The `/task` completion popup uses the popover surface with `list_row` styling
- [ ] The empty chat shows a short centred hint with two or three example prompts as plain text (no new behaviour)
- [ ] The panel's resize handle, `agent_font`, link clicks and the "attach open note" chip keep working; `chat/tests.rs` passes
- [ ] Docs: `ai-agent.md` where it describes the panel's controls; the `chat/` bullet in `CLAUDE.md`

## Implementation Notes
- `chat/mod.rs` (render), `chat/transcript.rs` (block markers and how the Kit draws them), `chat/tasks.rs` (popup)
- Bears `ann.qv` ("Agent panel chat UI with message bubbles and streaming", in progress since the Leptos app) is superseded by this task: close it when this lands

## Edge Cases
- A long tool argument truncates to one line; errors keep their full text
- Narrowest panel (240 px): the footer's model picker truncates before the send button moves
