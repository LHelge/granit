---
id: xmt.6n
title: "ci: deploy the backup server to hoster on each release"
status: done
priority: P1
created: "2026-12-04T17:40:20.847801934Z"
updated: "2026-12-04T19:15:23.684253886Z"
tags:
  - ci
  - backend
  - docs
depends_on:
  - xmt.nk
attempts: 1
---

## Summary

Add a hoster stack file for the backup server and make the release workflow deploy the image it already builds, the same way the `docs` job deploys the documentation site: GitHub OIDC to hoster's deploy webhook, no stored deploy secret.

## Acceptance Criteria

- [ ] `backend/backup.stack.toml`: a stack of its own (name `granit-backup`, separate from the docs' `granit` stack) with one service:
  - image `ghcr.io/lhelge/granit-server` without a tag, `track = "latest"` as the poller fallback
  - route host `backup.granit.lhelge.se` on the server's port; the default `/healthz` health check is the one the server answers
  - one volume mounted at the data directory (`/data`)
  - `update = "stop-first"`, with a comment giving the reason (one SQLite writer on a volume)
  - `env`: `PUBLIC_ORIGIN`, `GITHUB_ALLOWED_USERS`, `DATA_DIR` if not the default; `secrets`: `GITHUB_CLIENT_ID` and `GITHUB_CLIENT_SECRET`
  - a `[deploy]` rule like `docs/docs.stack.toml`: this repository's id, `refs/tags/v*`, environment `production`
  - a memory limit suited to streaming uploads, and the `#:schema` line
- [ ] The `backend-image` job in `.github/workflows/release.yml` builds for `linux/amd64`, also tags `latest`, exposes the pushed digest, has `id-token: write` and `environment: production`, and deploys the digest to the `granit-backup` stack
- [ ] The deploy step is not a second copy of the docs job's script: both jobs call one shared implementation (a local composite action or a script in the repository), or both use `LHelge/hoster/actions/deploy` pinned to the version the server runs. The job fails if hoster refuses the deployment, with hoster's reason in the log
- [ ] A failed backup-server deploy still does not hold back the desktop release, and a manual workflow run from a branch does not deploy
- [ ] The image runs as a non-root user that owns `/data`, so an empty volume gets usable ownership
- [ ] Docs: `backend/README.md` gets a "Deploying to hoster" section (apply the stack file, the two secrets, the DNS record, the OAuth app callback); `architecture/packaging.md` describes the deploy next to the docs deploy; `docs/content/wiki/backup-server.md` keeps the generic single-container instructions and links to the stack file as an example

## Implementation Notes

- Read `docs/docs.stack.toml` and the `docs` job in `.github/workflows/release.yml` first; the stack format is documented at https://docs.hoster.lhelge.se/wiki/stack-format/ and the deploy at https://docs.hoster.lhelge.se/wiki/deploying-from-ci/
- hoster sets `PORT` for a routed service with one port and expects the app to bind `0.0.0.0`; the server's `BIND_ADDR` default already does
- The stack file is applied by hand in hoster's UI (a `manual` task of this epic); CI only sends image digests
- Repository id: `1192777163` (already in `docs/docs.stack.toml`)

## Edge Cases

- hoster answers 200 (already running this digest): the job succeeds
- The stack does not exist yet on hoster when the first release runs: the deploy step fails with hoster's message and the rest of the release is unaffected
