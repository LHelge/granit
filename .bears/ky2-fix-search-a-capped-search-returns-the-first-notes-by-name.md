---
id: ky2
title: "fix(search): a capped search returns the first notes by name"
status: open
priority: P3
created: "2026-11-29T08:09:50.310564218Z"
updated: "2026-11-29T08:09:50.310564218Z"
tags:
  - backend
  - core
---

## Summary
Found in the agent epic (t8d.57). `Cave::search_lines(query, Some(n))`, used by the sidebar's search panel, stops at the first n matching notes in the cave's index order (a hash map), not the first by name, so which notes a capped search shows is arbitrary. The agent's `search_content` was fixed in the epic (`search_content_bounded`).

## Acceptance Criteria
- [ ] A capped `search_lines` returns the first n matching notes in slug order, with a test
- [ ] No slowdown of the search panel on a large cave (it may need the note list sorted once rather than per query)