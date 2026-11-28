---
id: 4mw.xz
title: One spacing, type and surface scale for the app chrome
status: done
priority: P1
created: "2026-11-28T21:21:48.263055393Z"
updated: "2026-11-28T21:57:35.308337483Z"
tags:
  - theme
  - frontend
depends_on:
  - 4mw.d5
attempts: 1
---

## Summary
Visual-design groundwork (the orchestrator does this one): a small `granit-app/src/ui.rs` with the design tokens and the handful of shared element builders the later tasks restyle with, so sizes stop being per-view literals. Today the explorer rows are ~16 px text in 34 px rows while the calendar is 12 px and header icons are 14 px; this task defines the scale and applies it where it is a pure constant swap.

## Acceptance Criteria
- [ ] `ui.rs` defines: text sizes (`TEXT_UI` 13 px, `TEXT_META` 12 px, `TEXT_LABEL` 11 px), `ROW_HEIGHT` 28 px (replacing the panels' and explorer's own), `ICON_BUTTON` 28 px / `ICON` 16 px, radii (`RADIUS_ROW` 6, `RADIUS_CONTROL` 8, `RADIUS_CARD` 10), and surface helpers reading the theme: `surface_page` (base), `surface_panel` (mantle), `surface_inset` (crust), `accent_tint(theme)` (primary at ~16 % alpha)
- [ ] Builders used by at least two views: `icon_button(id, icon)` (ghost, 28 px, tooltip required), `section_label(text)` (11 px uppercase, muted), `list_row(selected)` (28 px, radius 6, hover = inset surface, selected = accent tint with accent text)
- [ ] `themes.json` exposes what the helpers need for all four flavours (e.g. `crust` distinct from the hover surface if the Kit keys allow; otherwise the helpers derive it and say so in the module docs)
- [ ] Explorer, list panels and calendar use `ROW_HEIGHT` and the text sizes; no other layout change in this task
- [ ] Existing tests pass unchanged apart from row-height constants
- [ ] Docs: a short "Look" paragraph under GPUI conventions in `CLAUDE.md` naming `ui.rs` as the only place for sizes and surfaces

## Implementation Notes
- Reference: the design canvas linked in the epic (`Main window`)
- Files: new `granit-app/src/ui.rs`; `panels/mod.rs` (`ROW_HEIGHT`), `explorer/row.rs`, `panels/calendar.rs`
- Keep it small: constants and three or four functions, no component framework

## Edge Cases
- Kit components (`List`, `Tree`, `TabBar`) have their own sizes: check that the Tree's uniform row height follows `ROW_HEIGHT`
- Text sizes are chrome only; the note and chat fonts stay the configured `reading_font` / `agent_font`
