---
id: xmt.nk
title: "feat(server): list and delete backups in the web UI"
status: done
priority: P2
created: "2026-12-04T17:39:54.814360833Z"
updated: "2026-12-04T19:05:43.328966125Z"
tags:
  - backend
  - frontend
  - docs
depends_on:
  - xmt.cr
attempts: 1
---

## Summary

A backups page in the web UI: the signed-in user's snapshots, and a way to delete one to free disk space. Restoring stays in the desktop app.

## Acceptance Criteria

- [ ] Backups page (signed-in only) lists the user's backups newest first: cave name, date, size in a readable unit, state (pending or complete) and the name of the key that created it
- [ ] The page shows the total number of snapshots and their total size
- [ ] Deleting a snapshot asks for confirmation, removes the archive file and the record through the same code path as `DELETE /api/v1/backups/{id}`, and updates the list (htmx, with a plain form post as fallback)
- [ ] A user sees and can delete only their own backups (tested with two users)
- [ ] An empty state explains how to make the first backup (create a key, enter it in Granit's Settings → Backup)
- [ ] There is no download or restore in the browser
- [ ] Docs: `docs/content/wiki/backup-server.md` and `backend/README.md` mention the page

## Implementation Notes

- New page and template under `backend/src/web/` and `backend/templates/`; reuse the listing and deletion logic of `backend/src/routes/backups.rs` by moving it into functions both the API and the page call, not by copying the queries
- Navigation between Keys and Backups lives in the base layout from the sign-in task
- Dates are rendered in UTC with the timezone stated, or localised in the browser with a small script; no date library

## Edge Cases

- Deleting a snapshot that the desktop app deleted meanwhile: the row disappears without an error page
- A pending snapshot (upload never finished) can be deleted
- Many snapshots: the page stays usable at a few hundred rows without pagination
