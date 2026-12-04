---
id: 4ty.w6
title: "feat(backup): back up a large cave without holding it in memory"
status: done
priority: P2
created: "2026-12-04T17:51:40.696617221Z"
updated: "2026-12-04T18:46:06.275179347Z"
tags:
  - backend
  - docs
depends_on:
  - 4ty.mp
attempts: 1
---

## Summary

A backup packs, compresses and encrypts the cave straight into a temporary file and uploads from that file, so memory use no longer grows with the cave. The server needs the size and SHA-256 of the ciphertext before the upload starts, which is why the archive goes to a file first.

## Acceptance Criteria

- [ ] Packing writes tar into zstd into the chunked encryptor into a temporary file, hashing the ciphertext as it is written; no step holds the archive in a `Vec`
- [ ] The temporary file holds ciphertext only, is created with owner-only permissions, and is removed when the backup ends, fails or is dropped mid-way
- [ ] The upload streams the file as the request body with an exact `Content-Length`, and sends the `upload_headers` as before
- [ ] `CreateBackupRequest` carries the file's size and digest; `granit-api` and the server are unchanged
- [ ] An archive over the server's 1 GiB limit is refused before any upload, with an error that says the cave is too large to back up and how large it is
- [ ] `BackupApi::upload` takes the file (or a path) instead of a `Vec<u8>`; the in-memory fake in the tests follows
- [ ] The `Packing`, `Encrypting` and `Uploading` stages still reach the progress callback in an order that makes sense for the app's label (packing and encrypting are now one pass: decide whether `Encrypting` is still reported, and keep the app's `Running::label` truthful)
- [ ] A test backs up a cave larger than several chunks through the fake and restores it byte for byte; a test with a writer that counts its peak buffered bytes (or an equivalent bounded design check) shows the pipeline does not accumulate the archive
- [ ] Files that change, appear or vanish while the cave is being packed do not corrupt the archive: the backup either contains a consistent copy of each file it lists or fails with a clear error
- [ ] Docs: the `//!` docs of `archive.rs` and `run.rs`, the Backups paragraph in `architecture/backup-and-update.md`, and `docs/content/wiki/backups.md` (large caves, the temporary file, the 1 GiB limit)

## Implementation Notes

- Files: `granit-core/src/backup/archive.rs` (`pack_cave` becomes generic over a writer), `run.rs` (`backup_cave`), `client.rs` (`upload`)
- `tempfile` is already a dependency of `granit-core`. Put the file in the system temp directory, not in the cave (it would be packed into the next backup and synced by anything watching the cave)
- reqwest can send a body from a stream; check which feature that needs in reqwest 0.13 (`stream`) and what it pulls in before adding it
- The failed-upload test in `client.rs` (the presigned URL stays out of the error) must keep passing
- Packing stays in `spawn_blocking`; the upload is async

## Edge Cases

- The temp directory has less free space than the archive needs: the backup fails with a message naming the space problem, and the partial file is removed
- A cave that is empty or holds only excluded files still backs up
- The app quits during a backup: the temporary file is left to the OS's temp cleanup; it is ciphertext
