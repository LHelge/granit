---
title: Todos
category: Notes & Writing
tags: [todos, tasks, checkboxes]
---

Granit turns Markdown task checkboxes scattered across your notes into a single, cave-wide todo list. Tasks live inline in the notes where they belong, and the Todos tab in the [[explorer]] gathers them so you can see everything outstanding in one place. Toggle a task in the editor or in the Todos tab and the change is written straight back to its note.

# Task checkboxes

A todo is an ordinary Markdown task-list item:

```markdown
- [ ] Outstanding task
- [x] Completed task
1. [ ] Numbered lists work too
```

Any list marker works (`-`, `*`, `+`, `1.`, `1)`), at any nesting level. A checkbox inside a code block (fenced or indented) or in the frontmatter is example text, not a task, and is not listed. Pressing `Cmd/Ctrl+L` in the editor makes a line a task by these same rules, so whatever it turns into a task shows up in the Todos tab.

You can write tasks anywhere — in project notes, in [[daily-notes]], or in scratch notes. Granit parses them from the note body; see [[notes-and-markdown#task-list-checkboxes]] for how they show in the editor.

# The Todos tab

The Todos tab in the [[explorer]] aggregates task-list items from across the whole cave, grouped by note. Outstanding tasks come first; completed ones are folded under **Completed**. Click a task to open its note with that line at the top.

# Toggling a task

Each task in the Todos tab has its own checkbox. Checking or unchecking it updates the underlying Markdown in the note file — if the note is open with unsaved edits, they are saved first, and the right task is found even when lines have moved. In the editor, click a checkbox or press `Cmd/Ctrl+L` on its line. Either way the note and the Todos tab stay in sync. Checkboxes in the agent chat display state only.
