---
id: duj.9a
title: Hold keys, tokens and passphrases in a Secret type that never prints
status: done
priority: P1
created: "2026-12-02T20:17:13.665262142Z"
updated: "2026-12-02T20:56:47.184987597Z"
tags:
  - backend
  - agent
depends_on:
  - duj.v4
attempts: 1
---

## Summary
`rust.md` now says a secret is held in a `Secret` newtype whose `Debug` prints `[redacted]` and which has no `Display`. Today `#[derive(Debug)]` on `BackupConfig` (`granit-types/src/backup.rs:7`), `ProviderConfig` and `WebSearchConfig` (`granit-types/src/agent.rs:176,397`) prints API keys, `AppConfig` and `ConfigChange` (`granit-core/src/config.rs:60`) print them transitively, and the server's `S3Config`/`ServerConfig` (`backend/src/config.rs:7,13`) print the S3 keys. Nothing logs them today; one `{config:?}` would.

## Acceptance Criteria
- [ ] `granit_types::Secret` wraps a `String`: `Debug` prints `[redacted]`, no `Display`, `Clone`, `PartialEq`, `Default`, `From<String>`, transparent serde (`#[serde(transparent)]`) so `.granit/config.yml` reads and writes exactly as before, and one explicit reader (`expose(&self) -> &str`) plus `is_empty()`.
- [ ] Every API key and token field in `granit-types` is a `Secret` (or `Option<Secret>`): the provider keys, the web-search key, the backup API key. The backup passphrase and the disaster-restore credentials in `granit-core/src/backup/run.rs` (`RestoreRequest`, its hand-written redacting `Debug` at `:211` then becomes a derive) and wherever the app carries them between a settings field and the core.
- [ ] `expose()` is called only where the value is sent or used (building a client, an HTTP header, key derivation) and where a settings field shows it for editing.
- [ ] Tests: `format!("{:?}", config)` of an `AppConfig` with keys set holds none of them; a config file written before this change loads unchanged and round-trips byte for byte in those fields.
- [ ] The server (`granit-server` depends only on `granit-api`, not `granit-types`): `S3Config` and `ServerConfig` drop `Debug` or get a redacting one; do not add a crate dependency for it.
- [ ] Docs: `architecture/core.md` (config) names the type; no wiki change.

## Implementation Notes
- No new dependency: about 30 lines, no `secrecy`/`zeroize`.
- `granit-types` is a shared seam: this is the first of the tasks that change it.
- `BackupConfig::is_configured` and similar helpers use `is_empty()`.
- GPUI settings fields (`granit-app/src/settings/fields.rs`, `settings/agent.rs`, `settings/backup.rs`) read and write these as strings: convert at the field, not deeper.

## Edge Cases
- Test assertion messages that print configs (`agent/mod.rs:1609,1617,2284`) keep working.
- An empty key stays "not configured".
- The derived backup key (`CachedKey`) already has no `Debug`: leave it, it is not a string.