---
id: pqk
title: Decide how to work with image files from within Granit
status: open
priority: P3
created: "2026-12-01T23:17:22.337023459Z"
updated: "2026-12-01T23:17:22.337023459Z"
tags:
  - editor
  - design
---

## Summary

Since the images epic (4na) pasted and dropped images are saved in the cave (the images folder, or beside the note), but Granit shows them nowhere except inline in the note that links them: the explorer lists only notes and folders, so an images folder looks empty. Raised by the user on 2026-12-02: they are not sure the files belong in the tree view, but want some way to interact with image files from within Granit. This task is to think that through and decide, with the user, before anything is built; it ends with a decision and follow-up tasks, not a feature.

## Questions to answer

- Where images are seen: rows in the explorer tree, a panel of their own (a gallery of the images folder), only from the image in the note (a context menu or hover actions on the picture), or a combination
- What can be done with one: reveal in the file manager, open in the system viewer, rename (rewriting the links to it, as a note rename does), move, delete (with a warning when notes still link to it), copy its link
- Finding images no note links to (deferred in 4na) and notes linking to a missing image: is that part of this, e.g. a list like the broken links
- Whether images outside the images folder (beside notes, anywhere in the cave) are treated the same
- What the core needs: a listing of non-note files, an index of which notes link which images (kept in sync like the backlinks)

## Acceptance Criteria

- [ ] The options are laid out with their cost, discussed with the user, and one is chosen
- [ ] The decision is written into this task and the work is planned as tasks (or an epic)
