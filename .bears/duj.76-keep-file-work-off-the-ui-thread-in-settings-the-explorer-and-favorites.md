---
id: duj.76
title: Keep file work off the UI thread in settings, the explorer and favorites
status: done
priority: P1
created: "2026-12-02T20:16:06.152158100Z"
updated: "2026-12-02T20:44:03.450492219Z"
tags:
  - frontend
attempts: 1
---

## Summary
Several views read the file system on the foreground, some on every frame:
- `SettingsView::render` calls `pages()` (`settings/mod.rs:306`, `settings/notes.rs:15-17`, `settings/agent.rs:42-44`), which calls `cave.list_folders()` twice: a recursive `read_dir` walk per frame.
- `Workspace::on_cave_event` (`workspace.rs:1251`) calls `cave_ops::note_count` (`cave_ops.rs:81-89`), which is `list_notes()?.len()`: every note's frontmatter is read on every cave event, so on every save.
- `Explorer::refresh` (`explorer/mod.rs:196`, `list_tree`) and `FavoritesPanel::refresh` (`panels/favorites.rs:81`) do the same full read on the foreground per event.

## Acceptance Criteria
- [ ] `Cave::note_count()` in the core answers from the in-memory index; the workspace uses it.
- [ ] The settings view reads folders and templates once when it is built and again on a `CaveEvent`, and hands them to the page builders; `render` touches no file.
- [ ] The explorer and favorites refresh on the background executor, as `TodosPanel::refresh` and `TagsPanel::refresh` already do, and drop a stale result when a newer refresh started.
- [ ] Existing explorer, panel and settings tests pass, advancing the executor where the refresh became async; one new test per view shows the list updating after a cave event.
- [ ] Docs: the "small and synchronous" claim in the `//!` of `cave_ops.rs` (lines 3-6), and `architecture/app-workspace.md` if it describes the refresh.

## Implementation Notes
- GPUI: follow the exact pattern in `panels/todos.rs` / `panels/tags.rs` (`cx.background_spawn`, then `this.update`). The repo owner is less experienced with GPUI: keep the change explicit and say in the commit body what changed in the refresh timing.

## Edge Cases
- The explorer's selection, expansion and an inline rename in progress survive an async refresh.
- A cave switch while a refresh is in flight: the result for the old cave is dropped.