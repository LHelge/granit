---
id: 4na
title: "Images and diagrams: paste images into notes, mermaid in notes and on slides"
type: epic
status: open
priority: P2
created: "2026-12-01T18:27:56.791363674Z"
updated: "2026-12-01T18:27:56.791363674Z"
tags:
  - editor
---

## Summary

Two things notes and slides are missing. **Images**: the editor already shows `![](src)` lines as pictures, but getting a picture into the cave is manual. A cave gets an images folder (a setting like the brain and daily-note folders), and an image pasted from the clipboard, or an image file pasted or dropped, is saved there and linked from the note. **Diagrams**: zorite-editor has a hook for drawing ` ```mermaid ` blocks from a bitmap the host supplies (`set_block_mermaid_provider`), so a pure-Rust Mermaid renderer would give diagrams in notes, and the same SVG on slides from the presentation server, with no JavaScript bundle. Whether such a renderer is good enough is unknown, so that half starts with a spike and its two feature tasks stand or fall with the result.

## Design decisions (discussed with the user, 2026-12-01)

- **Images folder**: `images_folder` in the cave config, optional, picked in the settings like the brain folder. Unset: an image is saved beside the note.
- **Link form**: from the cave root, `![](/images/name.png)` (a leading `/` already resolves from the cave root in `granit_core::markdown::cave_image_path`, and the presentation server serves it), so the link survives the note moving. Beside the note it is the bare file name.
- **File name**: `<note slug>-<YYYYMMDD>-<HHMMSS>.<ext>`, a numeric suffix on collision.
- **Deferred**: finding images no note links to; resizing or compressing; an image inside a line of text (the editor draws only image lines).
- **Mermaid**: one renderer in `granit-core` (source to SVG), used by the editor's provider and by the slide renderer. No mermaid.js.

## Acceptance Criteria

- [ ] An image on the clipboard pastes into a note as a saved file and a link, shown inline
- [ ] Image files pasted or dropped do the same
- [ ] The images folder is chosen in the settings and marked in the explorer
- [ ] The mermaid spike has a written recommendation; if it is "go", mermaid blocks render in notes and on slides, else the two tasks are cancelled with the reason
- [ ] `CLAUDE.md` and the wiki describe all of it
