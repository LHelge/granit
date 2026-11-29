---
id: dxp
title: "fix(agent): a note the agent deletes while it is open closes in the editor"
status: open
priority: P2
created: "2026-11-29T08:09:50.213946850Z"
updated: "2026-11-29T08:09:50.213946850Z"
tags:
  - agent
  - frontend
---

## Summary
Noted in the agent epic (t8d.q6), not verified. After an agent tool call the chat emits `CaveEvent::NotesChanged` only, never `NotesRemoved`. The workspace closes the open note without saving on `NotesRemoved`; whether an open note that the agent deletes (or whose folder it deletes) is closed properly, or stays in the editor and is written back by the next autosave, is unknown.

## Acceptance Criteria
- [ ] First reproduce in a `gpui::test`: open a note, have a canned agent run delete it (allowing the delete), then edit/advance the autosave clock; record what happens
- [ ] If the note stays open or is recreated by a save: the chat emits `NotesRemoved` for notes a tool removed (the core returns which), and the editor closes it without saving
- [ ] The same for `delete_folder` and for `move_note` renaming the open note (`NoteRenamed`)
- [ ] Docs: CLAUDE.md (`chat/`, events) if events change