---
id: zem.nb
title: Windows and Linux builds
status: open
priority: P2
created: "2026-11-26T21:10:18.548549Z"
updated: "2026-11-28T21:11:18.847669635Z"
tags:
  - gpui
  - port
  - release
depends_on:
  - zem.kq
---

## Summary

Build, package and release the GPUI app for Windows and Linux, replacing the current Tauri artifacts and keeping the installation channels (Windows installer, Homebrew, install script) working.

## Acceptance Criteria

- [x] CI builds Windows and Linux release artifacts on tag
- [x] Windows: an installer (signed if the current one is), the app starts and opens a cave
- [x] Linux: a package or AppImage; the app runs on Vulkan (accepted in the spike decisions) on at least one mainstream distribution
- [ ] The installation channels from epic `bym` point at the new artifacts
- [ ] Platform-specific editor behaviour is checked: zorite-editor has Windows keys and IME fixes upstream; the stale-layout fix (`baa.ac`) was only tested on macOS

## Decisions (owner, 2026-11-28)

- Linux ships a `.deb` and an AppImage; the `.rpm` is dropped (cargo-packager has no rpm format).
- Packages are named after the binary `granit`: `granit_<version>_amd64.deb`, `granit_<version>_x86_64.AppImage`, `granit_<version>_x64-setup.exe` (NSIS, per user, unsigned).

## State (2026-11-28)

Done: the packager config, `release.yml` builds for Linux and Windows, the Windows icon is embedded (`af45402`). The owner tested the app on Arch (native and AppImage), macOS and Windows, and automatic updates (including Tauri installs updating to the GPUI app) on all three.

## Left

- Smoke test the `.deb` on Debian/Ubuntu (its `Depends` names assume the Ubuntu runner; only Arch was tested): install, open a cave, edit and save a note, stream an agent reply.
- Check that the Windows exe and taskbar show the icon.
- Check the editor on Windows: shortcuts, IME input, and the stale-layout fix (`baa.ac`).
- Check that the Homebrew cask and `docs/static/install.sh` pick up the new artifacts, and fix the install script's comment about the Tauri updater.
- In the first GPUI release's notes: Tauri installs from the `.rpm` (no update) and the `.msi` (the NSIS installer installs beside it) have no clean update path.
