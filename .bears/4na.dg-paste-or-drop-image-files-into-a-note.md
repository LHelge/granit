---
id: 4na.dg
title: Paste or drop image files into a note
status: done
priority: P2
created: "2026-12-01T18:28:40.018933294Z"
updated: "2026-12-01T22:54:50.283731694Z"
tags:
  - editor
depends_on:
  - 4na.5e
attempts: 1
---

## Summary

An image file copied in the file manager and pasted, or dragged from the file manager onto the note, is copied into the images folder and linked, like a pasted clipboard image.

## Acceptance Criteria

- [ ] Paste with `ClipboardEntry::ExternalPaths` on the clipboard (zorite-editor passes that paste on): each path that is an image file the editor can show (the formats of `note_view/images.rs`) is copied into the cave through the core (a `Cave` method beside `save_image` that copies a file, keeping its extension and the naming rule) and one `![](link)` line is inserted per image, in order, as one undo step
- [ ] Dropping files on the note's page (GPUI `on_drop::<ExternalPaths>` on the note view's scroll container; zorite-editor has no drop handling of its own) does the same at the caret
- [ ] A file already inside the cave is linked where it is, not copied
- [ ] Paths that are not images are skipped, and the header says how many were skipped; nothing else is inserted for them
- [ ] Tests: core copy and the in-cave case; `#[gpui::test]`s for a paste and a drop of two files, one of them not an image
- [ ] Docs: the images section of `docs/content/wiki/notes-and-markdown.md`, `CLAUDE.md`

## Implementation Notes

- Build on `eut`-era seams from the clipboard-paste task: the `cave_ops` save operation, the insert-on-its-own-line helper, the header error.
- Check how the explorer's drag and drop coexists with an external-file drop on the page (different drag payload types, so they should not collide).

## Edge Cases

- A drop while the review of agent changes is shown, or with the view locked: refused.
- A dropped folder: skipped.
- A file that cannot be read: reported, the others still go in.
