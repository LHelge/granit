---
id: t8d.zf
title: "feat(chat): the conversation is still there when you reopen the cave"
status: done
priority: P3
created: "2026-11-29T01:00:50.825888624Z"
updated: "2026-11-29T07:52:48.378674024Z"
tags:
  - agent
  - frontend
  - backend
depends_on:
  - t8d.wd
attempts: 1
---

## Summary
The chat is lost when the app closes or another cave opens. Save the current conversation of a cave and restore it when the cave opens again: the transcript as it was shown, and the agent's history so the model still knows what was said and done. One conversation per cave, no list of past ones.

## Acceptance Criteria
- [ ] Core: `granit-core/src/cave/` (or `agent/`) reads and writes `.granit/conversation.json`: a format version, the provider type and model it was held with, the mode, the transcript's source, the per-turn reasoning the transcript needs, the agent's history messages (rig `Message`s, serialized as rig serializes them) and the usage totals. Written atomically (`write_atomic`)
- [ ] It is saved after every finished, stopped or failed turn, and deleted by New conversation
- [ ] On `CaveEvent::Opened` the chat restores it: the transcript shows as before (links resolved against the cave as it is now), the agent's history is filled once the agent is built (`ensure_agent`), the meter shows the saved usage
- [ ] It is restored only when the selected provider type, model and mode are the ones it was saved with; otherwise it is dropped (the same rule as today's "changing provider, model or mode clears the chat"), and those changes delete the file
- [ ] A file that fails to parse, has another format version, or whose messages rig no longer accepts is ignored and removed, with a log line; opening the cave never fails because of it
- [ ] The file is listed with the cave's caches in the docs, and is included in backups (it is part of the cave); say so in the docs
- [ ] Not restored: a running reply, the agent's staged edits (in memory only, as today), attached notes, a pending delete question
- [ ] `HostOptions::default()` in tests persists nothing unless a test asks for it; tests: save → reopen the cave → transcript and history are back and a follow-up message sends that history; model changed → dropped; corrupt file → ignored and removed; New conversation → file gone
- [ ] Docs: `docs/content/wiki/ai-agent.md`, `cave-rules.md` or wherever `.granit/` is described, `CLAUDE.md` (Cave model: the `.granit/` list; `chat/`)

## Implementation Notes
- `granit-app/src/chat/mod.rs` (`on_cave_event`, `finish`, `fail`, `stop_by_user`, `new_conversation`, `clear`), `transcript.rs` (rebuilding a `Transcript` from its source: the wiki-link rewriter's state is per streamed reply, so restore the finished document, not a mid-reply one), `granit-core/src/state.rs` (`ensure_agent`, the generation counter).
- Writes go through a new function in `cave_ops` or a small `chat_ops`, never directly from the view, and must not emit `NotesChanged`.
- The history can hold whole notes (tool results): the file may be some hundreds of kB; that is fine, but write it off the foreground.

## Edge Cases
- A cave switch while a reply runs: the reply is stopped first (`before_install`), then what arrived is saved for the old cave.
- An in-place restore replaces the cave folder and so the file: the restored cave shows the conversation saved in that snapshot, or none.
- Two windows are not supported by the app; no locking.
- The conversation may quote note text that was later deleted; that is accepted.