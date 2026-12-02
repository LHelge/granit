---
id: duj.wg
title: Build the search index only from a scanned cave, off the async runtime
status: done
priority: P1
created: "2026-12-02T20:16:06.115261803Z"
updated: "2026-12-02T20:50:01.835588024Z"
tags:
  - agent
  - backend
attempts: 1
---

## Summary
`CaveVectorIndex::rebuild` and `update_note` (`granit-core/src/agent/vectordb.rs:271,441`, also `:161`) take `self.inner.cave.lock()` directly instead of going through `with_shared_cave`, so `ensure_scanned` is skipped: on a cave not scanned yet `note_paths()` is empty and `rebuild` would drop every entry and save an empty cache. Both are `async fn`s that stat every note and read every changed body under that lock on a runtime thread.

## Acceptance Criteria
- [ ] Both reach the cave through `with_shared_cave`, inside `spawn_blocking`: collect the `(slug, mtime, body)` list there, folded into the existing blocking step that splits passages.
- [ ] A rebuild on a freshly opened, not yet scanned cave indexes its notes and keeps a previously saved cache. Test.
- [ ] No cave lock is taken on a runtime thread in `vectordb.rs`.
- [ ] Docs: the RAG section of `architecture/agent.md` if it describes how the index reads the cave.

## Implementation Notes
- Lock order stays cave, then pending edits; the embedding model's mutex is already only locked inside `spawn_blocking`.
- Leave the error type alone here (`AgentError::Embedding(String)`): the "typed errors for the agent" task follows.