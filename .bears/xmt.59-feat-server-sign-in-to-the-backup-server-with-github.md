---
id: xmt.59
title: "feat(server): sign in to the backup server with GitHub"
status: done
priority: P1
created: "2026-12-04T17:39:34.589390592Z"
updated: "2026-12-04T18:35:15.898414340Z"
tags:
  - backend
  - frontend
  - docs
depends_on:
  - xmt.g6
attempts: 1
---

## Summary

Give the server a web UI shell: Askama templates, embedded static assets, and login with GitHub OAuth restricted to an allowlist. After this task an allowed user can sign in, sees a (still empty) home page with their GitHub name, and can sign out. This lays the foundation the key and backup pages build on.

## Acceptance Criteria

- [ ] `GET /` shows a sign-in page when signed out and the home page when signed in; `GET /auth/github` starts the OAuth flow, `GET /auth/github/callback` finishes it, `POST /logout` ends the session
- [ ] The OAuth flow uses a random `state` checked on the callback, and requests no scope beyond reading the public profile
- [ ] Only GitHub logins in `GITHUB_ALLOWED_USERS` (comma-separated, compared case-insensitively) may sign in; anyone else sees a clear "not allowed" page and gets no session. An empty or missing list allows no one
- [ ] A `users` table keyed by the GitHub numeric id (login and display name refreshed at each sign-in), and a `sessions` table; a new reversible migration adds them
- [ ] Sessions: a random token in an `HttpOnly`, `Secure`, `SameSite=Lax` cookie, stored only as a hash, with an expiry; signing out deletes it. Expired sessions are refused and cleaned up
- [ ] State-changing web routes (anything not `GET`) are protected against cross-site requests (an `Origin` check against `PUBLIC_ORIGIN`, in addition to `SameSite`)
- [ ] An extractor for the signed-in user, used by every web page; signed-out requests to a page redirect to the sign-in page
- [ ] Templates are Askama, compiled into the binary, with one base layout. htmx 4 (vendored file, exact version noted in the repository), the stylesheet and any images are embedded in the binary and served under `/static/` with long-lived caching and a content hash or version in the URL. No external URL is loaded by any page
- [ ] The pages are usable without JavaScript for sign-in and sign-out, readable on a phone, and follow the light/dark preference of the browser
- [ ] New required configuration: `GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET`, `GITHUB_ALLOWED_USERS`. The secret is never logged, and the config type still has no `Debug`
- [ ] Tests cover the whole flow against a fake GitHub (the token and user endpoints' base URLs are injectable): allowed user, refused user, wrong `state`, expired session, cross-site `POST`
- [ ] The `/api/v1` endpoints and `/healthz` are unaffected
- [ ] Docs: `backend/README.md` and `docs/content/wiki/backup-server.md` gain the GitHub OAuth app setup (callback `<PUBLIC_ORIGIN>/auth/github/callback`) and the new variables

## Implementation Notes

- New modules under `backend/src/`: `web/` (pages, templates, static assets), `session.rs` or similar, `github.rs` (the two calls: code-for-token exchange and `GET /user`). Templates in `backend/templates/`, assets in `backend/static/`
- Dependencies to add: `askama`, an HTTP client for the two GitHub calls (`reqwest` with rustls is already a dev-dependency), and an embedding approach (`include_bytes!`/`include_str!` is enough for a handful of files; no asset pipeline)
- Check which htmx 4 release is current before vendoring, and read its migration notes: version 4 differs from 2 in defaults (for example how error responses are swapped), so do not write htmx 2 idioms from memory
- Hash session tokens the way `auth.rs` hashes API keys (SHA-256 of a 256-bit random token)
- Visual design is the orchestrator's: a plain, calm look in line with the docs site's pebble theme (`docs/theme/static/`), system fonts, one accent colour. No CSS framework
- Errors stay `thiserror` enums; a web error renders an HTML page, an API error keeps its JSON `ApiErrorBody`

## Edge Cases

- GitHub denies or the user cancels: back to the sign-in page with a message
- GitHub is unreachable or returns an error: an error page, nothing stored, the detail logged without the client secret or the code
- A user removed from the allowlist: their existing session stops working at the next request
- A GitHub login that changes owner: identity is the numeric id, so the new owner gets a separate, empty account if they are on the allowlist at all
