---
id: 4na.5e
title: Paste an image from the clipboard into a note
status: done
priority: P1
created: "2026-12-01T18:28:20.395291206Z"
updated: "2026-12-01T22:42:45.214452121Z"
tags:
  - backend
  - editor
depends_on:
  - 4na.6m
attempts: 1
---

## Summary

Pasting while the clipboard holds an image (a screenshot, a copied picture) saves it as a file in the cave's images folder and inserts a Markdown image link at the caret, which the editor then shows as the picture.

## Acceptance Criteria

- [ ] Core: `Cave::save_image(note_slug, bytes, extension) -> Result<SavedImage { relative_path, link }, CaveError>` writes the file into the images folder (created when missing), or beside the note when none is set. Name `<note slug>-<YYYYMMDD>-<HHMMSS>.<ext>` in local time, `-2`, `-3`… on collision. `link` is what goes inside `![](…)`: `/<folder>/<name>` from the cave root with a folder set, the bare file name beside the note; percent-encode or angle-bracket what Markdown needs (spaces in a slug), and check it round-trips through `granit_core::markdown::cave_image_path`
- [ ] App: a `cave_ops` operation over it. The note view handles the editor's `Paste` action when it propagates (zorite-editor passes it on when the clipboard has no text): an image on the clipboard is encoded as PNG off the UI thread, saved, and `![](link)` is inserted on its own line at the caret (a blank line before and after as needed, since the editor draws only image lines); one undo step
- [ ] Reading the clipboard image: GPUI's `ClipboardEntry::Image` where the platform provides it, else `arboard::Clipboard::get_image` (already a dependency, see `granit-app/src/clipboard.rs`). State in the commit which path each OS takes and what was tried on Linux (X11 and Wayland)
- [ ] Notes only for the folder rule; in a template, skill or task the paste saves beside that document (their image bases are in `note_view/images.rs`) or is refused with a header error, whichever the code makes simple; say which
- [ ] A failed save shows as the note header's error and inserts nothing
- [ ] The picture shows without a reload (the `ImageCache` is asked for the new file)
- [ ] Tests: core naming, collisions, both link forms, a slug with a space; a `#[gpui::test]` with a fake clipboard image (the pattern of `RichClipboard` in `clipboard.rs`: tests never touch the real clipboard)
- [ ] Docs: `docs/content/wiki/notes-and-markdown.md` (images section), `CLAUDE.md` (cave model, `cave_ops`, note view Images)

## Implementation Notes

- zorite-editor 0.11's `paste` (its `lib.rs`): text is inserted unless the clipboard has `ExternalPaths`; with no text it calls `cx.propagate()`. Handle the action on the note view's root, in the `NoteView` key context.
- `granit-app/src/note_view/images.rs` (`ImageBase`, `ImageCache`, supported formats), `granit_core::markdown::cave_image_path`.
- The save goes through `cave_ops` like every cave write; it emits no `NotesChanged` by itself (no note changed until the link is inserted and saved by the editor's own save path).

## Edge Cases

- A clipboard with both text and an image (a copied cell from a spreadsheet, a browser selection): text wins, as today.
- A very large image: encoding must not block the window; no size limit for now.
- The note is renamed later: the file keeps its name.
