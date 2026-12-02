---
id: duj.xh
title: Have folder operations report their result, and keep folder-path arithmetic in the core
status: done
priority: P3
created: "2026-12-02T20:19:57.855238142Z"
updated: "2026-12-02T22:18:23.302910588Z"
tags:
  - backend
  - frontend
depends_on:
  - duj.zg
  - duj.4n
attempts: 1
---

## Summary
The core's `create_folder`, `rename_folder`, `move_folder` and `delete_folder` return `()`, so `granit-app/src/cave_ops.rs` re-derives the resulting path with its own string helpers (`join`, `parent_of`, `name_of`; lines 519-524, 552-556, 592-596) and works out the notes a folder delete removed with a `starts_with("{path}/")` scan before calling the core (640-657, 673-689). The same cave-relative path arithmetic recurs in `explorer/mod.rs:101` (`Entry::name`, a copy of the private `name_of`), `:361-374` (`marks_review`), `:667-680` (`follow_folder`), `explorer/tree_model.rs:193` (`ancestor_folders`) and `explorer/row.rs:267`.

## Acceptance Criteria
- [ ] `rename_folder` and `move_folder` return the new cave-relative path; `delete_folder` returns the slugs it removed; `cave_ops` uses those results and its own derivation goes.
- [ ] The remaining path helpers (parent of, name of, is under) live once in the core beside `same_folder` (`granit-core/src/cave/folders.rs`), and the explorer uses them.
- [ ] `cave_ops::list_favorites` (`cave_ops.rs:631`) and `templates_for_new_notes` (`:284`), which filter core lists in the app, become `Cave` queries.
- [ ] `cave_ops.rs:669`, which spawns `remove_note` on the vector index by hand, uses `schedule_note_removal`; `CaveVectorIndex::remove_note` and `update_note` (`agent/vectordb.rs:435,519`) become private or `pub(crate)`.
- [ ] The events `cave_ops` emits, the RAG index updates and the staged `PendingEdits` after a folder rename, move and delete are exactly as before: the explorer tests and `cave_ops` tests pass.
- [ ] Docs: `architecture/core.md` (folder operations), `architecture/app.md` (`cave_ops`).

## Edge Cases
- Renaming a folder that holds notes with staged edits; deleting a folder with nested folders; a rename that only changes case.