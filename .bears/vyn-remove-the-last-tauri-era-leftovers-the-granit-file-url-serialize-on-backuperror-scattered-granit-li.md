---
id: vyn
title: "Remove the last Tauri-era leftovers: the granit:// file URL, Serialize on BackupError, scattered .granit literals"
status: open
priority: P3
created: "2026-12-02T21:41:47.771345795Z"
updated: "2026-12-02T21:41:47.771345795Z"
tags:
  - backend
---

## Summary
Found while implementing epic duj (q8, mf), outside their task lists:
- `urls::cave_file_url` and the `granit://` route are no longer built on any production path: the present server always passes `with_image_url_prefix`, so only tests use them, and the `None` branch of `ImageBase::url_prefix` with them. (duj.b4 lists `cave_file_url` as staying; re-check after it lands.)
- `impl serde::Serialize for BackupError` (`granit-core/src/backup/mod.rs`) looks unused, a leftover of the Tauri app (the same impl on `CaveError` and the derives on `AgentError`/`ConfigError` are already gone).
- `".granit"` and `"embeddings.bin"` are spelled out in `agent/vectordb.rs` and in several `cave/` joins; `backup/mod.rs` has a `GRANIT_DIR` constant. One crate-wide constant (or `Cave` method) for the cave's folder.

## Acceptance Criteria
- [ ] Each item is removed or unified after a grep across the workspace confirms no production caller; tests that only exercised removed code go with it.
- [ ] clippy and tests pass; docs (`architecture/core.md`, `presentations.md`) follow.