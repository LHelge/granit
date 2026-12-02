---
id: duj.na
title: Create daily notes the way every other note is created
status: done
priority: P1
created: "2026-12-02T20:17:13.629015904Z"
updated: "2026-12-02T21:11:40.731348608Z"
tags:
  - backend
depends_on:
  - duj.g4
attempts: 1
---

## Summary
`Cave::open_daily_note_for_date` (`cave/templates.rs:382-435`) re-implements the daily branch of `create_note` (`cave/notes.rs:112-151`, `cave/mod.rs:570-576`) with different behaviour: template errors are swallowed with `.ok()`, the template's icon is ignored, and the daily folder is created and written with no `check_containment`, so a symlinked daily folder writes outside the cave ("no path leaves the cave").

## Acceptance Criteria
- [ ] One private `Cave` function creates a note in a folder from a template; `create_note` and the daily note both use it.
- [ ] The daily folder goes through `check_containment`: a daily folder that is a symlink out of the cave is refused with the cave's path error. Test.
- [ ] A daily note takes its template's icon as any note does (fall back to the calendar icon when the template has none). Test.
- [ ] A template that fails to render is reported the way `create_note` reports it, unless the reviewer finds the silent fallback was deliberate for daily notes (then keep it and say why in a doc comment). Test either way.
- [ ] The daily-slug format `%Y-%m-%d` lives in `calendar.rs` only (`day_slug` and a `slug_date(&str) -> Option<NaiveDate>`), used by `Cave` (`templates.rs:267,355`) and `Month::of_slug` (`calendar.rs:65`); `Cave::parse_daily_note_slug`, an associated function that uses no `Cave`, goes.
- [ ] Docs: `architecture/core.md` if it describes daily notes; the wiki's daily-note page if the icon or error behaviour a user sees changes.

## Edge Cases
- The daily note already exists: it is opened, never rewritten.
- The configured template was deleted.