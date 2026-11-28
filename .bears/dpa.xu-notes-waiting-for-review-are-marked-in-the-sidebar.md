---
id: dpa.xu
title: Notes waiting for review are marked in the sidebar
status: done
priority: P3
created: "2026-11-28T21:41:46.570768574Z"
updated: "2026-11-28T23:38:06.074513896Z"
tags:
  - frontend
  - agent
depends_on:
  - dpa.jc
  - 4mw.vm
attempts: 1
---

## Summary
Visual-design task (the orchestrator does this one). Notes with staged agent changes get a small dot at the right of their explorer row, a collapsed folder containing one gets the dot too, and the sidebar footer shows "N to review" beside the note count; clicking it opens the first such note.

## Acceptance Criteria
- [ ] Explorer rows: a 6 px dot in the theme's warning/peach colour with the tooltip "Agent changes to review", from `review_ops::pending_summary`, refreshed on `PendingEditsChanged`; it sits left of the favorite star
- [ ] A collapsed folder shows the dot when any note below it has one; expanded folders do not
- [ ] The favorites and search panels' rows show the same dot
- [ ] Footer: "N to review" appears while N > 0; a click opens the first note in explorer order
- [ ] Tests: dot on the note and on its collapsed folder, gone after keep all; the footer count and its click
- [ ] Docs: `explorer.md`; the Sidebar and `explorer/` bullets in `CLAUDE.md`

## Implementation Notes
- `explorer/row.rs`, `explorer/tree_model.rs` (folder roll-up), `panels/favorites.rs`, `panels/search.rs`, `workspace.rs` (footer)

## Edge Cases
- With the sidebar hidden the rail shows nothing extra: the chat card and the note's review bar cover it
