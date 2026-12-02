---
id: duj.g4
title: Refuse a note whose name differs from another only by case
status: done
priority: P1
created: "2026-12-02T20:16:06.060012209Z"
updated: "2026-12-02T20:30:12.685378921Z"
tags:
  - backend
attempts: 1
---

## Summary
The cave rule says a slug is unique across the cave and matched case-insensitively, but uniqueness is checked with `self.notes.contains_key(name)` on a case-sensitive `HashMap`. `Volvo` can be created or renamed beside `volvo`; `lookup_slug` then returns whichever the map yields first, and `PendingEdits` (keyed by the lowercased slug) merges the two notes' staged edits.

## Acceptance Criteria
- [ ] A private `Cave::slug_taken(&self, name) -> bool` built on `lookup_slug` replaces the `contains_key` checks in create (`cave/mod.rs:536-547` `resolve_new_slug`), rename and relocate (`cave/notes.rs:400,482`), and the daily-note path (`cave/templates.rs:412`).
- [ ] Creating `Volvo` when `volvo` exists is refused with `AlreadyExists`; so is renaming or moving onto it. Tests for each.
- [ ] A case-only rename of the same note (`volvo` → `Volvo`) still works. Test.
- [ ] A cave holding two files whose stems differ only by case fails to open with `DuplicateSlug` naming both paths (`scan_recursive`, `cave/mod.rs:297,327`): detect on the lowercased stem. Test.
- [ ] Docs: `architecture/core.md` if it describes the uniqueness check; the wiki page that explains note names if it does not already say names are case-insensitive.

## Edge Cases
- "untitled" auto-numbering must use the same check.
- macOS and Windows file systems are case-insensitive: the case-only rename must go through `is_same_file` (`cave/helpers.rs`) as today.
- An existing cave with such a pair stops opening: the error message must tell the user which two files to rename.