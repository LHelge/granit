---
id: duj.w5
title: Find images, link completions and alert completions with the core's parser
status: done
priority: P2
created: "2026-12-02T20:19:03.324461677Z"
updated: "2026-12-02T23:18:21.903445697Z"
tags:
  - editor
  - backend
depends_on:
  - duj.z5
attempts: 1
---

## Summary
The app has parsers the "one parser" rule forbids. `note_view/images.rs:50-71` (`image_sources`) and `:39-45` (`link_destination`) are a hand-rolled line scanner for `![alt](src)` that does not know code: its own test expects `four.png` from `` `![code](four.png)` ``, so files the editor never shows are read and decoded. "What is being typed at the caret" lives in the core for tags (`Markdown::tag_query`) but in the app for `[[` (`note_view/wiki_links.rs:50` `link_query`) and `> [!` (`note_view/alerts.rs:43` `alert_query`), each with its own line scan and caret clamping; `alerts.rs:14` `ALERT_TYPES` repeats the kinds the core knows (`granit-core/src/markdown/presentation.rs:1004`).

## Acceptance Criteria
- [ ] Image sources come from the core's parse (an image query beside `link_spans`, which already knows code ranges); an image written inside inline code or a code block is not loaded. Test.
- [ ] `cave_image_path` takes the raw destination, so the app's `link_destination` goes.
- [ ] `link_query` and `alert_query` are core queries beside `tag_query`; the alert kinds are exported from the core once and used by the editor's completion and the slide renderer. The app keeps ranking and the popup.
- [ ] Completion behaves as before for the cases the existing tests cover (`note_view/tests.rs`); add tests for a caret inside a code span (no completion) if that is what the core's spans say.
- [ ] Docs: `architecture/markdown.md` (entry points), `architecture/app-note-view.md` (images, completions).

## Edge Cases
- Angle-bracket destinations (`![a](<my image.png>)`), titles, and reference-style images: keep what worked.
- Per-keystroke cost: reuse the spans the editor already computes for links and tags instead of parsing again.