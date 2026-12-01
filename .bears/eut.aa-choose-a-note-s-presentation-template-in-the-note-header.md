---
id: eut.aa
title: Choose a note's presentation template in the note header
status: done
priority: P2
created: "2026-12-01T17:04:29.300971896Z"
updated: "2026-12-01T17:40:00.587805694Z"
tags:
  - frontend
depends_on:
  - eut.29
attempts: 1
---

## Summary

The `presentation` frontmatter field can only be set by the agent or by hand today. Give the Present button a small menu that lists the templates and writes the choice, so a deck's look is picked in the app.

## Acceptance Criteria

- [ ] Beside the Present button a dropdown lists "Default" (unsets the field) and the cave's templates (`Cave::list_presentations`), the note's current one checked; a template named in the note but missing from the cave is shown as an extra, checked row (like the brain folder's picker)
- [ ] A pick writes only the `presentation` key through a `cave_ops` operation over the core's `set_note_presentation` (flushing the editor's pending edits first, like `NoteView::edit_header`), emits `NotesChanged`, and a deck being presented switches template without a manual reload
- [ ] Debug selectors on the button and rows; `#[gpui::test]`s for listing, picking, unsetting and the missing-template row
- [ ] Docs: the Presentations wiki page and `CLAUDE.md` (note view top bar, `cave_ops`)

## Implementation Notes

- Pattern to follow: the chat's provider picker (`ui::icon_label` rows in a `PopupMenu`, check on the right) and `settings/agent.rs`'s `brain_folder_field` for the "configured but not listed" row.
- The server already reads the field per render (`eut.m5`); the page must reload its stylesheet link when the template changed, so include the template name in what the change event / fragment carries.

## Edge Cases

- No templates in the cave: only "Default".
- Template names are matched as the core does (`Cave::presentation_path`).
