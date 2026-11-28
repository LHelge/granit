---
id: 4mw
title: "Epic: Look and feel overhaul with all Catppuccin flavours"
type: epic
status: open
priority: P1
created: "2026-11-28T21:21:20.885831753Z"
updated: "2026-11-28T21:21:20.885831753Z"
tags:
  - theme
  - frontend
  - gpui
---

## Scope

A UI/UX pass over the GPUI app now that the port is done: the two missing Catppuccin dark flavours (Macchiato, Mocha), a chosen accent colour, and a coherent look for the chrome (sidebar, explorer and panels, note header, editor, chat, settings, empty states, dialogs).

The agreed look is the design canvas https://claude.ai/artifact/4zqJPd2sfSU2asCzKccnVK ("Main window" and "Settings: Appearance"), kept in the repo as `design/Main.dc.html` and `design/Appearance.dc.html` (`design/canvas.json` is the canvas index). Where a mockup asks for something `zorite-editor` cannot do, the editor typography task says so and the task wins. Its principles:

- **Three surfaces**: the editor on `base`, side panels on `mantle`, the icon rail and inset controls on `crust`; borders are `surface0`. Depth comes from the surfaces, not from shadows or extra borders.
- **One chrome type scale**: 13 px UI text, 12 px meta, 11 px uppercase section labels; 28 px rows; 28 px icon buttons with 16 px icons; radii 6 (rows, buttons), 8 (inputs, tabs), 10–12 (cards, composer).
- **One accent** (Mauve by default) for links, the selected row (accent tint at ~16 %), primary buttons, the caret and today in the calendar.
- **The note is the page**: a centred reading column (max 680 px), the title as a real heading, quiet metadata.

No behaviour changes beyond what a task names. Logic stays in `granit-core`; config writes go through `config_ops`.

## Acceptance Criteria

- [ ] Latte, Frappé, Macchiato and Mocha are selectable; existing caves look as before until a choice is made
- [ ] The accent colour is selectable and used consistently
- [ ] Sidebar, explorer, panels, note header, editor, chat, settings, empty states and dialogs follow the tokens above in all four flavours
- [ ] `CLAUDE.md` and `docs/content/wiki/` (themes, configuration, explorer, ai-agent) describe the result
