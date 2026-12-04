---
paths:
  - "backend/**"
  - "granit-api/**"
---

# Backup server rules

See `backend/README.md` for running it. Its catalog is a SQLite database in `DATA_DIR`; no database service is involved, in development, tests or production.

- The server's API changes only additively: installed desktop clients keep talking to it.
- Merged migrations are never edited; every migration is reversible (an up and a down file). The SQLite set in `backend/migrations/` started over when the server left Postgres (epic `xmt`), the one deliberate exception; nothing was carried across.
- After changing any sqlx query, regenerate `.sqlx/` against a migrated SQLite file (commands in `backend/README.md`, "Development"). Never edit `.sqlx/` by hand.
- Ids are generated in Rust and stored as UUID blobs; timestamps are written from Rust as UTC, never by SQL defaults, so they share one text format. A query names the Rust type of such a column (`id AS "id: Uuid"`).
- Tests open a catalog with `db::open_temp()`; clippy and tests run with `SQLX_OFFLINE=true` so a stray `DATABASE_URL` is never used.
