---
id: 4mw.25
title: Sidebar with an icon rail
status: done
priority: P1
created: "2026-11-28T21:22:21.134941203Z"
updated: "2026-11-28T22:03:46.684479321Z"
tags:
  - frontend
  - theme
depends_on:
  - 4mw.xz
attempts: 1
---

## Summary
Visual-design task (the orchestrator does this one). Restructure the sidebar as on the canvas' "Main window" (sidebar layout "Rail"): a 48 px icon rail on the `crust` surface holding the seven panel tabs at the top and Keyboard shortcuts, About and Settings at the bottom; beside it the panel column on `mantle` with a 44 px header (cave name as the open-cave button, daily-note and hide-sidebar buttons), the selected panel, and the note count footer. The six tiny header icons and the horizontal `TabBar` go.

## Acceptance Criteria
- [ ] The rail shows the `SidebarTab`s vertically (32 px buttons, the selected one with the accent tint), each with a tooltip naming the panel; `Workspace::show_tab` and `SEARCH_NOTES_KEY` behave as before
- [ ] Shortcuts, About and Settings sit at the bottom of the rail with tooltips; the chat toggle moves out of the sidebar (it lives in the note top bar after the note-header task; until then keep it in the rail's bottom group)
- [ ] The header's cave name is a button that opens the folder picker (replacing the separate open-cave icon), with the cave path as tooltip
- [ ] Hiding the sidebar hides the panel column and keeps the rail (replacing today's narrow two-button rail); clicking a rail tab while hidden shows the sidebar on that tab and saves `sidebar.visible`; focus handling (`sidebar_focus`) and `set_visible(false)` for hidden list panels stay as they are
- [ ] With no cave open the rail shows only its bottom group and the panel column is replaced by the no-cave screen as today
- [ ] The resize handle still resizes the panel column only (320–600 px limits re-evaluated: the column minimum becomes 240 px since the rail took the buttons; saved `sidebar.width` values above the new range are kept)
- [ ] `sidebar_tests.rs` updated; a test that a rail click on a hidden sidebar shows it and saves that
- [ ] Docs: `docs/content/wiki/explorer.md` (and any page that describes the sidebar buttons), the Sidebar bullets under `workspace.rs` in `CLAUDE.md`

## Implementation Notes
- `granit-app/src/workspace.rs` (sidebar rendering, `toggle_sidebar`, the hidden rail), `panels/mod.rs` (`SidebarTab` icons/labels), `ui.rs` builders
- The calendar stays where it is in this task; a later task moves and folds it
- GPUI Kit's `TabBar` is dropped for plain `icon_button`s in a `v_flex`; keep keyboard focus order sensible (rail, then panel)

## Edge Cases
- A saved `sidebar.width` below the old 320 px minimum cannot exist; no migration needed
- macOS traffic lights: the rail's top padding must clear them if the window has a transparent title bar (check how `open_main_window` configures the title bar)
