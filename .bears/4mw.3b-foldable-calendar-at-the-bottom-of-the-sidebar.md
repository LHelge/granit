---
id: 4mw.3b
title: Foldable calendar at the bottom of the sidebar
status: done
priority: P2
created: "2026-11-28T21:23:26.845794498Z"
updated: "2026-11-28T22:19:16.229215583Z"
tags:
  - frontend
  - backend
  - theme
depends_on:
  - 4mw.25
  - 4mw.ex
  - 4mw.5b
attempts: 1
---

## Summary
The calendar takes the top 180 px of the sidebar whether or not it is used. Move it below the selected panel, restyle it compactly (22 px cells, 11 px text), and let it fold to its one-line month header; the folded state is saved per cave.

## Acceptance Criteria
- [ ] `granit-types`: `sidebar.calendar_visible` (serde default `true`); saved with `config_ops::update_config` when toggled; reapplied on cave open
- [ ] The calendar sits between the panel and the footer on every tab; its header shows the month, previous/next and a fold chevron; folded, only the header row shows, with the today's-daily-note button still reachable (the sidebar header's daily-note button from the rail task is the same action: `CalendarPanel::open_today`)
- [ ] Cells: days with a note bold, today outlined in the accent, the open note's day filled with the accent, days outside the month and week numbers muted; hit area stays the full cell
- [ ] The calendar does not refresh its queries while folded and reruns when unfolded (the list panels' `set_visible` pattern)
- [ ] Tests: the fold toggle saves and survives reopening the cave; a folded calendar renders without its grid
- [ ] Docs: `daily-notes.md`, `configuration.md` (`sidebar.calendar_visible`), the Sidebar and `CalendarPanel` bullets in `CLAUDE.md`

## Implementation Notes
- `granit-types/src/config.rs` (the `sidebar` block), `workspace.rs` (placement), `panels/calendar.rs`
- Depends on the accent task only because both add config fields (one writer of `granit-types` at a time)

## Edge Cases
- A short window: the panel above keeps at least 120 px and scrolls; when the sidebar is too short for both, the calendar's grid hides (its header stays) without changing the saved setting
