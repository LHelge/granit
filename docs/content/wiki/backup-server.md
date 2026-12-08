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
| `granit.db` | The catalog: who has signed in to the web page, their API keys (as hashes), and which snapshots each of them has, with size, checksum and state. A SQLite database; `granit.db-wal` and `granit.db-shm` sit beside it. |
| `archives/` | The encrypted archives, one file per snapshot. |
| `tmp/` | Uploads still arriving. Emptied whenever the server starts. |
| `signing.key` | The key the server signs upload and download links with, created on first start. |

The app uploads and downloads archives through links the server hands out: each is good
for 15 minutes, for one snapshot, and for either uploading or downloading.

The image is published to the GitHub Container Registry with every Granit release,
tagged with the release version and `latest`, for both x86_64 and arm64 hosts. The
`backend/` directory of the [Granit repository](https://github.com/LHelge/granit) has the
`Dockerfile` if you prefer to build it from source.

# Prerequisites

- A host with Docker or Podman, x86_64 or arm64.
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
login that later belongs to someone else does not give them your data. The list is
matched against the login recorded at your last sign-in, though: after renaming your
GitHub account and putting the new login on the list, sign in on the web page once
before your API keys work again.

The server refuses to start when `PUBLIC_ORIGIN`, `GITHUB_CLIENT_ID` or
`GITHUB_CLIENT_SECRET` is missing, or when `PUBLIC_ORIGIN` is not an address of the form
above, and says why. `BIND_ADDR` (default `0.0.0.0:8080`) and `DATA_DIR` (default
`/data`) rarely need changing.

To bound the disk the snapshots use, set `RETENTION_KEEP` to the number of snapshots to
keep per cave, for example `RETENTION_KEEP=10`; see [[#keeping-only-the-newest-snapshots]].
Unset or empty keeps every snapshot. The server refuses to start when it is `0`, negative
or not a number.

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

If you run [hoster](https://docs.hoster.lhelge.se), the repository's
[`backend/backup.stack.toml`](https://github.com/LHelge/granit/blob/main/backend/backup.stack.toml)
is the stack file of Granit's own server and an example to start from: one volume at
`/data`, the GitHub client id and secret as secrets, and `update = "stop-first"`, because
the server must not run twice on one volume.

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
asks you to authorize the app, you land on the server's home page, with **Backups**,
**Keys**, your name and **Sign out** in the top bar. The home page sums up your snapshots
(how many, their total size and the latest) and your active keys, with links to both
pages. A sign-in lasts 30 days. Browsers keep the sign-in only over
HTTPS or on `localhost`, so reach the page through the HTTPS proxy anywhere else.

Removing a login from `GITHUB_ALLOWED_USERS` and restarting the server signs that person
out at their next click, and refuses their API keys too (see [[#managing-api-keys]]).

## Behind a reverse proxy

Point the proxy at port 8080 of the container and forward every path. Archives are up to
1 GiB, so the proxy must accept request bodies of that size and give a slow upload time
to finish.

# Managing API keys

Every request from Granit is authorised by an API key. You manage your keys in the
browser: sign in and open **Keys** in the top bar. Create one key per computer.

To create a key, type a name in **New key** — the computer it is for, such as `laptop`;
names need not be unique — and press **Create key**. The page shows the new `grnt_…`
token with a **Copy** button. It is shown this once only: the server keeps only a SHA-256
hash of it, so after you leave or reload the page it cannot be shown again. Copy it into
Granit (see [[#connecting-granit]]) before you go on. A lost token cannot be recovered;
create a new key and revoke the old one.

The list shows each key with its name, when it was created, when it was last used (to
within a few minutes) and whether it is active or revoked. Times are in UTC.

Snapshots belong to you, not to a key: every active key of yours lists, restores and
deletes all of your snapshots, whichever computer made them. That has two practical
consequences:

- **Keep a token with the passphrase.** A key is one of the three things needed for a
  [[backups#disaster-restore|disaster restore]], next to the backend URL and the
  encryption passphrase. After a computer is lost, a new key created on the Keys page
  reaches its snapshots too, as long as you can still sign in.
- **Revoking stops one computer.** **Revoke** asks for confirmation, then the key's next
  request is refused. Nothing else changes: your snapshots stay, and your other keys
  still reach them. A revoked key stays in the list, marked revoked, and cannot be made
  active again. Upload and download links that key was already handed out keep working
  until they expire, within 15 minutes.

A leaked token can list, upload and delete your snapshots, but never decrypt any of
them; revoke it, and the other computers carry on with their own keys.

> [!IMPORTANT]
> `GITHUB_ALLOWED_USERS` also governs API keys. Taking a login off the list (and
> restarting the server) refuses all of that person's keys from their next request, as
> if revoked, and signs them out of the web page. Nothing is deleted: put the login back
> and their keys and snapshots work again. Links already handed out keep working until
> they expire, within 15 minutes.

# Managing snapshots

Open **Backups** in the top bar to see your snapshots on the server. They are grouped
by cave, the cave with the newest snapshot first, and within a cave the newest snapshot
comes first. Each row shows when the snapshot was taken (in UTC), its size, the key that
uploaded it, and its state: **Complete**, or **Pending** for an upload that never
finished and cannot be restored. A line above the table gives the number of snapshots
and their total size, and says what the server keeps: "Backups are kept until you delete
them." or, with [[#keeping-only-the-newest-snapshots|a limit]] set, "The newest 12 backups
of each cave are kept." (with your server's number; "Only the newest backup of each cave
is kept." for a limit of 1). Until Granit has backed up a cave,
the page says how to start: create a key, then enter it in Granit.

**Delete** removes a snapshot to free space on the server. It asks for confirmation
first; the snapshot's record and its encrypted archive are then gone for good, exactly as
when Granit deletes it. Pending snapshots can be deleted too. A snapshot Granit deleted
in the meantime simply drops out of the list.

The browser cannot download or restore a snapshot: restoring is done in Granit (see
[[backups]]).

## Keeping only the newest snapshots

Every snapshot is a full copy of the cave, images included, so the server's disk fills up
over time. With `RETENTION_KEEP` set to a number N, the server keeps the newest N
complete snapshots of each cave and deletes the older ones, record and encrypted archive,
exactly as **Delete** would. It does so each time a backup of that cave completes, and
only then:

- The snapshot that just completed is never deleted. "Newest" goes by when each
  snapshot completed. If the server's clock is set back, a cave keeps one snapshot
  more than the limit, never more, until the clock passes the times recorded before it
  was set back; the snapshots from before then are kept meanwhile.
- Only that cave's complete snapshots count. Pending uploads, your other caves and other
  users' snapshots are left alone. A cave is told apart by its folder name.
- Lowering the number takes effect for a cave at its next backup, not when the server
  restarts. A cave you no longer back up keeps its snapshots until you delete them on the
  **Backups** page.
- If deleting fails, the backup still completes in Granit; the server logs the failure
  and tries again after the cave's next backup.

On the **Backups** page each cave's heading then also counts its complete snapshots
against the limit, for example "2 of 12 kept"; hover it for an explanation. Pending
uploads are listed but not counted. After the number is lowered, a cave may show more
than the limit, for example "15 of 12 kept", until its next backup removes the extra ones;
after the server's clock was set back, it may show one over for a while (see above).

Without `RETENTION_KEEP` the server never deletes a snapshot by itself. Each deletion is
logged with the cave name and the snapshot's id (`docker logs granit-server`). A deleted
snapshot cannot be restored, so choose N with the oldest state you may want to go back to
in mind.

# Connecting Granit

In **Settings → Backup** enter the backend URL — the `PUBLIC_ORIGIN` from above — and
the `grnt_…` token of the key you created for this computer, then set an encryption
passphrase.
[[backups#configuring-a-cave|Configuring a cave]] walks through the rest.

# Upgrading

New server versions ship with each Granit release. Pull the new image and start a new
container on the same volume:

```sh
docker pull ghcr.io/lhelge/granit-server:latest
docker stop granit-server && docker rm granit-server
docker run -d --name granit-server ...   # as above
```

On `docker stop` the server refuses new connections, gives requests in flight up to 8
seconds to finish, closes its catalog and exits, within Docker's default stop timeout of
10 seconds. An upload or restore still running then fails in Granit; back up (or restore)
again once the server is back. A cut upload never leaves a partial archive behind.

Database migrations run automatically on startup. Upgrading the desktop app and the
server together is the safe default, since both come from the same release.

> [!WARNING]
> Earlier servers were a Docker Compose stack of several containers, with the catalog in
> a `postgres` container and the archives in a `rustfs` object store. Nothing is carried
> over from them: the new server starts empty. Create new API keys on the Keys page, enter them in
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
