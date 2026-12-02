---
id: duj.zg
title: Return typed errors from the app's operations
status: done
priority: P2
created: "2026-12-02T20:19:03.342120702Z"
updated: "2026-12-02T21:58:24.314730906Z"
tags:
  - frontend
depends_on:
  - duj.ng
  - duj.ps
  - duj.9a
  - duj.76
attempts: 1
---

## Summary
The app's ops modules return `Result<_, String>` and flatten errors with `.to_string()` at the first step: `config_ops.rs` (7 functions: lines 112, 153, 206, 234, 267, 310, 324), `agent_ops.rs` (8), `backup_ops.rs` (5), `settings/mod.rs` (4), `clipboard.rs` (2), and one each in `review_ops.rs:132`, `workspace.rs:802`, `updates.rs:206`, `cave_ops.rs:50`; also `OpenCaveError::Refused(String)` and `ConfigSaveFailed(pub String)`.

## Acceptance Criteria
- [ ] `config_ops`: every `map_err(|err| err.to_string())` (115, 169, 210, 243, 277) converts a `CaveError`; the functions return `Result<_, CaveError>` and use `?`. `update_config` and `update_config_quietly`, which share a body except for the event, use one private `save_change`.
- [ ] `backup_ops`: one `BackupOpsError { Settings(#[from] CaveError), Backup(#[from] BackupError), Task(#[from] JoinError) }`; the three identical `match handle.await` blocks in `list`, `delete`, `set_passphrase` go.
- [ ] `clipboard.rs`: a `ClipboardError` with `#[from] arboard::Error` and `#[from] image::ImageError` (lines 79, 84, 89, 97, 237-241, 263, 272).
- [ ] `agent_ops`: an `AgentOpsError`; "Provider index {index} out of range" (`:41`) becomes a variant with a message in the user's terms.
- [ ] `OpenCaveError::Refused` wraps the typed error.
- [ ] `last_cave.rs:20-27` `LastCaveError` and `updates.rs:49-93` `PendingUpdateError` are the same enum with messages ("IO error: {0}", "JSON error: {0}") that do not say what failed: one shared small JSON-file store type with `load`/`save`/`clear` used by `LastCaveStore` and `PendingUpdateStore`, with messages like "Could not read {file}: …". `updates.rs:95,103` `read_json<T>`/`write_json<T>`, generic with one use each, fold into it.
- [ ] Views call `.to_string()` only where they set the error line they draw; every message a user saw before reads the same or better. Events that must be `Clone` carry the text, converted at the emit.
- [ ] No backup passphrase, key or presigned URL reaches an error or log.
- [ ] Existing settings, backup and workspace tests pass.
- [ ] Docs: `architecture/app.md` (the ops modules' error convention).

## Implementation Notes
- Wide but mechanical; call sites are in `settings/`, `chat/` and `workspace.rs`. The save path of the note view has its own task.
- GPUI: no change to what views render or when; only the types that carry errors.