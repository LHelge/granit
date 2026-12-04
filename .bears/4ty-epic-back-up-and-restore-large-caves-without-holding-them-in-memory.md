---
id: 4ty
title: "Epic: Back up and restore large caves without holding them in memory"
type: epic
status: open
priority: P2
created: "2026-12-04T17:51:08.316185835Z"
updated: "2026-12-04T17:51:08.316185835Z"
tags:
  - backend
  - frontend
  - docs
---

## Scope

Today a backup holds the whole cave in memory about three times: the tar+zstd archive is built in a `Vec<u8>`, encrypted in one XChaCha20-Poly1305 call into a second one, and handed to the HTTP client as the body. A restore does the same in reverse. With images in caves, an archive near the 1 GiB limit needs gigabytes of RAM. This epic makes both directions stream, so memory stays at a few megabytes whatever the cave size.

Decisions taken with the repo owner (2026-12-04):

- Stream end to end: pack, compress and encrypt in chunks into a temporary file, upload from the file; download to a file, decrypt and unpack in chunks
- **No support for the old container format.** Backups are not in real use yet and the reworked server (`xmt`) starts empty, so the chunked format replaces the current one and keeps format version 1. There is no reading code for the old layout and no migration
- The 1 GiB per-archive limit stays
- Runs after epic `xmt`

Out of scope: storing attachments once across snapshots, resumable or multipart uploads, upload progress in bytes, raising the size limit, any server or `granit-api` change (the server already streams after `xmt`).

## Acceptance Criteria

- [ ] Backing up and restoring a cave of several hundred megabytes keeps the app's memory use roughly flat (a test with a bounded-memory design, not a measured number in the docs)
- [ ] No plaintext of the cave is ever written outside the cave or the restore target: temporary files hold ciphertext only
- [ ] A wrong passphrase, a truncated archive and a tampered archive are each refused, and none leaves a half-restored cave in place
- [ ] The public surface of `granit_core::backup` (the `CoreState` flows, stages, request and result types) is unchanged for the app, apart from what the tasks name
- [ ] `architecture/backup-and-update.md`, the `//!` docs of the backup modules and the wiki page `backups.md` describe the format and the temporary files
