---
paths:
  - "backend/**"
  - "granit-api/**"
---

# Backup server rules

See `backend/README.md` for running it and its Postgres.

- The server's API changes only additively: installed desktop clients keep talking to it.
- Merged migrations are never edited; every migration is reversible (an up and a down file).
- After changing any sqlx query: `cd backend && cargo sqlx prepare -- --all-targets`. Never edit `.sqlx/` by hand.
- Clippy and tests without a database need `SQLX_OFFLINE=true`; `cargo test -p granit-server` needs `DATABASE_URL`.
