---
id: 9sx.vv
title: "feat(server): keep only the newest snapshots of each cave"
status: done
priority: P2
created: "2026-12-04T17:50:53.120474791Z"
updated: "2026-12-04T19:33:47.703911448Z"
tags:
  - backend
  - docs
depends_on:
  - xmt.6n
attempts: 1
---

## Summary

A server setting for how many complete snapshots of a cave to keep. When a backup completes, the server deletes that cave's older complete snapshots beyond the count, archive file and record both.

## Acceptance Criteria

- [ ] New optional configuration `RETENTION_KEEP` (a positive integer). Not set: nothing is ever pruned. `0`, a negative number or a non-number is a `ServerError::Config` at start, naming the variable
- [ ] After `POST /api/v1/backups/{id}/complete` succeeds, the server removes the complete snapshots of the same user and the same `cave_name` beyond the newest `RETENTION_KEEP`, oldest first, through the same deletion code path as `DELETE /api/v1/backups/{id}`
- [ ] The snapshot that just completed is never removed, whatever the clocks say (ordering by completion time with the id as tie-break)
- [ ] Only complete snapshots are counted and removed; pending ones are left alone
- [ ] Snapshots of other caves and of other users are untouched (tested with two caves and two users)
- [ ] A failure while pruning does not fail the completion the desktop app is waiting for: the backup stays complete, the failure is logged, and the next completed backup prunes again
- [ ] A repeated `complete` for an already complete backup (it is idempotent) does not prune more than the policy allows
- [ ] Each removal is logged with the cave name and snapshot id
- [ ] Docs: `backend/README.md` (the variable, what is pruned and when), `docs/content/wiki/backup-server.md`

## Implementation Notes

- Files: `backend/src/config.rs`, `backend/src/routes/backups.rs` (`complete`), and the shared listing/deletion functions the web UI task of `xmt` introduced
- A newtype for the count (constructed only from a valid positive integer) fits `.claude/rules/rust.md`
- No migration is needed: the policy is configuration, and the query is over existing columns
- "Same cave" is the pair (user, `cave_name`): the folder name is the only identity a snapshot has

## Edge Cases

- Lowering `RETENTION_KEEP` takes effect per cave at that cave's next completed backup, not at server start: a cave that is no longer backed up keeps its snapshots until deleted by hand. Say so in the docs
- Two backups of one cave completing at the same moment: neither removes the other's new snapshot, and the count ends within the limit after the later one
- An archive file already missing on disk while its record is pruned: the record is removed and the event logged
