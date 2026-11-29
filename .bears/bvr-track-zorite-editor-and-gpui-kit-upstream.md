---
id: bvr
title: Track zorite-editor and GPUI Kit upstream
status: open
priority: P3
created: "2026-11-26T21:10:43.332797Z"
updated: "2026-11-28T21:10:58.941803721Z"
tags:
  - gpui
  - port
  - deps
depends_on:
  - zem.4k
---

## Summary

The port starts on a pinned, slightly old stack: gpui-kit 0.10 (0.11 pins a gpui-pre that zorite-editor 0.11.7 did not build with) and zorite-editor from the owner's fork branch. Move to released versions when upstream allows.

## Acceptance Criteria

- [x] When packetThrower/zorite-editor#5 is in a release, the `[patch.crates-io]` fork pin is removed (closes the last criterion of `baa.ac`); decide then whether the fresh-editor-per-note workaround stays
- [ ] When packetThrower/zorite-editor#6 (cached `line_starts`; layout was quadratic in note size, see `baa.s9`) is in a release, check that the 6,907-line fixture note scrolls smoothly. Until then the fork pin does not carry it, so large notes are slow
- [ ] When a zorite-editor release builds on the gpui-pre that a newer gpui-kit pins, move both, with one gpui-pre in `cargo tree`
- [ ] Note whether the official `gpui` crate (0.2.2 on 2026-11-26) has caught up and whether to switch from `gpui-pre`
- [ ] Upstream any editor fixes found during the port (e.g. the `$$` fence split or CRLF Enter, if they are editor bugs)

## Implementation Notes

- Check crates.io for `zorite-editor`, `gpui-kit`, `gpui-pre` and `gpui` before starting.
- After rebasing the fork branch, `cargo update -p zorite-editor` refreshes the lockfile.

## Testing

- Full test suite and a manual run of the app after each bump
## Upstream items found during the port (2026-11-27)

Workarounds in `granit-app/src/note_view/` that an upstream zorite-editor change would remove:

- `$$` split on load: `normalize_loaded` (`src/lib.rs` ~387, from `set_text` ~1235 / `with_text`) runs `normalize_math_fences`. Needs a non-normalizing load (`set_text_raw` or an option) or `EditorState::clear_history()`; removes `load_text`'s `replace_range` and the `undo_floor` guard.
- `$$` split while typing: `apply_auto_replace` (~1434) calls `normalize_math_at` (~4223). Needs a switch (`set_math_normalization(false)`); removes the always-firing empty `set_auto_replace` rule.
- CRLF: `EditorState::newline` (~2433-2514) inserts bare `\n` and paste (~2945) converts CRLF to LF. Needs line-ending preservation; the host-side `save::LineEnding` conversion can stay.
- No selection setter: `NoteView::select_range` fakes one with `replace_and_mark_text_in_range` + `unmark_text` and swallows the `Changed` echo (`selection_echo`). Needs a public `select_range(range)`. Re-check this workaround whenever the zorite pin moves: if the echo stops firing, the next real edit is swallowed.
- No multi-cursor: select-next moves the single selection instead of adding one.
- Optional: route Copy/Cut through `set_clipboard_writer` to put HTML on normal copies (`granit-app/src/clipboard.rs`).

## zorite-editor 0.11.8 (2026-11-28)

Both PRs (#5, #6) are in 0.11.8; the `[patch.crates-io]` fork pin is gone and `granit-app` requires 0.11.8. Still one `gpui-pre` in the lock file; the app's 248 tests pass. Not yet done by hand: scrolling the 6,907-line note, and the decision on the fresh-editor-per-note workaround.

## Look-and-feel requests (2026-11-28, epic `4mw`)

The design mockups (`design/Main.dc.html`) ask for editor styling that zorite-editor 0.11.8 fixes in the crate, so `note_view/style.rs` does not set it and nothing works around it:

- Line height: `LINE_HEIGHT_RATIO` is 1.45; the mockup uses about 1.65.
- Heading sizes (1.8 / 1.5 / 1.3 / 1.15 / 1.05), heading weight and colour.
- Separate backgrounds for inline code and fenced blocks: `SyntaxStyle::code_bg` is one key for both (the mockup has inline code on `surface0` and blocks on `mantle`).
- Links without an underline, and broken links with a dashed danger underline (the editor draws its own diagnostic underline).
- Block radii and paddings (code blocks, alerts), a language label on code blocks, find-match colours, and the selection menu's `TEXT_COLORS` / `HIGHLIGHT_COLORS` swatches.

Each would be a host-set option upstream (`SyntaxStyle` fields or editor options).

## Fork pin, inline markup in headings (2026-11-29, `98d`)

`[patch.crates-io]` pins the fork at `4029133` (branch `fix/heading-inline`: inline markup in headings is scanned, a trailing `{#id}` attribute block left plain), stacked on `2dea6ab` (packetThrower/zorite-editor#8 diagnostic style, #9 link hover style). The fix's upstream PR is not opened yet. Drop the pin once a release has all three.
