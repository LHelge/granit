---
id: gve.uj
title: "fix(agent): notes the agent writes directly reach the note-context index"
status: done
priority: P2
created: "2026-11-29T15:38:40.103861360Z"
updated: "2026-11-29T17:29:22.644868706Z"
tags:
  - agent
  - backend
attempts: 1
---

## Summary

Agent tools that write a note at once (`create_note`, `edit_note` / `append_note` / `update_note` on a brain-folder note while review is on, every body edit while review is off, header changes) write through `Cave` directly, not through the app's `cave_ops`, so `schedule_index_update` never runs for them. `semantic_search` and Ask mode's note context do not see those changes until the next mtime-based rebuild on cave open. Found in the epic review of `gve` (writing.rs:333/428/522 at the time): it predates the epic, but the brain folder makes it the common case, since an ingest writes many pages at once.

## Acceptance Criteria

- [ ] A note created or rewritten by an agent tool is re-embedded (debounced, like a UI save), and one deleted or moved by an agent tool is removed or re-keyed, without reopening the cave
- [ ] The update path stays in `granit-core` or `cave_ops` (no index logic in the chat view); kept and rejected staged edits still go through `review_ops` / `cave_ops` as now
- [ ] A test: after an agent write, `search_passages` finds the new text once the debounce has passed

## Notes

- The chat already emits `CaveEvent::NotesChanged` when a tool ends (`ChatPanel::on_item`); hooking the index there would need the slugs a tool touched. Doing it in the core (the index updating itself from the tools' writes, it already has a tokio handle for debounced updates) may be simpler.
- Related: a brain page open in the editor with unsaved typing is overwritten by its next autosave after an agent write (the documented pending-edits behaviour).