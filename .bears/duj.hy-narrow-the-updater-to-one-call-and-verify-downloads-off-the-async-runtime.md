---
id: duj.hy
title: Narrow the updater to one call and verify downloads off the async runtime
status: done
priority: P2
created: "2026-12-02T20:17:13.737701346Z"
updated: "2026-12-02T21:24:06.254376501Z"
tags:
  - backend
depends_on:
  - duj.v4
attempts: 1
---

## Summary
The app uses `Updater::for_this_app`, `Updater::update`, `launch_installer`, `pending_notes`, `PendingNotes`, `PendingUpdate`, `InstalledUpdate`, `UpdateOutcome` and `UpdateError`. Everything else in `granit-core/src/updater/` is `pub` but used only in the module and its `tests.rs`, and the `check` → `download` → `install` sequence is exposed beside `update`. `verify_signature` also hashes the whole downloaded artifact (tens of megabytes) inside `async fn download` (`updater/mod.rs:402`).

## Acceptance Criteria
- [ ] Signature verification runs inside `spawn_blocking` (the one `install` already uses at `:412`, or its own).
- [ ] Private (the child test module still sees them): `Manifest`, `PlatformAsset`, `Release`, `parse_version`, `verify_signature`, `current_install`, `platform_key`, `UpdaterConfig`, `Install`, `MANIFEST_URL`, `PUBLIC_KEY`, `NO_RELEASE_NOTES`, `Updater::{new, install_target, check, download, install}`; in `install.rs`, `replace_bundle`, `replace_app_image`, `stage_installer` are `pub(super)`. `Manifest::parse`, a one-line `serde_json` wrapper, is inlined.
- [ ] Consider typestate for the sequence (rule: "typestate where the order of calls matters"): `check` returns a `Release`-like value whose `download()` returns a verified download whose `install()` consumes it, so an unverified artifact cannot be installed. Do it if it reads plainly with the three steps private; otherwise leave them as private methods and say so in the commit body.
- [ ] `UpdateError::Signature(String)` and `decode_base64_text -> Result<String, String>` (`:86,170-188`) become typed: e.g. `SignatureEncoding(#[from] base64::DecodeError)`, `Signature(#[from] minisign_verify::Error)`; the five `map_err` go.
- [ ] `UpdateError`, `Updater::new` (fails on an unparsable current version) and `PendingNotes::None` have a `///`.
- [ ] The updater still speaks the Tauri updater's manifest format: no wire change. All `updater/tests.rs` pass.
- [ ] Docs: `architecture/backup-and-update.md`.