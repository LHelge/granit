---
id: dpa
title: "Epic: Review the agent's edits before they are written"
type: epic
status: open
priority: P2
created: "2026-11-28T21:40:52.086372220Z"
updated: "2026-11-28T21:40:52.086372220Z"
tags:
  - agent
  - frontend
  - backend
---

## Scope

When the agent changes the text of a note, the change is staged instead of written: the note shows a diff with Keep / Reject per change and for the whole note, the chat lists the notes waiting for review, and the sidebar marks them. Runs after the look-and-feel epic (`4mw`), whose note layout and chat panel it builds on.

Design: the "Reviewing the agent's edits" artboard, `design/Review.dc.html` (canvas https://claude.ai/artifact/4zqJPd2sfSU2asCzKccnVK).

Decisions:

- **Staged, not written.** The agent's `edit_note` and `update_note` put the new body in an in-memory staging area in `granit-core`; the file on disk changes only when a change is kept. The agent's own `read_note` sees the staged text, so a multi-step edit builds on itself.
- **A separate review view, not the editor.** `zorite-editor` cannot tint lines or be made read-only, so while a note has staged changes the note view shows the diff instead of the editor.
- **Only body edits are reviewed.** Creating, deleting, renaming and moving notes and folders, `open_daily_note`, `toggle_todo` and `write_agent_doc` stay immediate, as today.
- **In memory only.** Staged changes do not survive closing the cave or quitting; both ask first when any are waiting.
- **Can be switched off**: `agent.review_edits` (default on); off restores today's immediate writes.

Not in this epic: an Undo for a kept or rejected change (the mockup's "Kept · Undo" row), reviewing structural operations, persisting staged changes.

## Acceptance Criteria

- [ ] An agent body edit never changes a note on disk until it is kept, and a rejected one leaves no trace
- [ ] Changes can be kept or rejected one by one or all at once, from the note and from the chat
- [ ] Kept changes go through the normal save path (frontmatter kept, `modified_at` stamped, RAG index and backlinks updated, `NotesChanged` emitted)
- [ ] `CLAUDE.md` and `docs/content/wiki/ai-agent.md`, `agent-tools-and-rag.md` and `configuration.md` describe it
