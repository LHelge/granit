---
id: jbx
title: Read note frontmatter outside the cave lock when listing notes
status: open
priority: P2
created: "2026-12-02T20:49:32.423746679Z"
updated: "2026-12-02T20:49:32.423746679Z"
tags:
  - backend
---

## Summary
Since duj.76 the explorer, favorites, todos and tags panels read the cave on the background executor, but `Cave::list_notes` (`granit-core/src/cave/notes.rs`) reads every note's frontmatter from disk while it holds the cave mutex. On a large cave a save starts that read, and any foreground `with_cave` meanwhile (the next debounced save, the review or calendar reads) blocks the window until it finishes: the stall moved from the file read to the lock wait.

## Acceptance Criteria
- [ ] Listing notes takes the note paths under the lock and reads frontmatter after releasing it; a note removed in between is skipped, not an error.
- [ ] The views that list notes in the background use it.
- [ ] Test: a foreground cave call is not blocked for the duration of a listing (or a design note on why a narrower fix was chosen).
- [ ] Docs: `architecture/core.md` / `app-workspace.md` where the lock or the refresh is described.