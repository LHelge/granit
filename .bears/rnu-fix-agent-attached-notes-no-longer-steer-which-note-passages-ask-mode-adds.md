---
id: rnu
title: "fix(agent): attached notes no longer steer which note passages Ask mode adds"
status: open
priority: P3
created: "2026-11-29T08:09:50.190017600Z"
updated: "2026-11-29T08:09:50.190017600Z"
tags:
  - agent
  - backend
---

## Summary
Found in the agent epic (t8d.cz). Ask mode searches the passage index with the whole prompt text, which includes attached notes (`build_agent_prompt`), so a long attachment decides what is retrieved instead of the question the user typed.

## Acceptance Criteria
- [ ] The retrieval query is the typed message only (attachments and their wrapper text excluded)
- [ ] Test: the same question with and without an unrelated attachment retrieves the same passages
- [ ] Docs: CLAUDE.md (RAG) if it describes the query

## Implementation Notes
- `granit-core/src/agent/context.rs` takes the query the way rig's `retrieval_query` does; the typed message has to reach the hook separately from the built prompt.