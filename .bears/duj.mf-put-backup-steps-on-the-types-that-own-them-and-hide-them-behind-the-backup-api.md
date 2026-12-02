---
id: duj.mf
title: Put backup steps on the types that own them and hide them behind the backup API
status: done
priority: P2
created: "2026-12-02T20:17:51.893518650Z"
updated: "2026-12-02T21:28:40.609639747Z"
tags:
  - backend
depends_on:
  - duj.ps
  - duj.9a
attempts: 1
---

## Summary
`granit-core/src/backup/` re-exports its internal steps as `pub`, and `crypto.rs` is nearly all free functions over `&CachedKey` and `&ParsedContainer` whose doc comments tell the caller the order ("check `key_matches` first", `crypto.rs:300-302`; `restore.rs:30-31` then parses the header twice). The app uses only `backup_now`, `restore_backup`, `list_backups`, `delete_backup`, `set_cave_passphrase`, `cave_has_key`, `RestoreRequest`, `BackupError`, `BackupInfo`, `BackupState` and the guard types.

## Acceptance Criteria
- [ ] **Narrow API**: `backup/mod.rs:21-30` stops re-exporting `pack_cave`, `encrypt`, `has_key_file`, `load_key`, `set_passphrase`, `restore_in_place`, `restore_to_new_dir`, `verify_and_decrypt`, `BackupApi`, `BackupApiClient`, `backup_cave`, `restore_with`; `run` becomes a private `mod` (`resolve_credentials`, `connect` with it); inner items are `pub(crate)` or private.
- [ ] **Methods and typestate in `crypto.rs`** (`:147,156,211,224,254,279,295,303`): `CachedKey::load(granit_dir)`, `CachedKey::encrypt(&self, plaintext)`; `impl FromStr for CachedKey` replaces `parse_key_file`; `impl TryFrom<&[u8]> for ParsedContainer` replaces `parse_container`. Decryption is a sequence, so shape it as one: a parsed container is the only thing that can be decrypted, and one call answers "does this key fit" and decrypts (e.g. `CachedKey::decrypt(&self, &ParsedContainer) -> Result<Option<Vec<u8>>, _>`, `None` when salt or parameters differ), replacing `key_matches` + `decrypt_with_cached`. The header is parsed once per restore.
- [ ] **Key-file format once**: the `format!` at `crypto.rs:117-124`, `341-348` (test helper) and `541-548` (test) becomes one private `CachedKey` writer, not `Display` (the key must not reach a log through `{}`).
- [ ] **One source for the exclusion**: `archive.rs:14` builds `".granit/backup.key"` from `crypto::KEY_FILE_NAME`; the `.granit` join in `run::granit_dir` and `restore.rs:86` is one helper. A test archives a cave with a key file and asserts the key is not in the archive (keep the existing one if it does this).
- [ ] **On `CoreState`**: the host-facing functions in `run.rs:111-284` that take `state: &CoreState` first move into the `impl CoreState` block that already holds `backup_guard` (`:61`), or keep their place with a doc line giving the reason. `connect(config)` (`:85`) becomes `BackupApiClient::from_config` or `TryFrom<&BackupConfig>`; `backup_now` (`:151-154`) calls `resolve_credentials` instead of repeating it.
- [ ] `archive.rs:60` `append_dir<W: Write>` takes the one writer type it is called with.
- [ ] **Missing failure test**: an archive holding a `..` entry, an absolute path and a symlink out is unpacked by `restore_to_new_dir` and `restore_in_place` and nothing appears outside the target (the trick is in `updater/tests.rs:486-513`).
- [ ] Multi-scenario tests are split by outcome: `restore.rs:126`, `run.rs:799`, `crypto.rs:473`.
- [ ] `///` on what stays public and is not obvious: `BackupApiClient::new` if still visible, `MIN_PASSPHRASE_LEN` (counts chars), `KdfParams` fields.
- [ ] Docs: `architecture/backup-and-update.md` for the renamed entry points; `granit-app/src/backup_ops.rs` call sites follow.

## Edge Cases
- The container format and the key-file format on disk do not change: an existing backup restores and an existing key file loads (tests exist; keep them).
- `BackupApi` stays a trait: `FakeApi` in `run.rs:386` is its test seam.
- No error or log gains key material.