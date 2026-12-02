---
id: kug
title: Keep the search index current when a run is stopped mid-write
status: open
priority: P3
created: "2026-12-02T22:32:11.193312445Z"
updated: "2026-12-02T22:32:11.193312445Z"
---

Since duj.hu the agent's cave tools run in spawn_blocking through `on_cave` (granit-core/src/agent/tools/mod.rs). If the user stops a run (granit-app/src/chat/mod.rs `stop_by_user`) while a writing tool's closure runs, the write completes but the dropped tool future skips `index.changed`/`removed`: the RAG index stays stale until the next cave open's rebuild, and the explorer may miss the change until the next event.

Acceptance:
- A write that completes after a stop still reaches the RAG index (e.g. the index update runs from the blocking task, not the dropped future).
- A test stops a run mid-write and checks the index.