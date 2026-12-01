---
id: eut.9h
title: The presented slide follows the caret in the editor
status: done
priority: P3
created: "2026-12-01T17:05:04.751708613Z"
updated: "2026-12-01T18:22:05.072025508Z"
tags:
  - frontend
  - backend
depends_on:
  - eut.dw
  - eut.v6
attempts: 1
---

## Summary

While a note is presented and edited, the browser shows the slide the caret is in, so writing a deck needs no clicking between windows.

## Acceptance Criteria

- [ ] The core tells which slide a body byte offset belongs to (a function beside `render_slides`, from the same pulldown-cmark pass, so a `---` in code or a table never counts; an offset in a dropped empty slide maps to the next kept one)
- [ ] The app pushes the caret's slide with the debounced text push and when the caret moves to another slide; the server sends it over the SSE stream and the page goes there (with the usual transition), all steps of that slide shown
- [ ] Following stops for a browser tab once the presenter navigates in it by key or click, and resumes with `l` (documented); so presenting to an audience while the app is open is not disturbed
- [ ] Tests: the offset mapping in the core; a `#[gpui::test]` that a caret move reaches the server
- [ ] Docs: the Presentations wiki page, `CLAUDE.md`

## Implementation Notes

- Files: `granit-core/src/markdown/presentation.rs`, the server module, `granit-app/src/present_ops.rs`, `granit-app/src/note_view/`.

## Edge Cases

- The caret in the note's frontmatter-free body start maps to slide 0.
- Several tabs: each follows or not on its own.
