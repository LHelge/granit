---
id: duj.ps
title: Give backup errors typed sources
status: done
priority: P2
created: "2026-12-02T20:17:13.702128035Z"
updated: "2026-12-02T21:07:26.862015443Z"
tags:
  - backend
depends_on:
  - duj.eh
attempts: 1
---

## Summary
`BackupError` (`granit-core/src/backup/mod.rs:34-83`) flattens typed errors into `Io(String)` and `Http(String)` through hand-written `From` impls. `Io` also carries what is not I/O: a `spawn_blocking` join failure (`run.rs:95`), "cave has no parent directory" and "restore staging path already exists" (`restore.rs:66,69,77`).

## Acceptance Criteria
- [ ] `Io(#[from] std::io::Error)`; `Http` holds the `reqwest::Error` with its URL stripped (the conversion from the "presigned URLs" task stays the only way in: a hand-written `From` calling `without_url()` is right here, say why in a comment); `Task(#[from] tokio::task::JoinError)` as `UpdateError` has; a dedicated variant for the staging-path cases.
- [ ] The `map_err`s that only stringified a source are gone; those in `crypto.rs` that deliberately collapse crypto errors into `Encrypt`/`Decrypt`/`UnsupportedKdfParams` stay.
- [ ] Messages stay in the user's terms and hold no URL, key or passphrase; the test from the presigned-URL task still passes.
- [ ] The app compiles unchanged where it only calls `to_string()`; where it needed `Clone`/`PartialEq` on the error, convert at the event boundary in `backup_ops.rs`.
- [ ] Docs: `architecture/backup-and-update.md` if it lists the error's variants.