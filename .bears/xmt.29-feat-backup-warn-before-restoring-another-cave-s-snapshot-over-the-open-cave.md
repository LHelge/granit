---
id: xmt.29
title: "feat(backup): warn before restoring another cave's snapshot over the open cave"
status: done
priority: P2
created: "2026-12-04T17:40:07.595830747Z"
updated: "2026-12-04T17:59:12.030724773Z"
tags:
  - frontend
  - docs
attempts: 1
---

## Summary

With one key per computer and backups shared by all of a user's keys, the Backup page lists snapshots of every cave the user backs up. Replacing the open cave with a snapshot of a different cave is almost always a mistake. The app warns about it in the confirmation, and still lets the user go ahead.

## Acceptance Criteria

- [ ] `granit-core` decides whether a snapshot is of the open cave: a function in `granit_core::backup` comparing `BackupInfo::cave_name` with the name the core would send for the open cave (the same `cave_name` derivation `backup_now` uses, not a second one in the app)
- [ ] In the settings' Backup page, the in-place restore confirmation for a snapshot of another cave names both caves and says the open cave will be replaced by a different cave's content; the confirmation for a matching snapshot is unchanged
- [ ] The user can still confirm and the restore then runs as today (the old cave is kept as `<cave>.pre-restore-*`)
- [ ] Restoring to a new folder is unchanged and shows no warning
- [ ] The snapshot list makes the cave of each snapshot easy to tell apart from the open cave's (it already shows the name; snapshots of other caves are marked or dimmed)
- [ ] The disaster restore (no cave open) is unchanged
- [ ] Tests: the core function (same name, different name, case and trailing separators as the derivation defines them) and a `gpui::test` for the two confirmation texts
- [ ] Docs: `docs/content/wiki/backups.md` (restoring, several caves on one server), `architecture/backup-and-update.md` step 1 of the restore flow

## Implementation Notes

- Core: `granit-core/src/backup/run.rs` (`cave_name` at the top of the backup flow) and the module's exports
- App: `granit-app/src/settings/backup.rs` (`REPLACE_ANSWER`, the `window.prompt` confirmation, the snapshot rows around `info.cave_name`)
- Follow `.claude/rules/granit-app.md`; the repo owner is less experienced with GPUI, so keep the change small and explain the UI part in the commit body
- No API, server or config change: the folder name is the only identity a snapshot has. Two caves with the same folder name are not told apart, and a renamed cave folder warns for its older snapshots; both are accepted

## Edge Cases

- A snapshot whose cave name is empty or unusual: treated as another cave (warn)
- The open cave changes between opening the dialog and confirming: the existing `BackupError::CaveChanged` guard still applies
