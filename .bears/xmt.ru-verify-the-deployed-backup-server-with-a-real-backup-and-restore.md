---
id: xmt.ru
title: Verify the deployed backup server with a real backup and restore
status: open
priority: P1
created: "2026-12-04T17:40:34.612434709Z"
updated: "2026-12-04T17:40:34.612434709Z"
tags:
  - manual
depends_on:
  - xmt.b7
  - xmt.29
---

## Summary

After the first release that deploys the server, check the whole chain by hand on the live instance.

## Acceptance Criteria

- [ ] The release's `backend-image` job deployed, and `https://backup.granit.lhelge.se/healthz` answers over HTTPS
- [ ] Signing in with GitHub works; a GitHub account that is not on the allowlist is refused
- [ ] A key created in the web UI works in Granit (Settings → Backup): Back up now, the snapshot appears in the app and on the Backups page
- [ ] Restore to a new folder works from that snapshot
- [ ] A second key (as for a second computer) lists and restores the same snapshot; revoking the first key stops it and leaves the snapshot
- [ ] Restoring another cave's snapshot over the open cave shows the warning
- [ ] Deleting a snapshot on the Backups page removes it from the app's list
- [ ] The largest real cave uploads through hoster's proxy without a size or timeout error
- [ ] A redeploy (a second release, or a manual redeploy in hoster) keeps keys and snapshots: the volume persists
- [ ] Decide how the volume itself is backed up (`podman volume export hoster-granit-backup-<volume>` on the VPS, see https://docs.hoster.lhelge.se/wiki/backup/), or accept that the server is the only second copy
