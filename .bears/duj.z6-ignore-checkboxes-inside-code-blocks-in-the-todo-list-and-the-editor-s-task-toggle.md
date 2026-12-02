---
id: duj.z6
title: Ignore checkboxes inside code blocks in the todo list and the editor's task toggle
status: done
priority: P1
created: "2026-12-02T20:17:13.647107603Z"
updated: "2026-12-02T21:47:09.234573614Z"
tags:
  - backend
  - editor
depends_on:
  - duj.7w
attempts: 1
---

## Summary
Three grammars decide what a task line is. `cave/todos.rs:21,52,107` (`parse_checkbox`, `note_todos`) scans raw file lines with no knowledge of code fences or frontmatter, so `list_todos` lists a `- [ ]` inside a fenced block and `toggle_todo` toggles it; `Markdown::checkbox_source_lines` already knows better, and the doc at `todos.rs:210-214` describes the divergence. The editor's toggle (`granit-app/src/note_view/commands.rs:68-134`, `list_marker_len`, `toggle_tasks`) is a third grammar: it accepts `- [ ]` at end of line and any digit count, the core requires a space after `]` and caps the digits.

## Acceptance Criteria
- [ ] `note_todos` keeps only the lines `Markdown::checkbox_source_lines()` reports: a checkbox in a fenced or indented code block, or in frontmatter, is not a todo. Tests for `list_todos` and `toggle_todo`.
- [ ] The core exposes one pure function for the editor's toggle (e.g. `Markdown::toggle_task_line(line) -> the edit`), built on the same checkbox grammar; `commands.rs` keeps only the selection and caret arithmetic and its own `list_marker_len` goes.
- [ ] A line the editor turns into a task is listed by the Todos panel, and the reverse. Test with the lines the two grammars disagreed on.
- [ ] `Cave::toggle_todo_by_index` (`todos.rs:215`, "used by the reader view" of the Tauri app, called only by its own tests) is removed.
- [ ] Docs: `architecture/markdown.md` (the single parser), the wiki's todos page if it says what counts as a task.

## Edge Cases
- CRLF bodies; nested lists; ordered-list tasks (`1. [ ]`).
- The agent's todo tools (`agent/tools/todos.rs`) see the same list.