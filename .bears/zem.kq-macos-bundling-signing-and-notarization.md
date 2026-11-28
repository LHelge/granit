---
id: zem.kq
title: macOS bundling, signing and notarization
status: done
priority: P1
created: "2026-11-26T21:09:59.322267Z"
updated: "2026-11-28T15:52:08.474337Z"
tags:
  - gpui
  - port
  - release
depends_on:
  - zem.4b
---

## Summary

`cargo tauri build` does the app bundle, icons, signing and notarization today. Replace it for the GPUI app: produce a signed, notarized `.app` and `.dmg` from CI, matching the current release workflow.

## Acceptance Criteria

- [x] A release build produces `Granit.app` with icon, `Info.plist` (bundle id, version from the workspace, file-access entitlements the app needs) and a `.dmg`
- [x] The bundle is signed with the existing Developer ID and notarized; Gatekeeper opens it on a clean machine
- [x] The release GitHub workflow builds it on tag, as today
- [x] Bundle size and startup recorded against the spike's numbers (30 MB binary, 291 ms warm start)

## Implementation Notes

- Options: `cargo-bundle` or `cargo-packager`, or a short script around `codesign`, `notarytool` and `hdiutil`. Prefer whatever also helps with the Windows and Linux task.
- Keep the bundle id the current app uses, so existing installs update in place, unless the owner decides otherwise.
- The release workflow has known quirks (see the project notes on the release workflow); read them first.

## Testing

- A dry run of the workflow on a pre-release tag
## Local dry run (2026-11-28)

Apple M4, macOS, the workflow's own steps run by hand: release build for `aarch64-apple-darwin`, `cargo packager --formats app,dmg` with the keychain's Developer ID certificate, then the workflow's notarize script.

- `Granit.app` and `Granit_0.10.1_aarch64.dmg` pass `codesign --verify` (Developer ID, hardened runtime, secure timestamp); `Info.plist` has bundle id `se.lhelge.granit`, version 0.10.1, minimum macOS 11.0; icon and the bundled embedding model are in `Resources`; the binary links only system libraries.
- Apple accepted the dmg in 42 s (submission `b97c81e0-0140-47c9-9a8e-8ef015ba4caa`); stapled and validated. Gatekeeper (`spctl`) accepts the dmg, the app, the copy installed in `/Applications` and the app inside a quarantined copy of the dmg as "Notarized Developer ID". Not tried on a second, clean machine.
- Notarization first failed with HTTP 403 "A required agreement is missing or has expired" until the owner accepted the new license and renewed the payment card on the Apple Developer account. CI fails the same way when that happens.
- Not covered locally: the update archive and its signature, the certificate import from secrets, and the `latest.json` edit. Those need the tag run.

| Measure | Spike (baa.sp) | GPUI app |
|---|---|---|
| Release binary | 30.0 MB, 24.3 MB stripped | 86.5 MB unstripped; 65.0 MB as shipped (`strip = true`, added with this task) |
| `Granit.app` | n/a | 106 MB before stripping (23 MB of it the embedding model) |
| dmg | n/a | 46 MB before stripping |
| Warm start | 291 ms to a painted small note, median of 5 | 249 ms to the first on-screen window, median of 5 (253.7, 265.9, 246.4, 249.2, 248.4; stripped build) |
| First launch after a build | 1,012 ms | 1,815 ms |
| Footprint | 103 MB after 30 s idle (peak 157 MB) | 154 MB 2 s after launch (peak 202 MB), RAG index loaded |

The startup numbers are not like for like: the app has no first-note-frame hook like the spike's, so the time is from spawn to the first window of the process on `~/tmp/test_cave` (389 notes), no note opened. For scale, the Tauri 0.10.1 binary is 70 MB and its bundle 91 MB.

## Workflow dry run (2026-11-28)

- `v0.10.2-rc.1` (run 46155573101): `build-macos` passed (signed, notarized, stapled; `spctl` "Notarized Developer ID"), as did Linux, Windows and the backend image. The `release` job failed: it downloaded every artifact of the run and could not unpack the `*.dockerbuild` build record of the backend image build. Fixed by downloading only `macos`, `linux` and `windows`.
- `v0.10.2-rc.2` (run 46158877804): all jobs passed, the release stayed a draft, `publish`, `docs` and `bump-cask` skipped. The draft holds `Granit_0.10.2-rc.2_aarch64.dmg` (44 MB), `Granit_aarch64.app.tar.gz` with its `.sig`, the Linux and Windows packages and a `latest.json` naming all platforms. Downloaded on the owner's Mac, the dmg validates its staple and Gatekeeper accepts it and the app inside; the shipped app is 86 MB with a 62 MB binary.
- Both tags point at version-bump commits that are on no branch, since the workflow requires the tag to be `v<workspace version>`.
