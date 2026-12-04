---
id: xmt.f3
title: "refactor(server): keep the snapshot catalog in SQLite"
status: done
priority: P1
created: "2026-12-04T17:38:59.680421068Z"
updated: "2026-12-04T18:01:55.975829117Z"
tags:
  - backend
  - ci
attempts: 1
---

## Summary

Replace Postgres with SQLite in `granit-server`. The database is a file in a data directory, so the server needs no database service, and its tests and CI run without one. Behaviour of the API is unchanged; archives still go to S3 in this task.

## Acceptance Criteria

- [ ] `sqlx` uses the `sqlite` feature instead of `postgres`; the pool opens `<DATA_DIR>/granit.db` (created if missing) with WAL journal mode, foreign keys on and a busy timeout
- [ ] New configuration `DATA_DIR` (default `/data`), read in `config.rs`; `DATABASE_URL` is no longer read at runtime
- [ ] The Postgres migrations are replaced by a fresh, reversible SQLite migration set with the same tables (`api_keys`, `backups`); migrations still run at startup
- [ ] Every query and the key CLI (`cli.rs`) work on SQLite; ids stay UUIDs and timestamps stay UTC on the wire (`granit-api` unchanged)
- [ ] `cargo test -p granit-server` passes with no `DATABASE_URL` and no external service (tests use a temporary or in-memory database)
- [ ] `.sqlx/` is regenerated for SQLite with `cargo sqlx prepare`, and offline builds (`SQLX_OFFLINE=true`) still work
- [ ] CI (`.github/workflows/ci.yml`) drops the Postgres service container; `.githooks/pre-push` runs the server tests if they are now cheap enough, else is left as is
- [ ] `backend/docker-compose.yml` loses the `postgres` service and mounts a volume at `/data`; the image creates `/data` owned by the user the server runs as
- [ ] Docs: `.claude/rules/backend.md` (no Postgres; note the new migration set), `CLAUDE.md` build commands, `backend/README.md`, and the Postgres rows and backup advice in `docs/content/wiki/backup-server.md`

## Implementation Notes

- Files: `backend/Cargo.toml`, `backend/src/{main,config,cli,auth,error}.rs`, `backend/src/routes/{mod,backups}.rs`, `backend/migrations/`, `backend/.sqlx/`, `backend/Dockerfile`
- `AppCtx.db` becomes `SqlitePool`. Postgres-only SQL to replace: `gen_random_uuid()` (generate ids in Rust), `now()`, `TIMESTAMPTZ`, `BYTEA`, `$n` placeholders are fine in sqlx-sqlite
- The engine switch is why the migration set starts over: the epic records this as the one exception to "merged migrations are never edited". No deployed data is carried over
- `cargo sqlx prepare` needs a `DATABASE_URL` pointing at a SQLite file at development time only; document the command

## Edge Cases

- Data directory missing or not writable: the server fails at start with a `ServerError::Config` naming the path
- Concurrent requests during an upload completion must not fail with `SQLITE_BUSY` (busy timeout, short write transactions)
