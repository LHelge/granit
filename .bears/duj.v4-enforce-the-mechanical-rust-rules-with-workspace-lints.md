---
id: duj.v4
title: Enforce the mechanical Rust rules with workspace lints
status: done
priority: P1
created: "2026-12-02T20:16:06.035636642Z"
updated: "2026-12-02T20:33:58.889095297Z"
tags:
  - ci
  - backend
  - frontend
attempts: 1
---

## Summary
`rust.md` forbids `unsafe`, `dbg!`, `todo!`, `print!`/`println!`, `unwrap`/`expect` outside tests and `#[allow]`, but no `[lints]` table exists, so only review enforces it. Add one for the workspace and clear what it finds.

## Acceptance Criteria
- [ ] The root `Cargo.toml` has `[workspace.lints]` and every crate has `[lints] workspace = true`: `unsafe_code = "forbid"`; clippy `dbg_macro`, `todo`, `unimplemented`, `print_stdout`, `print_stderr`, `unwrap_used`, `expect_used`, `allow_attributes`, `allow_attributes_without_reason` at `warn` (CI's `-D warnings` makes them errors).
- [ ] A `clippy.toml` allows `unwrap`, `expect` and printing in tests (`allow-unwrap-in-tests`, `allow-expect-in-tests`, `allow-print-in-tests`), so test code is untouched.
- [ ] The server's CLI output in `backend/src/cli.rs` and `main.rs` and `granit-app/build.rs` carry `#[expect(clippy::print_stdout, reason = "…")]` (or `print_stderr`) on the smallest item.
- [ ] Each of the 20 panic sites outside tests is removed, or kept with `#[expect(clippy::expect_used, reason = "…")]` where it states an invariant that cannot fail (start-up failures in `main.rs:104` and `runtime.rs:36`, the embedded `themes.json`):
  - removed by restructuring: `cave/folders.rs:357` (bare `unwrap`: use `filter_map` on `strip_prefix`), `explorer/tree_model.rs:99` (`unreachable!`: return the children from one `find_map` or `last_mut`), `clipboard.rs:81` (`get_or_insert`-style), `backup/run.rs:338`, `backup/archive.rs:73`, `backup/crypto.rs:262,272` (return `BackupError::Decrypt`), `markdown/render.rs:358`, `theme.rs:152`;
  - `markdown/passages.rs:145-215` (nine `expect`s on a stack): restructure so the root is not in the stack, or one `#[expect]` on the function.
- [ ] The two hidden allows become `expect` or go: `updater/mod.rs:242` (`#[cfg(any(target_os = "macos", test))]` on `bundle_of`) and `note_view/mod.rs:250` (delete `Reveal::Offset`, built only in a test, and the attribute).
- [ ] The measurement tests that only print (`agent/vectordb.rs:1209` `measure_passage_index`, `note_view/diagrams.rs:246` `dump_diagrams`) move to `examples/` of their crate or are deleted; `markdown/links.rs:748` loses its `eprintln!` and is renamed for what it asserts.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes (with `SQLX_OFFLINE=true`).
- [ ] Docs: the Lints bullet of `.claude/rules/rust.md` says the table enforces it.

## Implementation Notes
- This is the first task to touch `Cargo.toml`; later tasks that add a dependency depend on it.
- If `markdown/render.rs:358` sits in code that the "remove the Tauri reader's HTML path" task deletes, an `#[expect]` is enough here.

## Edge Cases
- `expect_used` also fires in `build.rs` files and in `#[cfg(test)]` helpers outside `#[test]` functions: the `clippy.toml` switches cover modules under `#[cfg(test)]`; check `granit-app/src/tests.rs` helpers.