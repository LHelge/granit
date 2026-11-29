---
id: t8d.tz
title: "fix(agent): fetching a long web page no longer fails when the cut lands inside a character"
status: done
priority: P2
created: "2026-11-29T00:58:01.985505287Z"
updated: "2026-11-29T01:21:40.208544429Z"
tags:
  - agent
  - backend
depends_on:
  - t8d.mv
attempts: 1
---

## Summary
`web_fetch` shortens a page with `markdown[..self.max_output_chars]` (`granit-core/src/agent/tools/web.rs`). That is a byte index: when it falls inside a multi-byte character (any non-ASCII page), the slice panics and the tool call dies. Cut on a character boundary and tell the model the page was cut.

## Acceptance Criteria
- [ ] A page longer than `max_output_chars` is cut at a character boundary at or below the limit; no panic for any input
- [ ] The returned text ends with a short notice that the page was truncated, so the model knows it did not see everything
- [ ] Test: a page of multi-byte characters (e.g. `"å".repeat(n)`) with a limit that falls inside a character returns valid text of at most the limit plus the notice
- [ ] Check the other tools for the same pattern (byte slicing of user or web text, e.g. search snippets) and fix what is found, each with a test

## Implementation Notes
- `str::floor_char_boundary`, or `char_indices` if the toolchain lacks it.
- The config field is named `max_output_chars`; keep it and its meaning (an upper bound), do not rename.

## Edge Cases
- A limit of 0 or smaller than one character returns only the notice.
- No docs change unless the truncation notice is mentioned in `agent-tools-and-rag.md`.