---
id: zem.nb
title: Windows and Linux builds
status: open
priority: P2
created: "2026-11-26T21:10:18.548549Z"
updated: "2026-11-26T21:10:18.548549Z"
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

- [ ] CI builds Windows and Linux release artifacts on tag
- [ ] Windows: an installer (signed if the current one is), the app starts and opens a cave
- [ ] Linux: a package or AppImage; the app runs on Vulkan (accepted in the spike decisions) on at least one mainstream distribution
- [ ] The installation channels from epic `bym` point at the new artifacts
- [ ] Platform-specific editor behaviour is checked: zorite-editor has Windows keys and IME fixes upstream; the stale-layout fix (`baa.ac`) was only tested on macOS

## Implementation Notes

- GPUI's Linux backend needs the system libraries listed in zorite-editor's CI (`libxkbcommon`, wayland, x11, fontconfig, freetype).
- The updater task decides the per-platform update format; coordinate.

## Testing

- Manual smoke test per platform: open a cave, edit and save a note, stream an agent reply
## Decisions and state (owner, 2026-11-28)

- **Linux ships a `.deb` and an AppImage; the `.rpm` is dropped** (cargo-packager has no rpm format). The docs lose the rpm instructions (`installation.md`, `download.md`).
- **Names**: nothing is renamed in the workflow. The packages are named after the binary, which becomes `granit` at the cutover (`zem.8h`): `granit_<version>_amd64.deb` and `granit_<version>_x86_64.AppImage`.
- Done in `0147c0a`: the packager config (`[package.metadata.packager.deb]` dependencies, descriptions) and the bundled-model lookup for the Linux layout, verified on Arch/Hyprland for both formats. The AppImage bundles no Wayland, EGL or Vulkan library, so the Tauri AppImage's libwayland patch is not needed.
- Left: the release workflow for Linux and Windows, the Windows installer, a check on Debian/Ubuntu (the `.deb` dependency names assume the Ubuntu runner; building the AppImage on Arch needs `NO_STRIP=true`), the install script's comment about the Tauri updater.

## State after the release workflow (2026-11-28)

- Done: `release.yml` builds the GPUI app for Linux (`build-linux`) and Windows (`build-windows`, NSIS, per user, unsigned) and no longer builds the Tauri app; `draft` creates the release and refuses a published one; `release` attaches all files and writes `latest.json` once. The release build opens no console window on Windows (`windows_subsystem`).
- **Not verified: everything Windows.** `granit-app` has never been compiled on Windows (MSVC, `fxc.exe` for GPUI's shaders), and the NSIS `preinstall-section` that removes what a Tauri install leaves was never run through makensis. A manually triggered `windows-latest` job running `cargo build --release -p granit-app` and the packaging would settle it before the first tag (a `cargo check` is not enough: the shaders are only compiled in release builds).
- **Left: the executable has no icon on Windows.** GPUI loads icon resource 1 and falls back to the default; embed `icon.ico` from `granit-app/build.rs` (e.g. `winresource`), checking it does not clash with the manifest GPUI embeds. Needs a Windows build to verify.
- Left: Tauri installs from the `.rpm` (no update) and the `.msi` (the NSIS installer installs beside it) have no clean update path; say so in the release notes of the first GPUI release.
- Left: the smoke tests of the acceptance criteria, on Debian/Ubuntu and on Windows.
