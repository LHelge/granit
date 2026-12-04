---
id: xmt
title: "Epic: A single-container backup server with a web UI, deployed to hoster"
type: epic
status: open
priority: P1
created: "2026-12-04T17:38:47.246254982Z"
updated: "2026-12-04T17:38:47.246254982Z"
tags:
  - backend
  - ci
  - docs
---

## Scope

Rework `granit-server` (`backend/`) from a four-container stack (axum, Postgres, RustFS, Caddy) into one container with one volume, give it a small web UI, and deploy it from the release workflow to the hoster instance at `https://hoster.lhelge.se` as `https://backup.granit.lhelge.se`.

Decisions taken with the repo owner (2026-12-04):

- **Storage**: SQLite for the catalog and plain files for the encrypted archives, both under one data directory (a podman volume on hoster). Postgres, RustFS, Caddy, the compose stack and `aws-sdk-s3` go away.
- **No data migration**: the new server starts empty. Because the database engine changes, the SQLite schema starts as a new migration set; this is the one deliberate exception to "merged migrations are never edited".
- **Wire compatibility**: `granit-api` and the `/api/v1` endpoints keep their shapes, so installed desktop apps work unchanged. `upload_url` and `download_url` become short-lived signed URLs on the server itself.
- **Web UI**: server-rendered with Askama, htmx 4 where it helps, a small hand-written stylesheet. htmx, CSS and any images are vendored in the repository and embedded in the binary; nothing is loaded from a CDN.
- **Login**: GitHub OAuth, restricted to an allowlist of GitHub logins from configuration. Each allowed user has their own keys and backups.
- **Ownership**: backups belong to a user. Every unrevoked API key of that user reaches all of that user's backups (one key per computer). Revoking a key only stops that key.
- **Key management moves to the web UI**: the `create-key`, `list-keys` and `revoke-key` CLI subcommands are removed.
- **Backup list in the web UI**: list and delete. Restore stays in the desktop app.
- **No retention or pruning** for now.
- **Desktop app**: an in-place restore of a snapshot whose cave name differs from the open cave warns, and can still go ahead.
- **Deploy**: on each release tag, from `release.yml`, with GitHub OIDC to hoster's deploy webhook, as the `docs` job already does. The service uses `update = "stop-first"` (SQLite on a volume), so a deploy is a short 503.

Out of scope: retention, quotas, open sign-up, off-site replication of the volume, downloading archives in the browser, a stable cave id.

## Acceptance Criteria

- [ ] `granit-server` runs as one container with one data directory; no Postgres, S3 store or Caddy is needed, and `cargo test -p granit-server` needs no external service
- [ ] An unmodified desktop app can back up, list, restore and delete against the new server
- [ ] A user on the allowlist can sign in with GitHub, create and revoke API keys, and list and delete their backups in the browser; anyone else is refused
- [ ] All web assets are served from the binary
- [ ] A release tag deploys the server to hoster, and `https://backup.granit.lhelge.se` serves it
- [ ] `backend/README.md`, `.claude/rules/backend.md`, `CLAUDE.md` (commands and workspace layout), `architecture/backup-and-update.md` and the wiki pages `backup-server.md` and `backups.md` describe the new server
