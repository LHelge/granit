---
id: duj.8y
title: Name tests after their outcome and fix the ones that cannot fail
status: done
priority: P3
created: "2026-12-02T20:19:57.909595691Z"
updated: "2026-12-02T23:42:32.644775093Z"
tags:
  - backend
  - frontend
depends_on:
  - duj.4n
  - duj.b4
attempts: 1
---

## Summary
The Tests section of `rust.md`: one scenario per test, named after the outcome; a test that asserts nothing or cannot fail counts as missing; no real user directory.

## Acceptance Criteria
- [ ] The 205 tests in `granit-core/src/cave/`, `state.rs`, `config.rs`, `open.rs` and `granit-types/src/` named `test_<function>_<input>` (`test_save_note`, `test_move_note_noop`) are renamed after the outcome (`saving_a_note_writes_its_body`, `moving_a_note_to_its_own_folder_changes_nothing`). The `test_` names in `granit-core/src/markdown/` (`presentation.rs`, `render.rs`) too. Rename only: no body changes in this part.
- [ ] Tests that cannot fail get a real assertion: `granit-app/src/tests.rs:354` `the_quit_key_parses` (assert the binding is in `cx.key_bindings()`), `settings/tests.rs:264` `every_page_draws` (assert the view shows each page, or its error is `None`), `granit-core/src/open.rs:261` (asserts `vector_index().is_none()` on an index never set).
- [ ] `granit-app/src/tests.rs:211` calls `HostOptions::from_environment(false)`, which resolves the real data and config directories: test the `remember_cave` rule through a small pure helper instead.
- [ ] `granit-app/src/backup_tests.rs:633` uses the fixed shared path `temp_dir().join("never-restored")`: a `tempfile::tempdir()`.
- [ ] `granit-core/src/cave/mod.rs:632`, five scenarios in one test, is split by outcome.
- [ ] The test count per crate is the same or higher after the change (state both numbers in the commit body), and all pass.

## Out of scope
Loopback-only tests (`updater/tests.rs`, `present/tests.rs`, `backup_tests.rs:31-50`, `state.rs`) stay: they reach no network outside the machine.