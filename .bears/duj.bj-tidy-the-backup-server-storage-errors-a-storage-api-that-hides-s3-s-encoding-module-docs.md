---
id: duj.bj
title: "Tidy the backup server: storage errors, a storage API that hides S3's encoding, module docs"
status: done
priority: P2
created: "2026-12-02T20:17:13.720141035Z"
updated: "2026-12-02T20:50:00.275637174Z"
tags:
  - backend
depends_on:
  - duj.v4
attempts: 1
---

## Summary
Bring `backend/src/` (crate `granit-server`) in line with the rules. No API or migration change: installed clients keep working.

## Acceptance Criteria
- [ ] `ServerError::Config(String)` (`error.rs:17`) no longer carries a migration failure, a bind failure and an `axum::serve` failure (`main.rs:49,57,71,75`): add `Migrate(#[from] sqlx::migrate::MigrateError)` and an I/O or `Bind { addr, source }` variant; `Config` stays for missing environment variables.
- [ ] `storage.rs` has its own `StorageError`, joined as `ServerError::Storage(#[from] StorageError)`; the six `map_err(|e| ServerError::S3(e.to_string()))` (`storage.rs:129,150,160,197,220,247`) become `?`; an `InvalidDigest` variant maps to 400 instead of `storage.rs` returning the HTTP-level `BadRequest`.
- [ ] Handlers no longer know S3 wants base64: `presign_put(key, size_bytes, sha256_hex)` converts inside, a `Storage::holds(key, size_bytes, sha256_hex) -> Result<bool, _>` replaces the handler's `head_object` comparison (`routes/backups.rs:58,69,113-117`), `checksum_sha256` and `StoredObject` become private; `presign_get` returns a named type like `SignedUpload`, not a bare tuple.
- [ ] The log filter's `tower_http=info` directive (`main.rs:93`) goes: there is no `tower-http` dependency or trace layer.
- [ ] Every file in `backend/src/` has a `//!` (all eight lack one), and `ServerConfig::from_env` (which variables, which defaults), `SignedUpload`, `hash_token` get a `///`.
- [ ] `routes/backups.rs:272` `rejects_missing_invalid_and_revoked_keys` is split into one test per outcome.
- [ ] `SQLX_OFFLINE=true cargo clippy -p granit-server -p granit-api --all-targets -- -D warnings` passes; `.sqlx/` is regenerated with `cargo sqlx prepare` only if a query changed (none should).
- [ ] Docs: `backend/README.md` if it names the error or the environment variables differently.

## Edge Cases
- Internal error detail stays in the server log only; responses keep their generic message and status codes exactly.
- `cargo test -p granit-server` needs `DATABASE_URL` (see `backend/README.md`).