---
id: 9sx
title: "Epic: The backup server keeps a bounded number of snapshots per cave"
type: epic
status: done
priority: P2
created: "2026-12-04T17:50:41.996012299Z"
updated: "2026-12-04T19:45:25.314764749Z"
tags:
  - backend
  - docs
---

## Scope

Every backup is a full copy of the cave, images included (zstd does not shrink PNG or JPEG), and after epic `xmt` the archives sit on the VPS disk. The server therefore prunes: it keeps the newest N complete snapshots of each cave and deletes older ones.

Decisions taken with the repo owner (2026-12-04):

- Retention on the server, not deduplication: snapshots stay full copies, so disk use is bounded at N times the cave size
- The 1 GiB per-archive limit stays as it is
- Runs after epic `xmt` (SQLite and filesystem server, web UI)

Choices made while planning, open to change: the count is one server-wide setting (not per user or per cave), and when it is not set nothing is pruned, so an upgrade never deletes data by itself.

Out of scope: storing attachments once across snapshots, time-based policies (daily/weekly/monthly tiers), quotas, any desktop app change.

## Acceptance Criteria

- [ ] With retention set to N, a cave never has more than N complete snapshots on the server after a backup completes
- [ ] The newest snapshot is never the one removed, and another user's or another cave's snapshots are never touched
- [ ] The web UI states the policy where the user looks at their backups
- [ ] The hoster stack sets the policy for `backup.granit.lhelge.se`
- [ ] `backend/README.md` and the wiki pages `backup-server.md` and `backups.md` explain the policy and what it means for restoring
