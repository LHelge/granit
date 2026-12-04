---
id: 4ty.mp
title: "refactor(backup): encrypt backup archives in chunks"
status: done
priority: P2
created: "2026-12-04T17:51:27.147554560Z"
updated: "2026-12-04T18:30:53.305659886Z"
tags:
  - backend
depends_on:
  - xmt.g6
  - xmt.29
attempts: 1
---

## Summary

Replace the container's single XChaCha20-Poly1305 call over the whole archive with chunked authenticated encryption, exposed as a writer that encrypts and a reader that decrypts. This is the piece that makes streaming possible; the flows still pass in-memory buffers through it in this task, so behaviour for the user is unchanged.

## Acceptance Criteria

- [ ] The container keeps its header (magic, version, Argon2 parameters, salt, a random per-backup nonce prefix) and is followed by fixed-size chunks, each sealed separately with XChaCha20-Poly1305. The format, including the chunk size, is specified in the `//!` doc of `crypto.rs`
- [ ] Each chunk's nonce is derived from the per-backup prefix and a chunk counter, and the last chunk is marked as last inside the authenticated data, so chunks cannot be reordered, dropped, duplicated or truncated at a chunk boundary without the reader failing
- [ ] The header is authenticated with every chunk (or the first), so a tampered header is refused as today
- [ ] `FORMAT_VERSION` stays `1` and there is no code for the previous layout: the owner decided the old format needs no support (see the epic). A container in the old layout fails with the existing "wrong passphrase or corrupt archive" kind of error, not a panic
- [ ] Encryption is a type wrapping any `std::io::Write`, decryption a type wrapping any `std::io::Read`; both use a bounded buffer of one chunk. The reader never yields bytes of a chunk before that chunk is authenticated
- [ ] The typestate of decryption is kept: a `ParsedContainer` (header read once, KDF costs bounded before any Argon2 work) is the only thing that can be opened, by the cached key when salt and parameters match, else by the passphrase
- [ ] A wrong key or passphrase is detected at the first chunk, before any output
- [ ] `backup_cave` and the restore flow use the new types over their in-memory buffers; every existing backup and restore test passes, adapted only where it builds a container by hand
- [ ] Tests: round trip at sizes of zero bytes, one byte under, exactly, and one byte over a chunk, and several chunks; truncation at a chunk boundary and inside a chunk; two chunks swapped; a chunk repeated; a flipped bit in the header, in a chunk and in a tag; an empty archive
- [ ] Docs: the `//!` doc of `granit-core/src/backup/crypto.rs`, and the Backups paragraph of `architecture/backup-and-update.md` where it describes parsing and decrypting a container

## Implementation Notes

- File: `granit-core/src/backup/crypto.rs` (`CachedKey::encrypt`, `ParsedContainer`, `open`), callers in `run.rs` and `restore.rs`
- This is the standard STREAM construction for online authenticated encryption; the `aead` crate that `chacha20poly1305` builds on has a `stream` module. Check whether its feature is available in the version in `Cargo.lock` before writing the counter and last-chunk handling by hand, and add nothing with `cargo add` that is not needed
- A chunk size around 64 KiB to 1 MiB keeps memory small and the per-chunk overhead (16 bytes) negligible
- Key handling, the key file and Argon2 parameters do not change
- Blocking work stays in `spawn_blocking`

## Edge Cases

- A container that ends exactly after a non-final chunk must fail (that is the truncation attack the last-chunk flag exists for)
- Trailing bytes after the final chunk are an error
- The counter cannot wrap within the 1 GiB limit; still fail cleanly rather than wrap
