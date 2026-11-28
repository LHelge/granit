---
id: 4mw.xr
title: Dialogs, menus and popovers in the new look
status: done
priority: P3
created: "2026-11-28T21:23:00.594151820Z"
updated: "2026-11-28T22:27:19.928790919Z"
tags:
  - frontend
  - theme
depends_on:
  - 4mw.xz
  - 4mw.5b
attempts: 1
---

## Summary
Visual-design task (the orchestrator does this one). Bring the remaining surfaces in line: the keyboard-shortcuts and about dialogs, the release-notes dialog, context menus and dropdowns, the icon picker popover, tooltips and the find bar. Mostly theme keys (`popover`, radius, shadow) plus spacing in the dialogs.

## Acceptance Criteria
- [ ] Theme: popover/menu background is `mantle` with a `surface0` border and the Kit's radius set to 8 for all four flavours (`themes.json` `radius` keys if the Kit has them)
- [ ] Shortcuts dialog: groups with `section_label`s, two columns when the dialog is wide enough, keys right-aligned
- [ ] About dialog: icon, name, version and commit as a compact header; the update row below with its status
- [ ] Icon picker: 32 px cells with the accent tint on the current icon
- [ ] Find bar: 28 px controls on the panel surface, match count in muted 12 px
- [ ] Looked at in Latte and Mocha at minimum (screenshots in the PR/commit notes are not required; a `#[gpui::test]` draws each dialog in each flavour to catch panics)
- [ ] Docs: none expected

## Implementation Notes
- `shortcuts.rs`, `about.rs`, `updates.rs` (notes dialog), `note_view/header.rs` (icon popover; runs after the note-header task if both are open: coordinate, same file), `note_view/find.rs`, `themes.json`

## Edge Cases
- Kit dialogs own their chrome: change only what the Kit exposes, no custom dialog component
