---
id: xmt.cr
title: "feat(server): create and revoke API keys in the web UI"
status: done
priority: P1
created: "2026-12-04T17:39:46.603182177Z"
updated: "2026-12-04T18:54:36.139940094Z"
tags:
  - backend
  - frontend
  - docs
depends_on:
  - xmt.59
attempts: 1
---

## Summary

API keys and backups get an owner: the signed-in user. The web UI gains a keys page to create a key (one per computer) and revoke it, replacing the CLI subcommands. Every unrevoked key of a user reaches all of that user's backups.

## Acceptance Criteria

- [ ] `api_keys` and `backups` each belong to a user (`user_id`, foreign key to `users`); a new reversible migration makes the change. No deployed SQLite database exists yet, so the migration may recreate the two tables
- [ ] API authentication resolves the key to its user; `list`, `complete`, `download` and `delete` are scoped by user, not by key, so a second key of the same user sees and restores the first key's backups. A key never reaches another user's backups (tested with two users)
- [ ] A backup still records which key created it, for display
- [ ] Keys page (signed-in only): the user's keys with name, creation date, last use and state; a form to create a key with a name
- [ ] On creation the token is shown exactly once, with a copy button and a note that it cannot be shown again; only its hash is stored. Reloading the page does not show it again
- [ ] Revoking asks for confirmation, takes effect on the next API request, and leaves all backups in place. Revoked keys stay listed as revoked
- [ ] `last_used_at` is recorded on authenticated API requests without a write on every request (at most once per some minutes per key)
- [ ] The `create-key`, `list-keys` and `revoke-key` subcommands and `cli.rs` code for them are removed; `granit-server serve` remains (and stays the default command)
- [ ] htmx is used where it avoids a full reload (create, revoke); the forms also work as plain form posts
- [ ] Docs: `backend/README.md` and `docs/content/wiki/backup-server.md` (key management in the browser, one key per computer, what revoking does), `docs/content/wiki/backups.md` where it tells the reader to mint a key on the command line

## Implementation Notes

- Files: `backend/src/auth.rs` (`AuthedKey` gains the user id), `backend/src/routes/backups.rs` (queries filter on `user_id`), `backend/src/cli.rs`, `backend/src/main.rs`, new page and templates under `backend/src/web/` and `backend/templates/`
- The old `revoke-key` rotated the token so that a key's backups stayed reachable; with per-user backups that is no longer needed, and revoke is a plain revoke
- Key names: trimmed, non-empty, a sane maximum length; duplicates are allowed
- Run `cargo sqlx prepare` after changing queries

## Edge Cases

- Presigned-style upload and download URLs issued before a revoke stay valid until they expire (15 minutes); say so in the docs
- A user removed from the allowlist keeps their keys working for the API unless revoked: document it, and mention that removing someone means revoking their keys first
- Creating a key with an empty name: the form is shown again with the error
