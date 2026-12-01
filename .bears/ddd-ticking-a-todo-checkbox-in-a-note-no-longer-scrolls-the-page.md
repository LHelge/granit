---
id: ddd
title: Ticking a todo checkbox in a note no longer scrolls the page
status: open
priority: P1
created: "2026-12-01T22:15:11.846645891Z"
updated: "2026-12-01T22:15:11.846645891Z"
tags:
  - editor
  - frontend
---

## Summary
GitHub issue #47: clicking a task checkbox in a long note makes the page jump (to the bottom, when the caret is at the end of the note). The click toggles the box without moving the caret, and the note view answers every text change by scrolling the caret into view, wherever it is. After the fix a checkbox click leaves the scroll position alone.

## Cause (read from the code, not reproduced in the running app)
- zorite-editor 0.11.8, `src/lib.rs` (the mouse-down handler, `checkbox_at`): a press on a checkbox rewrites the line and emits `EditorEvent::Changed`; it deliberately does not place the caret.
- `granit-app/src/note_view/mod.rs`, `on_editor_event`: `EditorEvent::Changed` → `note_edited`, which ends with `self.follow_caret(window, cx)`; `follow_caret` scrolls `note-scroll` so the caret is in the viewport (`style::scroll_caret_into_view`). With the caret off-screen (the end of the note the user typed last, or the top) the page jumps there.

## Acceptance Criteria
- [ ] Clicking a task checkbox in the editor toggles it and leaves the page's scroll offset unchanged, whether the caret is above, below or inside the viewport.
- [ ] Typing, pasting, Enter, Backspace, undo/redo and `TOGGLE_TASK_KEY` (which acts at the caret) still keep the caret in view as today.
- [ ] The edit is still saved, pushed to a presented deck and counted as an edit like any other change.
- [ ] A `#[gpui::test]`: a long note, caret at the end, scrolled to the top; a click on a checkbox near the top toggles it and the scroll offset stays. A second test (or the existing ones) shows typing with the caret below the viewport still scrolls to it.
- [ ] Close GitHub issue #47 from the commit (`Fixes #47`).
- [ ] CLAUDE.md: the note view's Layout paragraph, where caret-into-view is described.

## Implementation Notes
- Recommended rule: a text change follows the caret only when the caret moved with it. Keep the caret offset last seen (`EditorState::cursor`, already read for presenting) in the view; on `Changed`, call `follow_caret` only if the offset differs from it. A checkbox click changes text with the same caret; typing always moves it. Forward delete changes text without moving the caret, but the caret is then on screen already, so nothing is lost.
- `note_edited` is also called from `commands.rs` (line ~242 calls `follow_caret` directly); leave those paths as they are.
- Do not fix it by scrolling to the clicked row: the row is already where the user clicked.
- No zorite-editor change is needed. If the rule above turns out too broad, the alternative is to tell a checkbox click apart by comparing the changed line, which is more code for the same result.

## Edge Cases
- A note shorter than the viewport: nothing to scroll either way.
- Ticking a checkbox while the find bar is open, or while the note is presented: unchanged behaviour apart from the scroll.
- The todos panel's checkbox goes through `cave_ops::toggle_todo` and reloads a clean note; check that this reload does not move the page either, and if it does, note it on the task rather than widening the fix silently.
