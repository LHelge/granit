---
id: cec
title: A pasted clipboard image is written to disk on the UI thread
status: done
priority: P3
created: "2026-12-01T23:03:23.773984897Z"
updated: "2026-12-01T23:23:50.111690837Z"
tags:
  - editor
attempts: 1
---

## Summary

Found in the epic review of the images epic (4na). `NoteView::finish_image_paste` (`granit-app/src/note_view/paste.rs`) calls `cave_ops::save_image`, which writes the encoded bytes and syncs the file on the foreground while holding the cave lock; only the clipboard read and the encoding run on the background executor. A multi-MB screenshot blocks the window for the write. Dropped and pasted files already copy off the UI thread (`cave_ops::copy_images`, `Cave::start_image_copy` + `ImageCopy::finish`).

## Acceptance Criteria

- [ ] A pasted clipboard image reserves its name under the cave lock and writes its bytes on the background executor, like a copied file (the core's `reserve_image` / `NewImage::fill` split)
- [ ] A result arriving after another document was opened still inserts nothing; tests as for the file copy
