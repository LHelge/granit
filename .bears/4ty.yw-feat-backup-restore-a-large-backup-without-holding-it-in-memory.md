---
id: 4ty.yw
title: "feat(backup): restore a large backup without holding it in memory"
status: done
priority: P2
created: "2026-12-04T17:51:53.643168763Z"
updated: "2026-12-04T19:09:56.581085741Z"
tags:
  - backend
  - docs
depends_on:
  - 4ty.w6
attempts: 1
---

## Summary

A restore downloads the archive to a temporary file and decrypts, decompresses and unpacks it in one streaming pass, so restoring is bounded in memory like backing up. Because unpacking now starts before the whole archive has been authenticated, the restore must never let a partly unpacked or tampered cave take the place of a good one.

## Acceptance Criteria

- [ ] The download streams to a temporary file (ciphertext only, owner-only permissions, removed afterwards on every path) while hashing; the size and SHA-256 are checked against the snapshot's `BackupInfo` before any decryption
- [ ] Decryption reads the file through the chunked reader into zstd into tar; no step holds the archive or the plaintext in a `Vec`
- [ ] Unpacking always goes to a staging or new directory first. Only after the final chunk has authenticated and the tar stream has ended cleanly is the result moved into place; on any failure the staging directory is removed and the target is left as it was
- [ ] In-place restore keeps its current guarantees: the old cave is kept as `<cave>.pre-restore-*`, a failed swap reports `reopen`, and `BackupError::CaveChanged` still guards the swap
- [ ] The existing path-safety checks on archive entries (no entry outside the target, the hostile fixtures in `restore.rs`) hold on the streaming path, and their tests pass
- [ ] A wrong passphrase is reported before anything is written to the target; the `needs_passphrase` flow in the app's Backup page and the disaster restore work unchanged
- [ ] `BackupApi::download` writes to a file (or returns a stream) instead of a `Vec<u8>`; the fake follows
- [ ] `RestoreStage` values still reach the progress callback in a truthful order
- [ ] Tests: a multi-chunk round trip from backup to restore for both targets (new folder, in place); an archive truncated at a chunk boundary, with a corrupted middle chunk, and with a wrong digest, each leaving the target untouched and no staging or temporary files behind
- [ ] Docs: the `//!` doc of `restore.rs`, the restore description in `architecture/backup-and-update.md`, and `docs/content/wiki/backups.md` if it describes disk space needed for a restore

## Implementation Notes

- Files: `granit-core/src/backup/restore.rs` (`verify_and_decrypt`, `restore_to_new_dir`, `restore_in_place`), `archive.rs` (`unpack_cave` becomes generic over a reader), `client.rs` (`download`), `run.rs`
- `restore_in_place` already stages beside the cave and swaps by rename; `restore_to_new_dir` needs the same discipline if it unpacks straight into the chosen folder today
- The failed-download test in `client.rs` (the presigned URL stays out of the error) must keep passing
- Keep the typestate: the downloaded and digest-checked file is the only thing a `ParsedContainer` is made from, and only an opened container can be unpacked

## Edge Cases

- The disk fills during download or unpacking: clear error, nothing swapped, temporary data removed
- The target folder for a new-folder restore must be empty, as today; a failure leaves it empty
- A restore needs free space for the ciphertext plus the unpacked cave (plus the kept old cave when in place): mention it in the wiki
