---
id: 4mw.5b
title: Note as a centred page with a quieter header
status: done
priority: P1
created: "2026-11-28T21:23:00.548230891Z"
updated: "2026-11-28T22:09:20.660622935Z"
tags:
  - frontend
  - editor
  - theme
depends_on:
  - 4mw.25
attempts: 1
---

## Summary
Visual-design task (the orchestrator does this one). Lay the open note out as on the canvas' "Main window": a 44 px top bar (folder path and note name as a breadcrumb, save state as a small dot with a word, and the find, copy, favorite and chat-toggle buttons on the right), then one scrolling, centred column (max 680 px) holding the icon and title as a real heading, tag pills, one muted meta line (created, modified, words, reading time, "N backlinks"), a rule, and the editor.

## Acceptance Criteria
- [ ] The header content (icon, title, tags, meta line, backlinks) scrolls with the note in the same centred column as the editor; only the top bar stays fixed. If `zorite-editor` cannot share a scroll container with content above it, the header stays fixed but is centred to the same column, and the task says so in `CLAUDE.md`
- [ ] The editor's text column is centred with a max width of 680 px and at least 40 px side padding; in a narrow main area it uses the full width minus padding
- [ ] Title 30 px bold in the note font; a click still turns it into the rename input (Enter/blur renames, Escape cancels) without the layout jumping
- [ ] Tags are 22 px pills with a remove button on hover; "Add tag" is a dashed pill that becomes the input
- [ ] The meta line's "N backlinks" opens the backlinks list (the existing foldable section, shown below the meta line when open)
- [ ] The top bar's breadcrumb shows the note's folder path (nothing for a root note) and the kind badge for a template, skill or task; the chat toggle moves here from the sidebar rail and keeps `ToggleChat`
- [ ] Find bar, restore lock, header error display and the template/skill/task header variants (description input, no star, no backlinks) keep working; `note_view/tests.rs` updated
- [ ] Docs: `notes-and-markdown.md` where it describes the header; the Header bullet under `note_view/` in `CLAUDE.md`

## Implementation Notes
- `note_view/header.rs`, `note_view/mod.rs` (layout, scroll handle in `style.rs`: caret-into-view must still work with the header in the scroll container), `note_view/find.rs` (bar placement under the top bar), `workspace.rs` (chat toggle removed from the rail)
- The repo owner is less experienced with GPUI: explain the scroll-container decision in the commit body

## Edge Cases
- Very long titles wrap; they do not push the buttons out
- `Reveal::{Anchor, Line, Offset}` scroll-to-top positions must account for the header now being inside the scroll area
- With the chat hidden and the sidebar hidden, the column stays centred in the window
