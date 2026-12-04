---
id: xmt.tj
title: "fix(server): shut down cleanly when the container is stopped"
status: done
priority: P1
created: "2026-12-04T19:18:07.781675573Z"
updated: "2026-12-04T19:26:15.456895837Z"
tags:
  - backend
  - ci
depends_on:
  - xmt.6n
attempts: 1
---

## Summary

Found while implementing `xmt.6n`: `granit-server` runs as PID 1 in its container with no signal handling, so it never stops on SIGTERM. With `update = "stop-first"`, every hoster deploy waits the full stop timeout (10 s by default) and then kills the server with SIGKILL, cutting any request in flight without warning. The server should stop on SIGTERM and SIGINT: refuse new connections, let requests in flight finish within a bounded time, close the database, and exit 0.

## Acceptance Criteria

- [ ] On SIGTERM or SIGINT the server stops accepting connections, lets in-flight requests finish, closes the SQLite pool (so the WAL is checkpointed) and exits with status 0
- [ ] The wait for in-flight requests is bounded by a grace period; when it runs out the server exits anyway, and an upload that was cut leaves no file in `archives/` (the existing temp-file guard and the startup sweep of `tmp/` cover it; a test shows an aborted upload leaves nothing behind after shutdown and restart)
- [ ] The grace period is a constant with a doc comment, chosen below the stack's stop timeout; `backend/backup.stack.toml` sets `stop_timeout` explicitly to a value above it, with a comment tying the two together
- [ ] A shutdown and its reason are logged once (signal received, how many requests were waited for if that is cheap to know, clean exit or grace period elapsed)
- [ ] Idle keep-alive connections do not hold the shutdown open for the whole grace period
- [ ] Tests: the serve loop ends when the shutdown future resolves and a request in flight completes first; a request still running at the end of the grace period does not keep the process alive. Trigger the shutdown through an injectable future, not a real signal
- [ ] Verified by hand once with the container: `podman stop` (or `docker stop`) returns promptly and the container's exit code is 0
- [ ] Docs: `backend/README.md` (what a stop does, and that a transfer in progress during a deploy fails and is retried by backing up again), `architecture/backup-and-update.md` if the reason for the grace period value belongs there

## Implementation Notes

- `backend/src/main.rs` (`serve`); tokio's `signal` feature is already enabled in `backend/Cargo.toml`
- `axum::serve(...).with_graceful_shutdown(...)` waits for connections to finish; wrap it so the grace period bounds the wait
- hoster's `stop_timeout` is documented at https://docs.hoster.lhelge.se/wiki/stack-format/ (default 10 s)
- A 1 GiB transfer cannot finish inside any sensible stop timeout; the aim is a clean exit and no half-written state, not finishing every upload

## Edge Cases

- A second signal during the grace period exits at once
- A signal before the listener is bound exits cleanly
