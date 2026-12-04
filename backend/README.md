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

# Mint an API key (the token is printed exactly once):
docker exec granit-server granit-server create-key --name laptop
```

`backend/docker-compose.yml` runs the same single service, for those who
prefer `docker compose up --build -d`.

In Granit, open **Settings → Backup** and enter:

- **Backend URL**: `http://localhost:8080` (the `PUBLIC_ORIGIN`)
- **API key**: the `grnt_…` token printed above

## Prebuilt image

Every release also publishes the server as a container image, so a
deployment need not build from source:

```
ghcr.io/lhelge/granit-server:<version>   # e.g. 0.8.0
ghcr.io/lhelge/granit-server:latest
```

## Key management

```sh
docker exec granit-server granit-server list-keys
docker exec granit-server granit-server revoke-key --id <uuid>
```

Only SHA-256 hashes of keys are stored; a lost token cannot be recovered,
only replaced.

`revoke-key` invalidates the current token and prints a newly generated
replacement once. Update the API key in each desktop using that credential.
The key's ID and name remain the same, so all existing snapshots and pending
uploads remain accessible with the replacement. Upload and download URLs
already handed out remain valid for up to 15 minutes. Already-revoked legacy
keys are not reactivated by this command.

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
that passes to someone else does not pass the data with it. Taking a login
off the list ends its sessions at their next request (after a restart with
the new list).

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
| `DATA_DIR` | The data directory (`/data`). |
| `BIND_ADDR` | The address the server listens on (`0.0.0.0:8080`). |
| `RUST_LOG` | Log filter (`granit_server=info`). |

The server refuses to start, naming the problem, when `PUBLIC_ORIGIN`,
`GITHUB_CLIENT_ID` or `GITHUB_CLIENT_SECRET` is missing, or when
`PUBLIC_ORIGIN` is not an origin.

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
with an empty catalog, so keys are created again and caves back up anew.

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
binary) and its stylesheet, icon and vendored htmx in `static/` (embedded;
`static/README.md` says where htmx came from). Tests sign in against a fake
GitHub on the loopback, so they need no GitHub app.
