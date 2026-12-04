---
title: Self-Hosting the Backup Server
category: Reference
tags: [backup, server, docker, self-hosting, reference]
---

Granit's [[backups|cloud backups]] go to a backup server you run yourself. There is no
hosted service: the server is a single container meant for a home server, a NAS, or a
cheap VPS, and it only ever stores ciphertext.

# What runs where

The server is one container, `ghcr.io/lhelge/granit-server`, with one data directory.
It serves the REST API the app talks to, checks API keys, stores the encrypted archives
itself, and serves a small web page you sign in to with GitHub. Everything it keeps lives in its data directory (`/data` in the
container), so one volume holds the whole server:

| In `/data` | What |
|---|---|
| `granit.db` | The catalog: which snapshots exist, their size, checksum and state, which API key owns them, and who has signed in to the web page. A SQLite database; `granit.db-wal` and `granit.db-shm` sit beside it. |
| `archives/` | The encrypted archives, one file per snapshot. |
| `tmp/` | Uploads still arriving. Emptied whenever the server starts. |
| `signing.key` | The key the server signs upload and download links with, created on first start. |

The app uploads and downloads archives through links the server hands out: each is good
for 15 minutes, for one snapshot, and for either uploading or downloading.

The image is published to the GitHub Container Registry with every Granit release,
tagged with the release version and `latest`. The `backend/` directory of the
[Granit repository](https://github.com/LHelge/granit) has the `Dockerfile` if you prefer
to build it from source.

# Prerequisites

- A host with Docker or Podman.
- For anything beyond a local trial, a DNS name pointing at the host and a reverse proxy
  that serves HTTPS (Caddy, Traefik, nginx and the like). The server itself speaks plain
  HTTP.

Granit sends the API key as a bearer token on every request, so run the server behind
HTTPS whenever it is reachable from outside your own network.

# Deploying

## Configure

The server needs `PUBLIC_ORIGIN`: the address the app and your browser reach it on, such
as `https://backup.example.com`. It is a scheme, a host and an optional port, with
nothing after it. Behind a reverse proxy it is the proxy's public HTTPS address.

> [!IMPORTANT]
> `PUBLIC_ORIGIN` must be the URL you enter as **Backend URL** in Granit. The upload and
> download links point at it, so with a different scheme, host or port every backup
> fails although the API itself answers. It is the first thing to check when uploads
> fail.

The server also has a web page, which you sign in to with your GitHub account. It needs
a GitHub OAuth app of your own:

1. On GitHub, open **Settings → Developer settings → OAuth Apps → New OAuth App**.
2. Set **Homepage URL** to your `PUBLIC_ORIGIN` and **Authorization callback URL** to
   `<PUBLIC_ORIGIN>/auth/github/callback`, for example
   `https://backup.example.com/auth/github/callback`.
3. Register it, then generate a client secret.

Give the server the app's details and the GitHub accounts that may sign in:

| Variable | What |
|---|---|
| `GITHUB_CLIENT_ID` | The app's client id. Required. |
| `GITHUB_CLIENT_SECRET` | The client secret. Required; the server never logs it. |
| `GITHUB_ALLOWED_USERS` | The GitHub logins that may sign in, separated by commas, for example `octocat,monalisa`. Case does not matter. Empty or unset lets no one in. |

Anyone else who tries to sign in is told their account is not allowed, and gets no
session. Signing in asks GitHub only to read your public profile. A user is recorded by
the GitHub account's id, not its login, so renaming your account keeps everything, and a
login that later belongs to someone else does not give them your data.

The server refuses to start when `PUBLIC_ORIGIN`, `GITHUB_CLIENT_ID` or
`GITHUB_CLIENT_SECRET` is missing, or when `PUBLIC_ORIGIN` is not an address of the form
above, and says why. `BIND_ADDR` (default `0.0.0.0:8080`) and `DATA_DIR` (default
`/data`) rarely need changing.

## Start it

```sh
docker run -d --name granit-server --restart unless-stopped \
  -p 8080:8080 \
  -e PUBLIC_ORIGIN=https://backup.example.com \
  -e GITHUB_CLIENT_ID=<client id> \
  -e GITHUB_CLIENT_SECRET=<client secret> \
  -e GITHUB_ALLOWED_USERS=<your GitHub login> \
  -v granit-data:/data \
  ghcr.io/lhelge/granit-server:latest
```

Pin a version (`ghcr.io/lhelge/granit-server:<version>`, the Granit release) if you would rather
upgrade deliberately. If you prefer Compose, `backend/docker-compose.yml` in the
repository runs the same single service.

On first start the server creates its catalog, runs its migrations, and creates its
signing key. If the data directory is missing or not writable, it stops with an error
naming it. Check that it is healthy:

```sh
docker logs granit-server
curl https://backup.example.com/healthz     # prints "ok"
```

For a trial on the machine you are sitting at, use `PUBLIC_ORIGIN=http://localhost:8080`
and no proxy, with the OAuth app's callback URL set to
`http://localhost:8080/auth/github/callback`.

## Sign in

Open `PUBLIC_ORIGIN` in a browser and choose **Sign in with GitHub**. After GitHub
asks you to authorize the app, you land on the server's home page, with your name and
**Sign out** in the top bar. A sign-in lasts 30 days. Browsers keep the sign-in only over
HTTPS or on `localhost`, so reach the page through the HTTPS proxy anywhere else.

Removing a login from `GITHUB_ALLOWED_USERS` and restarting the server signs that person
out at their next click.

## Behind a reverse proxy

Point the proxy at port 8080 of the container and forward every path. Archives are up to
1 GiB, so the proxy must accept request bodies of that size and give a slow upload time
to finish.

# Managing API keys

Every request from Granit is authorised by an API key. Keys are created on the server,
and the token is printed exactly once — only a SHA-256 hash of it is stored, so a lost
token cannot be shown again, only replaced.

```sh
# Create a key. The name is just a label; naming it after the machine helps later.
docker exec granit-server granit-server create-key --name laptop

# See what exists, and revoke one by id.
docker exec granit-server granit-server list-keys
docker exec granit-server granit-server revoke-key --id <uuid>
```

Snapshots belong to the key that uploaded them. Listing, restoring, and deleting all
operate on that key's snapshots only, which has two practical consequences:

- **Keep the token with the passphrase.** A key is one of the three things needed for a
  [[backups#disaster-restore|disaster restore]], next to the backend URL and the
  encryption passphrase. A new key created after a machine is lost cannot see the old
  machine's snapshots. Store the token in the same password manager entry as the
  passphrase.
- **Revoking a key replaces its token.** The command invalidates the old token and
  prints a new one once, keeping the same ownership ID and access to all existing
  snapshots. Save the replacement and update Granit's settings. Upload and download
  links already handed out remain valid until they expire, within 15 minutes.

One key per machine keeps the blast radius small: a leaked token can only list, upload,
or delete that machine's snapshots, and it can never decrypt any of them.

# Connecting Granit

In **Settings → Backup** enter the backend URL — the `PUBLIC_ORIGIN` from above — and
the `grnt_…` token, then set an encryption passphrase.
[[backups#configuring-a-cave|Configuring a cave]] walks through the rest.

# Upgrading

New server versions ship with each Granit release. Pull the new image and start a new
container on the same volume:

```sh
docker pull ghcr.io/lhelge/granit-server:latest
docker rm -f granit-server
docker run -d --name granit-server ...   # as above
```

Database migrations run automatically on startup. Upgrading the desktop app and the
server together is the safe default, since both come from the same release.

> [!WARNING]
> Earlier servers were a Docker Compose stack of several containers, with the catalog in
> a `postgres` container and the archives in a `rustfs` object store. Nothing is carried
> over from them: the new server starts empty. Create new API keys, enter them in
> Granit, and back up each cave again. The old stack and its volumes can be removed once
> the new backups are in place.

# Backing up the server

All state lives in the one volume. Back it up as a whole, since a catalog without its
archives, or the other way round, is useless. Stop the server first
(`docker stop granit-server`) so the copy is consistent; snapshotting the host's disk or
a `tar` of the volume both work. Losing `signing.key` costs nothing but the links handed
out in the last 15 minutes: a new key is created at the next start.

# Security notes

- The server never sees plaintext. Archives are encrypted on your machine with a key
  derived from your passphrase, and the passphrase and key are never sent anywhere. See
  [[backups#key-file-warning|the key file warning]] for the one thing to be careful
  about on the client side.
- An API key authorises deletion, so treat tokens as secrets even though they cannot
  decrypt anything.
- Upload and download links carry their own short-lived signature instead of the API
  key. Treat a link like a token until it expires; Granit never writes one to its logs.
- The web page's forms only accept requests from the page itself, so another site
  cannot act in your name while you are signed in. Keep `GITHUB_CLIENT_SECRET` as secret
  as an API key.
