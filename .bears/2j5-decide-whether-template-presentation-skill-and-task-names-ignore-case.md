---
id: 2j5
title: Decide whether template, presentation, skill and task names ignore case
status: open
priority: P3
created: "2026-12-02T20:36:51.439475958Z"
updated: "2026-12-02T20:36:51.439475958Z"
tags:
  - backend
---

## Summary
Notes are now unique ignoring case (`Cave::slug_taken`, duj.g4). Templates, presentations, skills and tasks still check their names with a case-sensitive `contains_key` in their own namespaces (`cave/templates.rs`, `cave/presentations.rs`, `cave/agent_docs.rs`), so `Weekly` and `weekly` can sit side by side there and collide on a case-insensitive file system.

## Acceptance Criteria
- [ ] Decide per namespace whether names ignore case like notes; where they do, creation and rename refuse a case-only clash and a scan reports it, with tests.
- [ ] Docs: `architecture/core.md` and the wiki where names are described.