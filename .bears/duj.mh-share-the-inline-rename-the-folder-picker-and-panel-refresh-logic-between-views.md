---
id: duj.mh
title: Share the inline rename, the folder picker and panel refresh logic between views
status: done
priority: P3
created: "2026-12-02T20:19:57.874129884Z"
updated: "2026-12-02T22:28:54.065663522Z"
tags:
  - frontend
depends_on:
  - duj.zg
attempts: 1
---

## Summary
Logic copied between views in `granit-app/src/`. Each has three or more users, so sharing is within the rule ("do not abstract over two similar cases").

## Acceptance Criteria
- [ ] **Inline rename**, copied three times (`explorer/mod.rs:107-111,479-491,541-590`, `panels/templates.rs:48-52,138-150,169-207`, `panels/agent_files.rs:107-112,237-249,277-322`): one `InlineRename<K>` in `panels/mod.rs` holding the key, the input and the subscription, with `start(key, name, on_commit, window, cx)` and `take_new_name(&self, cx) -> Option<String>` (trim, skip if empty or unchanged). The byte-identical `report<T>(&mut self, action, Result<T, CaveError>) -> Option<T>` in the same three files becomes one `panels::report`.
- [ ] **Folder picker**, three times (`workspace.rs:1111-1139`, `disaster_restore.rs:190-220`, `settings/backup.rs:419-451`): one `pick_folder(prompt, cx) -> Task<Option<PathBuf>>` (e.g. in `host.rs`); each view keeps only its "one picker at a time" flag.
- [ ] **Stale tracking**, five times (`panels/favorites.rs:42-66`, `search.rs:251-274`, `tags.rs:184-211`, `todos.rs:249-268`, `calendar.rs:103-119`): a small `Freshness { visible, stale }` in `panels/mod.rs` with `show(&mut self, visible) -> bool` and `changed(&mut self) -> bool`, both meaning "refresh now".
- [ ] `review_ops::pending_slugs(cx) -> HashSet<String>` and `pending_count(cx)` replace the three hand-written collects (`explorer/mod.rs:221`, `favorites.rs:77`, `search.rs:243`) and the two `.len()` uses (`workspace.rs:866,1252`).
- [ ] `settings/mod.rs:208-216` vs `220-231` (`flush_prompt`, `flush_on_release`) share one `write_pending_prompt`; `Workspace::save_before_switch` and the `before_install` closure (`workspace.rs:802-811`, `963-968`) share one pre-switch save helper.
- [ ] Rows built for a delegate by a free function (`panels/search.rs:56` `search_rows`, `tags.rs:40`, `todos.rs:44`) become methods on the delegate (`SearchRows::set_results`, `TagRows::rebuild`, `TodoRows::rebuild`), so panels stop reaching into `delegate_mut().rows`.
- [ ] Rename (Enter, Escape, blur, empty name, unchanged name, a failing rename showing its error), picker and panel-visibility behaviour is unchanged: `explorer/tests.rs`, `panels/tests.rs`, `settings/tests.rs`, `sidebar_tests.rs` pass.
- [ ] Docs: `architecture/app-workspace.md`.

## Implementation Notes
- GPUI: subscriptions must stay owned by the view that created them (dropping one silently stops the events); `InlineRename` holds its `Subscription` and the view holds the `InlineRename`. Be explicit in the commit body about anything that changed in focus handling.