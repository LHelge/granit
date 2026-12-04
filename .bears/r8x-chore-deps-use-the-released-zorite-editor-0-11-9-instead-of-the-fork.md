---
id: r8x
title: "chore(deps): use the released zorite-editor 0.11.9 instead of the fork"
status: open
priority: P2
created: "2026-12-04T17:41:20.381548393Z"
updated: "2026-12-04T17:41:20.381548393Z"
tags:
  - editor
  - deps
---

## Summary

zorite-editor 0.11.9 is released with the owner's changes that Granit has been taking from the fork (`LHelge/zorite-editor` at `656489c`). Depend on the release and drop the `[patch.crates-io]` pin, so the editor comes from crates.io again.

## Acceptance Criteria

- [ ] Before changing anything, confirm 0.11.9 holds everything the fork pin carries, as listed in the comment above `[patch.crates-io]` in the root `Cargo.toml`: the broken-link `DiagnosticStyle` and `LinkHoverStyle` (packetThrower/zorite-editor#8 and #9), inline markup in headings (fork branch `fix/heading-inline`), and labels for aliased wiki links (fork branch `fix/wiki-alias`). If one is missing, stop and report it instead of switching
- [ ] `granit-app` requires `zorite-editor` 0.11.9 (changed with `cargo add`, not by hand)
- [ ] The `[patch.crates-io]` section and its comment are removed from the root `Cargo.toml`
- [ ] `Cargo.lock` has `zorite-editor` from the crates.io registry, and still exactly one `gpui-pre` (`cargo tree -d` shows no second one)
- [ ] `zorite-markdown` is moved only if 0.11.9 requires a newer one
- [ ] `cargo test -p granit-app` passes, and the app is run once on a cave to check by eye: a broken link's style, link hover, bold or code inside a heading, and an aliased wiki link showing only its label
- [ ] `bvr` gets a dated note that the fork pin is gone again (its other criteria stay open)
- [ ] Docs: any mention of the fork pin in `architecture/` or `.claude/rules/` is removed; no user-facing change, so no wiki change

## Implementation Notes

- Files: root `Cargo.toml` (the patch section near the end), `granit-app/Cargo.toml` (`zorite-editor = "0.11.8"`), `Cargo.lock`
- Read the 0.11.9 changelog for API changes beyond the owner's PRs; the editor is used in `granit-app/src/note_view/`
- `bvr` notes a workaround to re-check whenever the zorite version moves: `NoteView::select_range` swallows a `Changed` echo (`selection_echo`); if 0.11.9 stops firing that echo, the next real edit would be swallowed

## Edge Cases

- 0.11.9 pins a different `gpui-pre` than GPUI Kit 0.10 does: do not switch; report it, since that is the larger move `bvr` tracks
- Not part of the backup server epic (`xmt`); it can be done before or alongside it
