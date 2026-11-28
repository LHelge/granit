---
id: zem.8h
title: "Cut over: remove the Tauri frontend, Node, Trunk and wasm"
status: done
priority: P1
created: "2026-11-26T21:10:30.012817Z"
updated: "2026-11-28T16:51:55.747541002Z"
tags:
  - gpui
  - port
  - infra
depends_on:
  - zem.4k
  - zem.up
  - zem.2u
  - zem.5c
  - zem.nj
  - zem.hs
  - zem.8j
  - zem.kq
  - zem.t7
  - zem.nb
  - zem.33
  - zem.ru
  - zem.cn
  - zem.dz
  - zem.7j
  - zem.ub
  - zem.th
  - zem.s9
  - zem.vz
  - zem.an
  - zem.q5
---

## Summary

Once the GPUI app has feature parity, delete the old frontend and its toolchain so the build is cargo-only.

## Acceptance Criteria

- [ ] Removed: the `granit-ui` crate (`src/`), `index.html`, Trunk config, `js/`, `package.json`, `package-lock.json`, Tailwind/DaisyUI and esbuild config, `build/`
- [ ] `src-tauri/` reduced to nothing that is still used, or removed, along with `tauri.conf.json` once the updater no longer needs it
- [ ] CI runs fmt, clippy and tests for the remaining crates only; no `npm`, no wasm target, no wasm-pack
- [ ] The `.githooks/` `pre-commit` and `pre-push` hooks match the new CI
- [ ] `CLAUDE.md` describes the new layout, build and architecture
- [ ] A clean clone builds and runs with `cargo` alone

## Implementation Notes

- Do this as the last feature step, in one focused commit per concern if it gets large; release notes are generated from commit messages.
- Keep `granit-types` only if something still needs it after the IPC layer is gone.

## Testing

- CI green on the cut-over branch; a release dry run
## Decisions (owner, 2026-11-28)

- **The GPUI binary is renamed `granit` here**, once the Tauri package no longer owns the name. cargo-packager names the Linux packages after it (`granit_<version>_amd64.deb`, `granit_<version>_x86_64.AppImage`); the macOS bundle's executable follows. Update the workflow's `otool` path, the packager comments and the docs' install commands with it.
- Move the icons and the bundled embedding model out of `src-tauri/` (the packager config in `granit-app/Cargo.toml` points there).
- Mermaid and presentations are not rebuilt first (`zem.t7`): the mermaid bundle and the presentation window go with the Tauri app; the presentation rendering in `granit-core` stays.
- `granit-core` still offers presentations to the agent: the `presentations` prompt variable, the default system prompt's text about them, the `presentation` argument of the note tools, and templates copying the field. The docs no longer mention any of it; decide here whether the agent keeps it while the app cannot present.
- `ci.yml` still builds and tests the Tauri app and the wasm frontend; the release workflow no longer does.

## Done (2026-11-28)

Landed as `21844df` (binary `granit`, icons and model in `granit-app/`) and `44a9bc1` (Tauri app and web toolchain removed). Workspace clippy and the tests pass; the Linux packages build under the new names and the AppImage loads the bundled model; CI and a Windows installer build (run 46166831420) are green.

- The agent keeps its presentation knowledge and the core its presentation rendering (owner informed; `74m` may show them in the browser).
- Left for the first release: the macOS bundle executable name (`Contents/MacOS/granit`, assumed by the workflow's check), the installer run over a real Tauri install, and an old Tauri app updating to this one (`zem.8j`, `zem.nb`).
- Follow-ups not done: stale `npm`/`wasm-pack` permissions in `.claude/settings.json`; the 98 MB Linux binary; the unreferenced `app-icon.png`; the `TAURI_SIGNING_*` secret names.
