---
id: xmt.g6
title: "feat(server): store backup archives on the server's own disk"
status: done
priority: P1
created: "2026-12-04T17:39:16.161785921Z"
updated: "2026-12-04T18:19:18.595695388Z"
tags:
  - backend
  - docs
depends_on:
  - xmt.f3
attempts: 1
---

## Summary

Replace the S3-compatible object store with files under the data directory. The server receives and serves the encrypted archives itself, through short-lived signed URLs it hands out in place of presigned S3 URLs. After this task the server is one container with one volume, and an unmodified desktop app keeps working.

## Acceptance Criteria

- [ ] `POST /api/v1/backups` returns an `upload_url` on the server's own public origin, and `GET /api/v1/backups/{id}/download` a `download_url` likewise; both carry their own credential (an expiring signature bound to the backup id and the method), because the desktop app sends no bearer token on these requests. Lifetime stays 15 minutes
- [ ] The upload endpoint (HTTP `PUT`) streams the body to a temporary file under the data directory while hashing it, never buffering the archive in memory; it accepts only a body whose size and SHA-256 equal the announced `size_bytes` and `sha256_hex`, then renames the file into place atomically. A mismatch, an oversized body or an aborted request leaves no file behind
- [ ] Uploads are write-once: a second upload for a backup that already has its archive is refused (409)
- [ ] The 1 GiB per-archive limit is enforced while streaming, and the router's default body limit does not reject valid archives
- [ ] The download endpoint streams the file with `Content-Length`; `complete`, `delete` and `list` behave as before (`complete` verifies the stored file; `delete` removes the file and the record)
- [ ] `granit-api` is unchanged apart from doc comments that mention S3; `upload_headers` may be empty. The client in `granit-core/src/backup/` needs no change, and a test drives create, upload, complete, download and delete against the real router
- [ ] New required configuration `PUBLIC_ORIGIN` (for example `https://backup.granit.lhelge.se`), used to build the signed URLs. All `S3_*` variables are gone
- [ ] The URL-signing secret is generated on first start and kept in the data directory, so URLs survive a restart; it is never logged
- [ ] `aws-sdk-s3` and the S3 code and tests are removed; the Dockerfile no longer installs cmake or perl if nothing else needs them
- [ ] `backend/docker-compose.yml` and `backend/Caddyfile` are removed or reduced to the single service; the README shows running the one container with a volume
- [ ] Docs: `backend/README.md` (environment variables, upload integrity, reverse proxy section), `docs/content/wiki/backup-server.md` rewritten for one container, `architecture/backup-and-update.md` where it says "presigned URLs"

## Implementation Notes

- Files: `backend/src/storage.rs` (rewritten: paths, temp files, signing), `backend/src/routes/{mod,backups}.rs`, `backend/src/config.rs`, `backend/src/error.rs`, `backend/Cargo.toml`, `backend/Dockerfile`
- `Storage::stub*` exist for tests of the S3 version; with files, tests use a temporary directory and the stubs go away
- Layout suggestion: `<DATA_DIR>/archives/<backup id>.grnt`, temporary files in `<DATA_DIR>/tmp/` on the same filesystem so the rename is atomic. `backups.object_key` can be dropped or derived from the id
- Signature: HMAC-SHA-256 over method, backup id and expiry; compare in constant time. A request error must not log the URL (its signature is a credential, as on the client side)
- Hash with `sha2` while writing; use `tokio::fs` and the request body stream

## Edge Cases

- Expired or tampered signature: 403 with an `ApiErrorBody`
- Upload for a backup that was deleted meanwhile: 404, no file kept
- Disk full while writing: the temporary file is removed and the request fails with a 5xx
- Leftover temporary files from a crash are removed at startup
- Pending records whose upload never arrived stay listed as `pending` and can be deleted, as today
