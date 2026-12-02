---
id: duj.dj
title: Make the app's items private unless another module uses them
status: done
priority: P3
created: "2026-12-02T20:20:47.950302632Z"
updated: "2026-12-02T23:52:58.933816477Z"
tags:
  - frontend
depends_on:
  - duj.vg
  - duj.v3
attempts: 1
---

## Summary
`granit-app` is a binary crate, so `pub` and `pub(crate)` have the same effect, but the rule is "private by default". These items had no caller outside their own file at the time of the review. Check each with a grep first; skip what an earlier task removed or made shared.

## Acceptance Criteria
- [ ] **To private**:
  - `note_view/alerts.rs` `ALERT_TYPES`; `commands.rs` `insert_link`, `toggle_tasks`; `wiki_links.rs` `rank`, `LinkIndex::new`; `save.rs` `LineEnding`; `mod.rs` `apply_theme`; `header.rs` `choose_presentation`, `start_adding_tag`; `review.rs` `step_change`
  - `chat/tasks.rs` `matching_tasks`; `chat/model_picker.rs` `NO_MATCH`; `chat/delete_card.rs` `answer_delete`; `chat/review_card.rs` `reject_all_staged`; `chat/thought.rs` `parse`
  - `resize.rs` `EdgeDrag`, `drag_to`, `finish`; `shortcuts.rs` `GROUPS`, `EDITOR_ACTIONS`, `ShortcutGroup`, `Shortcut`, `groups`; `about.rs` `metadata`; `theme.rs` `MIN_CONTRAST`, `contrast` and what the theme task left `pub`
  - `panels/search.rs` `SearchRows`, `tags.rs` `TagRows`, `todos.rs` `TodoRows`; `explorer/tree_model.rs` `folder_item_id`; `workspace.rs` `SIDEBAR_MAX_WIDTH`, `MIN_MAIN_WIDTH`; `explorer/mod.rs` `Explorer::refresh`; `settings/backup.rs` `BackupPanel::refresh`
- [ ] **`pub(super)` to private**: `find.rs` `step_match`; `links.rs` `accept_completion`; `paste.rs` `block_lines`, `insert_image_links`; `review.rs` `LineKind`, `Row`, the four `on_*_change`.
- [ ] **`pub` to `pub(super)`** (only the module's tests call them): `header.rs` `edit_header`, `toggle_favorite`, `start_title_edit`, `cancel_title_edit`, `commit_title`, `choose_icon`, `toggle_backlinks`, `open_backlink`; `review.rs` `keep_change`, `reject_change`, `keep_all_changes`, `reject_all_changes`; `commands.rs` `select_next`; `find.rs` `replace_all_edit`; `chat/review_card.rs` `keep_all_staged`.
- [ ] `chat/mod.rs:48-49` `pub mod transcript; pub mod wiki_links;` and `explorer/mod.rs:19` `pub mod tree_model` become plain `mod` (with `pub(super)` items where needed).
- [ ] A struct field made `pub` only for a caller's convenience gets a method instead where the sweep meets one.
- [ ] No behaviour change; the compiler's dead-code warnings that the narrowing reveals are resolved by deleting the dead item, not by silencing it. Clippy and `cargo test -p granit-app` pass.