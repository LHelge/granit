---
id: 3av
title: "fix(agent): a slow index build of the previous cave never lands in the next one"
status: open
priority: P2
created: "2026-11-29T08:21:23.845543836Z"
updated: "2026-11-29T08:21:23.845543836Z"
tags:
  - agent
  - backend
---

## Summary
Found in the epic review of the agent epic (t8d); it predates the epic. `sync_vector_index` for a newly opened cave sets the index to `None`, but does not cancel the old cave's build task while that task is still loading the embedding model. If the task finishes after the switch, it calls `set_vector_index(Some(old index))` on the core that now holds the new cave. Until the new cave's own build finishes and replaces it, `semantic_search` and Ask mode search the old cave's embeddings. Since the passage index (t8d.3v) stores passage text, Ask mode could then put text of the previous cave's notes into a prompt about the new cave.

## Acceptance Criteria
- [ ] An index is installed only if the cave it was built for is still the open one (a token or a cave-path check in `build_vector_index` before `set_vector_index`), and a superseded build is cancelled as early as possible
- [ ] Test: start a build for cave A, switch to cave B before it finishes, let A's build finish: the core's index is none or B's, never A's
- [ ] Docs: CLAUDE.md (RAG)

## Implementation Notes
- `granit-core/src/open.rs` (`sync_vector_index`, `build_vector_index`), `granit-core/src/agent/vectordb.rs` (`cancel`).