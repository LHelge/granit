---
id: xmt.b7
title: "Set up backup.granit.lhelge.se: DNS record, GitHub OAuth app, hoster stack and secrets"
status: open
priority: P1
created: "2026-12-04T17:40:28.167970033Z"
updated: "2026-12-04T17:40:28.167970033Z"
tags:
  - manual
depends_on:
  - xmt.6n
---

## Summary

The one-time setup only the repo owner can do, before the first release that deploys the backup server.

## Acceptance Criteria

- [ ] DNS: `backup.granit.lhelge.se` points at the hoster VPS (needed before hoster can get the certificate)
- [ ] GitHub OAuth app created (Settings → Developer settings → OAuth Apps) with homepage `https://backup.granit.lhelge.se` and callback `https://backup.granit.lhelge.se/auth/github/callback`; client id and a client secret noted
- [ ] `backend/backup.stack.toml` applied in hoster's admin UI (Stacks → New stack), with `GITHUB_ALLOWED_USERS` set to the owner's GitHub login
- [ ] The two secrets (`GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET`) set on the stack's Environment tab
- [ ] The `ghcr.io/lhelge/granit-server` package is public, or hoster has registry credentials for it

## Notes

- The steps are written out in `backend/README.md` ("Deploying to hoster") by the CI task
- Worth checking in hoster while here: whether its proxy limits request body size or request duration, since an archive upload can be up to 1 GiB in one `PUT`
