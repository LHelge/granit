---
title: Cloud Backups
category: Reference
tags: [backup, encryption, server, reference]
---

Granit can back up a whole cave to a self-hosted backup server. Each backup is a full
snapshot: the cave is packed into a compressed archive, encrypted on your machine, and
uploaded to the server. The server only ever sees ciphertext — the
encryption passphrase and key never leave your machine. Any snapshot can be
[[#restoring-a-snapshot|restored]] from the app, into a new folder or over the current
cave, including onto a machine that has never seen the cave before. Snapshots are kept
until you [[#deleting-snapshots|delete them]], unless the server is set to
[[#old-snapshots-removed-by-the-server|keep only the newest ones]].

# How it works

When you press **Back up now** (in **Settings → Backup**), Granit:

1. Packs the cave — notes, attachments, and the `.granit/` configuration, templates and
   the chat's [[ai-agent#saved-conversation|saved conversation]] (`.granit/conversation.json`) —
   into a `tar` + `zstd` archive. Three things are excluded: the local key file
   (`.granit/backup.key`), the regenerable embeddings cache (`.granit/embeddings.bin`),
   and any `.git` directory.
2. Encrypts the archive as it is packed, with XChaCha20-Poly1305 using a key derived
   from your passphrase with Argon2id. The salt and derivation parameters are stored in
   the archive header, so a future restore needs only the passphrase and the archive —
   nothing from the original machine.
3. Registers the snapshot with the backup server and uploads the encrypted archive
   to it through a time-limited upload link.

While it runs, the current stage is shown next to the button: **Packing and encrypting
cave…**, then **Uploading…**. Existing snapshots are listed in the
**Snapshots** group at the bottom of the Backup page, newest first, with their size and
state; the list is fetched when the settings open and after each backup, and **Refresh**
fetches it again.

## Large caves {#large-caves}

Neither a backup nor a restore loads the cave into memory, so caves with many images or
other large attachments back up and restore with the app's memory use staying flat. A
backup writes the encrypted archive to a temporary file first, because the server needs
its size and checksum before the upload starts; the upload then sends that file. A
restore downloads the encrypted archive to a temporary file, checks it, and then
decrypts and unpacks it in one pass. The file goes in Granit's cache folder, which is on
disk:

| System | Folder |
| --- | --- |
| Linux | `~/.cache/se.lhelge.granit/backup` (or under `$XDG_CACHE_HOME`) |
| macOS | `~/Library/Caches/se.lhelge.granit/backup` |
| Windows | `%LOCALAPPDATA%\se.lhelge.granit\backup` |

If that folder cannot be created, the system's temporary folder is used instead. The
temporary file holds only the encrypted archive, never your notes in plain text, is
readable only by you, and has no name in the folder, so the folder looks empty: the
file disappears as soon as the backup or restore finishes, fails, or the app quits. The
folder's disk needs free space for the encrypted archive (about the size of the cave
after compression); when it runs out, the backup or restore stops with a message saying
so.

A restore also needs free space where the cave is restored: room for the whole unpacked
cave, and for an in-place restore the previous contents stay beside it as well (see
[[#before-and-after-a-restore]]). The snapshot is first unpacked into a hidden folder (inside
the new folder, or next to the cave it replaces) and moved into place only once all of
it has been decrypted and checked; if the disk fills
up, the restore stops with a message and the target is left as it was.

The upload and the download have no time limit, so a large archive on a slow
connection can take as long as it needs. If one makes no progress for two minutes, it
stops with a message asking you to check the connection to the backup server.

The backup server takes archives of at most **1 GiB**. A cave whose encrypted archive
would be larger is refused before anything is uploaded, with a message giving its
size. Excluding a large `.git` directory is automatic; for other bulky files, move them
out of the cave.

You can keep working while a backup runs. A file deleted before packing reaches it is
left out, and a file added to a folder packing has already listed goes into the next
backup. If a file changes while it is being read, the backup fails and names the file;
run it again.

# Setting up a server

The server is designed to be self-hosted: a single `granit-server` container that keeps
its snapshot catalog and the encrypted archives in one data volume, and runs on a home
server, a NAS, or a VPS. [[backup-server]] covers deploying it, creating API keys, upgrading, and
what to back up on the server side.

# Configuring a cave {#configuring-a-cave}

In **Settings → Backup**:

- **Backend URL** — the public origin of your server, e.g. `https://backup.example.com`.
- **API key** — a `grnt_…` token, created for this computer on the server's **Keys** page
  (see [[backup-server#managing-api-keys]]).
- **Encryption passphrase** — set once per cave (minimum 8 characters), typed twice.
  Pressing **Set** (**Change** once a key exists) derives the encryption key and caches
  it in `.granit/backup.key`, so routine backups never prompt for the passphrase.

The URL and API key are saved with the other cave settings (see [[configuration]]) as you
type, like every setting; **Back up now** and the other backup actions always use what the
fields show. The passphrase itself is never written anywhere.

> [!CAUTION]
> A forgotten passphrase makes your backups permanently unrecoverable. There is no
> reset or recovery mechanism — the server cannot decrypt anything. Store the
> passphrase somewhere safe, such as a password manager.

Changing the passphrase only affects future snapshots: older ones still require the
passphrase they were made with.

Restoring validates the archive's key-derivation parameters before running
Argon2: at most 256 MiB of memory, 10 iterations, and 16 lanes. Current backups
use 64 MiB, 3 iterations, and 4 lanes. Unsupported parameters are rejected.

# Restoring a snapshot {#restoring-a-snapshot}

Every complete snapshot in the list (**Settings → Backup**) has a **Restore…** action
with two targets:

- **Restore to new folder…** — pick an empty (or new) folder; the snapshot is unpacked
  there and Granit switches to the restored cave. The original cave is untouched. If
  the restore fails, the folder is left empty (and a folder the restore created is
  removed again). A hidden `.granit-restore-…` folder that an interrupted restore left
  in the folder does not count: it is removed and the restore goes ahead.
- **Replace current cave…** — rolls the open cave back to the snapshot, after you
  confirm it in a dialog. The restore is downloaded, verified, and unpacked next to the
  cave first, then swapped into place, so a failure at any point — network, wrong
  passphrase, a damaged archive, full disk — leaves the current cave exactly as it was,
  and open. Unsaved edits
  are saved before the restore starts, and the open note cannot be edited until the
  restore is done.

## Several caves on one server {#several-caves}

The snapshot list shows the snapshots of every cave backed up with your API keys, each
with the name of the cave it was taken of: the cave's folder name. Snapshots of other
caves than the open one are dimmed. **Replace current cave…** on one of them still
works, but its dialog names both caves and says that the open cave will be replaced by
a different cave's content; confirm only if that is what you want. **Restore to new
folder…** never warns, since it replaces nothing.

The folder name is the only thing that ties a snapshot to a cave, so two caves in
folders of the same name are not told apart, and after renaming a cave's folder its
older snapshots count as another cave's.

## Before and after a restore {#before-and-after-a-restore}

Neither restore starts while changes of the agent wait for
[[ai-agent#reviewing-edits|review]]: keep or reject them first.

After a roll-back the previous contents are kept beside the cave folder as
`<cave>.pre-restore-<timestamp>`. That directory is your escape hatch: nothing deletes
it automatically, so once you have confirmed the restore did what you wanted, delete it
yourself to reclaim the space.

During a restore Granit verifies the downloaded archive against the checksum recorded
at upload time (**Downloading…**), checks the key against the archive
(**Unlocking archive…**), then decrypts and unpacks it (**Decrypting and unpacking…**).
If the cave's cached key matches the snapshot it is used silently; otherwise — the
snapshot was made under an older passphrase, or the key file is gone — Granit asks for
the passphrase the snapshot was encrypted with and derives everything else from the
archive itself. A wrong passphrase is reported before anything is unpacked. Every part
of the archive is authenticated as it is decrypted, so an archive that was cut short or
altered is refused, and the target is left as it was.

## Restoring on a fresh machine {#disaster-restore}

If the machine is lost, everything needed for recovery is the backend URL, an API key
(the old one, or a new one created on the server's Keys page), and the passphrase. With no cave open, as on a fresh install, the main area offers **Restore from backup…**: enter the backend URL and API key
(used for this restore only, never saved), press **List snapshots**, choose **Restore…**
on a complete one, pick an empty target folder with **Choose folder…**, enter the
passphrase, and press **Restore**. The restored cave opens when the restore finishes,
and future backups from it prompt for a passphrase once to rebuild the local key file.

# Deleting snapshots {#deleting-snapshots}

Each snapshot row has a **Delete** action, which asks for confirmation in a dialog
first. Deleting removes both the stored archive and the server's record; pending snapshots — uploads that never
completed — can be deleted too, which is how abandoned uploads are cleaned up.

Deletion is also the only way snapshots actually disappear after a passphrase change:
old snapshots encrypted under a retired passphrase are kept (and restorable with that
passphrase) until you delete them.

## Old snapshots removed by the server {#old-snapshots-removed-by-the-server}

A server may be set to keep only the newest few complete snapshots of each cave (see
[[backup-server#keeping-only-the-newest-snapshots]]). Each time a backup of a cave
completes, such a server deletes that cave's older snapshots beyond the limit, and they
drop out of the snapshot list here. A snapshot removed this way is gone for good: the
state of the cave it held can no longer be restored, from this or any other machine. If
you may need to go back further than the server keeps, restore that snapshot to a new
folder before the next backup, or ask whoever runs the server for a higher limit.

The server's **Backups** page in the browser says which policy it follows: "Backups are
kept until you delete them.", "The newest N backups of each cave are kept.", or, when it
keeps one, "Only the newest backup of each cave is kept."

# The key file and cave syncing {#key-file-warning}

The derived encryption key is cached in `.granit/backup.key` inside the cave. It is
never included in backup archives and never sent to the server, and on its own machine
it adds little risk — anyone with access to the cave directory already has your notes
in plaintext.

On Unix, the key file is created with owner-only permissions before any key
bytes are written, including when replacing an existing cache.

> [!WARNING]
> The key file travels with the cave. If you sync or version the cave directory with
> another tool — a git repository pushed to a remote, Dropbox, iCloud Drive, or similar
> — `.granit/backup.key` is copied to that service **unencrypted**, and whoever can
> read it can decrypt all your backup snapshots. If your cave is a git repository, add
> `.granit/backup.key` to its `.gitignore`. The same caution applies to the provider
> API keys stored in `.granit/config.yml`.

Copying the cave to another machine yourself is fine — the key comes along and backups
keep working there without re-entering the passphrase.
