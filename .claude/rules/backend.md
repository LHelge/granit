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
- Web pages get their user from the `SignedIn` extractor and fail with `web::WebError` (HTML); API routes keep `ServerError` (JSON). A state-changing web route goes in `web::router()` before its `layer` call, so the `Origin` check and the security headers cover it. Pages load nothing from another origin: assets are embedded under `/static/`.
- Every web response carries a strict `Content-Security-Policy` (`web::CONTENT_SECURITY_POLICY`): templates have no inline `<script>`, no `<style>` element, no `style="…"` attribute and no `on…=` handler; behaviour goes in `static/`, looks in `style.css`. htmx features that evaluate JavaScript (`hx-on`, `js:`/`javascript:` values, trigger filters such as `click[ctrlKey]`) do not work under it and are not used; plain `hx-get`/`hx-post`/`hx-delete`, swaps and text `hx-confirm` are fine. Template output is HTML-escaped (Askama, `.html` templates); never `|safe` a value that came from outside.
- Tests open a catalog with `db::open_temp()`; clippy and tests run with `SQLX_OFFLINE=true` so a stray `DATABASE_URL` is never used.
