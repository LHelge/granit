---
id: 4mw.vm
title: Calmer explorer and list panel rows
status: done
priority: P2
created: "2026-11-28T21:22:21.149564482Z"
updated: "2026-11-28T22:12:21.716860791Z"
tags:
  - frontend
  - theme
depends_on:
  - 4mw.xz
attempts: 1
---

## Summary
Visual-design task (the orchestrator does this one). Restyle the rows of the explorer and of the search, todos, tags, favorites, templates and agent-files panels with the shared `list_row`: 28 px rows with 6 px radius, muted 16 px icons, the open note as an accent-tinted row, and panel headers as 11 px uppercase section labels with 28 px ghost icon buttons.

## Acceptance Criteria
- [ ] Explorer rows: folder chevron and icon muted, note icon muted (accent when the note is open), favorite star small and right-aligned, 16 px indent per level; multi-selected notes use the tint without the accent text; drag-and-drop highlight and inline rename input fit the 28 px row
- [ ] Every list panel's rows use `list_row`; secondary text (match lines, descriptions, counts) is 12 px muted; counts are right-aligned
- [ ] Panel headers ("Notes", "Templates", "Skills", "Tasks", …) use `section_label` and `icon_button`; every icon button has a tooltip
- [ ] Hover-only row actions (rename, delete in the templates and agent-files panels) appear on hover and on keyboard selection, not permanently
- [ ] No behaviour change: all existing explorer and panel tests pass
- [ ] Docs: only if a page describes the look (check `explorer.md`, `templates.md`, `skills-and-tasks.md`)

## Implementation Notes
- `explorer/row.rs`, `explorer/mod.rs` (header), `panels/{search,todos,tags,favorites,templates,agent_files}.rs`
- Reference: the canvas' "Main window" explorer

## Edge Cases
- Long names truncate with an ellipsis and keep the star visible
- The todos panel's checkbox keeps a comfortable hit area (at least 20 px) inside the 28 px row
