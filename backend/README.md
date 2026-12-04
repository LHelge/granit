# granit-server — cave backup backend

A small self-hosted service that stores encrypted cave backups from the
Granit desktop app. It is one container with one data directory: the
snapshot catalog is a SQLite database and the encrypted archives are plain
files beside it. The desktop app uploads and downloads archives through
short-lived signed URLs on the server itself.

Granit encrypts every archive locally with a key derived from a passphrase
that never leaves the machine — the server only ever sees ciphertext.

The server also has a small web UI, signed in to with GitHub and open only
to the GitHub accounts you list.

## Quick start

First register a GitHub OAuth app (see [Signing in with
GitHub](#signing-in-with-github)) with the callback URL
`http://localhost:8080/auth/github/callback`.

```sh
docker build -f backend/Dockerfile -t granit-server .   # from the repository root
docker run -d --name granit-server \
  -p 8080:8080 \
  -e PUBLIC_ORIGIN=http://localhost:8080 \
  -e GITHUB_CLIENT_ID=<client id> \
  -e GITHUB_CLIENT_SECRET=<client secret> \
  -e GITHUB_ALLOWED_USERS=<your GitHub login> \
  -v granit-data:/data \
  granit-server
```

`backend/docker-compose.yml` runs the same single service, for those who
prefer `docker compose up --build -d`.

Open `http://localhost:8080`, sign in with GitHub, and create an API key on
the **Keys** page (the token is shown exactly once). Snapshots show up on the
**Backups** page, where they can be deleted. In Granit, open
**Settings → Backup** and enter:

- **Backend URL**: `http://localhost:8080` (the `PUBLIC_ORIGIN`)
- **API key**: the `grnt_…` token from the Keys page

## Prebuilt image

Every release also publishes the server as a container image, so a
deployment need not build from source:

```
ghcr.io/lhelge/granit-server:<version>   # e.g. 0.8.0
ghcr.io/lhelge/granit-server:latest
```

## Key management

API keys and backups belong to a user, the GitHub account that signed in.
Each user manages their own keys on the web UI's **Keys** page (`/keys`):
create one key per computer, with a name (trimmed, 1 to 64 characters,
duplicates allowed), and revoke keys that are no longer needed. The server has
no command for keys.

A new key's token is shown once, on the answer to the form that created it;
only its SHA-256 is stored, so a lost token cannot be recovered, only
replaced by a new key. Every unrevoked key of a user reaches all of that
user's backups, whichever key created them. Revoking a key (after a
confirmation) refuses its next API request and changes nothing else: the
backups stay, the user's other keys still reach them, and the revoked key
stays listed as revoked. Upload and download URLs already handed out remain
valid until they expire, within 15 minutes. A key's last use is recorded at
most once every 5 minutes, so API requests rarely write to the catalog.

`GITHUB_ALLOWED_USERS` is the one gate for the API too: a key whose owner's
login is not on the list is refused (401, as a revoked key), checked on every
request. Taking a login off the list therefore stops its keys and ends its
web sessions; putting it back makes the keys work again, since nothing is
deleted. URLs already handed out stay valid until they expire.

## Backups page

The web UI's **Backups** page (`/backups`) lists the signed-in user's
snapshots, grouped by cave (the cave with the newest snapshot first, each
cave's snapshots newest first), with date (UTC), size, the name of the key
that created each one and whether it is complete or still pending, and above
them the number of snapshots and their total size, followed by the retention
policy in one sentence ("The newest N backups of each cave are kept." with
`RETENTION_KEEP`, "Only the newest backup of each cave is kept." when it is
1, "Backups are kept until you delete them." without). With a policy set,
each cave's heading counts its complete snapshots against it, e.g. "2 of 12
kept"; a cave over a lowered limit shows its real count, e.g. "15 of 12
kept", until its next backup prunes it, and after the server's clock was set
back a cave can show one over (see [Retention](#retention)). A snapshot can be deleted
there, after a confirmation, pending ones included: this removes its record
and its archive exactly as `DELETE /api/v1/backups/{id}` does, so it frees
the space on the server. There is no download or restore in the browser;
restoring stays in the desktop app. The home page (`/`) sums up the backups
and the active keys and links to both pages.

## Retention

With `RETENTION_KEEP` set to N, the server keeps the newest N complete
snapshots of each cave. Each time `POST /api/v1/backups/{id}/complete`
succeeds, the server deletes the complete snapshots of the same user and the
same cave name beyond the newest N (by completion time, then id): record and
archive, exactly as `DELETE /api/v1/backups/{id}` does, each deletion logged
with the cave name and snapshot id. A pruned snapshot can no longer be
restored, from any machine. Pending snapshots, other caves and other
users' snapshots are never touched, and the snapshot that just completed is
never deleted, even when a clock set back ranks it beyond the newest N. After
the server's clock is set back, a cave stays one snapshot over the limit (never
more) until the clock passes the completion times recorded before it was set
back; the snapshots from before the jump are kept meanwhile.

Without `RETENTION_KEEP` nothing is ever pruned, so an upgrade never deletes
data by itself. Pruning happens per cave, when a backup of that cave
completes, not at start: lowering the count takes effect for a cave at its next
completed backup, and a cave that is no longer backed up keeps its snapshots
until they are deleted by hand. A failure while pruning is logged and does not
fail the completion; the cave's next completed backup prunes again.

## Signing in with GitHub

The web UI at `PUBLIC_ORIGIN` is signed in to with a GitHub account. Register
an OAuth app for it under GitHub → Settings → Developer settings → OAuth Apps
→ New OAuth App:

- **Homepage URL**: the `PUBLIC_ORIGIN`, e.g. `https://backup.example.com`
- **Authorization callback URL**: `<PUBLIC_ORIGIN>/auth/github/callback`,
  e.g. `https://backup.example.com/auth/github/callback`

Give the server its client id and a client secret generated there
(`GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET`), and list the GitHub logins
that may sign in in `GITHUB_ALLOWED_USERS`. The sign-in asks GitHub for no
permission beyond reading the public profile. Users are identified by their
GitHub account's numeric id, so a renamed account keeps its data, and a login
that passes to someone else does not pass the data with it. The allowlist is
matched against the login stored at the user's last sign-in: after renaming
their GitHub account (and the list getting the new login), a user signs in on
the web page once before their API keys work under the new login. Taking a login
off the list ends its sessions at their next request (after a restart with
the new list), and refuses its API keys (see [Key management](#key-management)).

Sessions last 30 days and live in a cookie marked `Secure`, which browsers
keep only over HTTPS or on `http://localhost`: serve the UI over HTTPS
anywhere else. Forms and other non-`GET` requests are accepted only from the
server's own pages (their `Origin` must be `PUBLIC_ORIGIN`).

## Environment variables

| Variable | Meaning |
|---|---|
| `PUBLIC_ORIGIN` | **Required.** The origin the desktop app and browsers reach the server on, e.g. `https://backup.example.com`: scheme, host and optional port, nothing after it. The upload and download URLs and the GitHub callback URL are built on it. |
| `GITHUB_CLIENT_ID` | **Required.** The client id of the GitHub OAuth app. |
| `GITHUB_CLIENT_SECRET` | **Required.** A client secret of that app. Never logged. |
| `GITHUB_ALLOWED_USERS` | The GitHub logins that may sign in, comma-separated, compared without regard to case, e.g. `octocat,monalisa`. Empty or unset allows no one. |
| `RETENTION_KEEP` | How many complete snapshots of each cave to keep, a positive whole number, e.g. `10` (see [Retention](#retention)). Empty or unset keeps every snapshot. |
| `DATA_DIR` | The data directory (`/data`). |
| `BIND_ADDR` | The address the server listens on (`0.0.0.0:8080`). |
| `RUST_LOG` | Log filter (`granit_server=info`). |

The server refuses to start, naming the problem, when `PUBLIC_ORIGIN`,
`GITHUB_CLIENT_ID` or `GITHUB_CLIENT_SECRET` is missing, when
`PUBLIC_ORIGIN` is not an origin, or when `RETENTION_KEEP` is `0`, negative
or not a number.

### `DATA_DIR` — all state

Everything the server keeps is in `DATA_DIR`, default `/data`:

| Path | What |
|---|---|
| `granit.db` (with `granit.db-wal`, `granit.db-shm`) | The catalog, a SQLite database in WAL mode: snapshots, API keys, web users and sessions |
| `archives/<backup id>.grnt` | The encrypted archives |
| `tmp/` | Uploads still arriving; emptied at every start |
| `signing.key` | The key upload and download URLs are signed with, generated on first start |

The image runs as an unprivileged user that owns `/data`; mount a volume
there. Files are created on first start, but the directory must exist and
be writable, or the server refuses to start and names the path. Back up the
whole directory, with the server stopped so the catalog and the archives
agree. Losing `signing.key` only invalidates URLs handed out in the last 15
minutes; a new one is generated at the next start.

Earlier versions kept the catalog in Postgres and the archives in an
S3-compatible store. Nothing is migrated from them: a new server starts
with an empty catalog, so keys are created again (on the Keys page) and
caves back up anew.

## Stopping the server

On SIGTERM (`docker stop`, `podman stop`, a hoster deploy) or SIGINT
(Ctrl-C) the server stops accepting connections, closes idle ones, and
gives the requests in flight up to 8 seconds to finish. Then it closes the
catalog and exits with status 0, and the log says how the stop went. A
second signal ends the wait at once. The container's stop timeout must be
longer than those 8 seconds, so it is not killed before the catalog is
closed: Docker's and Podman's default of 10 seconds is, and the hoster
stack sets 15.

An upload or a download still running when the wait ends is cut: the
desktop app reports the backup or restore as failed, and backing up again
(or restoring again) once the server is back sends it anew. A cut upload
never leaves a partial archive; what it had written in `tmp/` is removed
when the server exits, or at the next start if it was killed.

## Behind a reverse proxy

The server speaks plain HTTP. Whenever it is reachable from outside your
own network, put it behind a reverse proxy that terminates HTTPS (Caddy,
Traefik, nginx, …) and forwards everything to port 8080. Set
`PUBLIC_ORIGIN` to the proxy's public HTTPS origin, and enter the same
origin as the backend URL in Granit: the upload and download URLs point
there. The proxy must not limit request bodies below 1 GiB, nor buffer them
in a way that times out on a slow upload. Keep the proxy-to-server
connection on a trusted network. Use a publicly trusted certificate or
install your private CA on the desktop; disabling certificate verification
defeats server identity verification.

## Deploying to hoster

The project's own server, `https://backup.granit.lhelge.se`, runs on the
[hoster](https://docs.hoster.lhelge.se) instance at `https://hoster.lhelge.se`
as the stack `granit-backup`, described by
[`backup.stack.toml`](backup.stack.toml): one service on the image, one
volume at `/data`, a route to port 8080, `RETENTION_KEEP = "12"` (about
three months of weekly backups per cave), `update = "stop-first"`, since
the SQLite catalog takes one writer, and a `stop_timeout` above the
server's grace period ([Stopping the server](#stopping-the-server)), so a
deploy is an outage of at most a few seconds when no transfer is running.
Setting it up is done once, by hand:

1. **DNS**: point `backup.granit.lhelge.se` at the hoster host; hoster
   serves routed hosts over HTTPS only.
2. **OAuth app**: register a GitHub OAuth app as in [Signing in with
   GitHub](#signing-in-with-github), with homepage
   `https://backup.granit.lhelge.se` and callback
   `https://backup.granit.lhelge.se/auth/github/callback`.
3. **Stack**: in hoster's admin UI, Stacks → New stack, paste the stack file.
4. **Secrets**: set `granit-backup/github-client-id` and
   `granit-backup/github-client-secret` to the OAuth app's client id and a
   client secret. They are never in the stack file.

From then on, the `backend-image` job of the release workflow pushes the
image for each release tag and sends its digest to hoster's deploy webhook,
authenticated with the job's GitHub OIDC token; the stack's `[deploy]` rule
admits only this repository's `v*` tags from the `production` environment.
The stack also tracks `latest`, so hoster's poller deploys a release whose
webhook call was lost. Until the stack exists, the deploy step fails with
hoster's answer, and the rest of the release is unaffected. Changing the
stack file (the allowlist, say) means applying it again in the UI; CI only
sends digests.

## Upload integrity

Creating a backup announces the archive's size and SHA-256. The server
answers with an upload URL that is good for 15 minutes, for one `PUT` of
that backup only: its query carries the expiry and an HMAC-SHA-256 over
the method, the backup id and the expiry, under `signing.key`. A changed or
expired URL is refused with 403. The body is streamed to a file in `tmp/`
while it is hashed, and only a body whose size and SHA-256 equal the
announced ones is moved into `archives/`; anything else is refused (400, or
413 for a body larger than announced) and leaves no file. An archive is
written once: a second upload for the same backup is refused with 409.
Completing a backup checks that its archive is stored. Download URLs work
the same way, for `GET`. Each archive is limited to 1 GiB; this is not an
aggregate storage quota.

## Development

```sh
# Tests and lints need no service: queries are checked against the
# committed .sqlx/ data and each test opens a data directory in a temp dir.
SQLX_OFFLINE=true cargo test -p granit-server
SQLX_OFFLINE=true cargo clippy -p granit-server -p granit-api --all-targets -- -D warnings

# After changing any sqlx query or migration, refresh the committed offline
# data against a migrated SQLite file (any path; target/ is ignored by git):
cd backend
export DATABASE_URL=sqlite://$PWD/../target/granit-dev.db
cargo sqlx database setup          # creates the file, applies the migrations
cargo sqlx prepare -- --all-targets
```

Migrations are reversible sqlx-cli pairs in `migrations/` and run
automatically at server startup. The set started over when the catalog
moved from Postgres to SQLite; from there on a merged migration is never
edited. After editing an unmerged migration, delete the development
database and run `cargo sqlx database setup` again.

To run the server locally without a container (with an OAuth app whose
callback is `http://localhost:8080/auth/github/callback`):

```sh
mkdir -p target/granit-data
DATA_DIR=target/granit-data PUBLIC_ORIGIN=http://localhost:8080 \
  GITHUB_CLIENT_ID=<client id> GITHUB_CLIENT_SECRET=<client secret> \
  GITHUB_ALLOWED_USERS=<your login> cargo run -p granit-server
```

The web UI's templates are in `templates/` (Askama, compiled into the
binary) and its stylesheet, icon, copy-button script and vendored htmx in
`static/` (embedded; `static/README.md` says where htmx came from). Tests sign in against a fake
GitHub on the loopback, so they need no GitHub app.
