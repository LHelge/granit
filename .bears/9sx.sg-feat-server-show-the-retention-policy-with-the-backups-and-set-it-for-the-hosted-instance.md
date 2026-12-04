---
id: 9sx.sg
title: "feat(server): show the retention policy with the backups, and set it for the hosted instance"
status: done
priority: P2
created: "2026-12-04T17:51:08.285659211Z"
updated: "2026-12-04T19:45:25.313221478Z"
tags:
  - backend
  - frontend
  - ci
  - docs
depends_on:
  - 9sx.vv
attempts: 1
---

## Summary

Pruning that happens silently looks like data loss. The web UI's backups page says what the server keeps, and the hoster stack file sets the policy for `backup.granit.lhelge.se`.

## Acceptance Criteria

- [ ] The backups page states the policy in one line: "The newest N backups of each cave are kept" when `RETENTION_KEEP` is set, "Backups are kept until you delete them" when it is not
- [ ] Snapshots are grouped or sortable by cave so that the count per cave is visible, and each cave shows how many snapshots it has out of N
- [ ] `backend/backup.stack.toml` sets `RETENTION_KEEP` (12, about three months of weekly backups, unless the owner picks another number), with a comment
- [ ] Docs: `docs/content/wiki/backups.md` tells the app user that the server may remove old snapshots and that an older state can then no longer be restored; `docs/content/wiki/backup-server.md` describes the line on the page

## Implementation Notes

- The backups page and its template come from `xmt.nk`; the stack file from `xmt.6n`
- The policy reaches the template from the server configuration, not from a second read of the environment
- No `granit-api` change: the desktop app is not told the policy in this epic

## Edge Cases

- A cave with more snapshots than N (the count was lowered, and the cave has not been backed up since): the page shows the real number, for example "15 of 12", without an error
