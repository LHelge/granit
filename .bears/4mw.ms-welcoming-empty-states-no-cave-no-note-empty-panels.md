---
id: 4mw.ms
title: "Welcoming empty states: no cave, no note, empty panels"
status: done
priority: P3
created: "2026-11-28T21:23:26.874512299Z"
updated: "2026-11-28T22:29:26.513246889Z"
tags:
  - frontend
  - theme
depends_on:
  - 4mw.5b
  - 4mw.vm
attempts: 1
---

## Summary
Visual-design task (the orchestrator does this one). Replace the bare "Select a note in the explorer" and the no-cave screen with composed empty states, and give empty panels a line that says what would be listed and how to get there.

## Acceptance Criteria
- [ ] No cave open: the app icon, "Granit", one sentence on what a cave is, and the two existing actions as a primary ("Open cave…") and a secondary ("Restore from backup…") button; an open-cave error still shows here
- [ ] Cave open, no note: a centred block with three actions that already exist, each with its shortcut drawn with `Kbd` where one is bound: New note, Today's daily note, Search notes
- [ ] Empty panels (search before a query, no matches, no todos, no tags, no favorites, no templates, no skills/tasks): one muted 12 px line each, in the panel's own words
- [ ] No new behaviour or actions; tests draw each state (`app.draw`) and click each button
- [ ] Docs: `getting-started.md` if its first-run description changes; the Main area bullet in `CLAUDE.md`

## Implementation Notes
- `workspace.rs` (main area states), `panels/*.rs`, `explorer/mod.rs`, `assets.rs` (the app icon as an `AppIcon` if it is not one yet)

## Edge Cases
- The restore-in-progress and disaster-restore views are unchanged
