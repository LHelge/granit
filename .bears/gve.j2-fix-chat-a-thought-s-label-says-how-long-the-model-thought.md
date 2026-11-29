---
id: gve.j2
title: "fix(chat): a thought's label says how long the model thought"
status: done
priority: P2
created: "2026-11-29T19:32:17.367700491Z"
updated: "2026-11-29T19:41:42.853919462Z"
tags:
  - agent
  - frontend
attempts: 1
---

## Summary

Reported by the user while trying the epic: the brain-icon line under a reply always says "Thought for 1 s", however long the model thought.

## Acceptance Criteria

- [ ] The label shows the time from when the model started thinking to when the thought ended (text, a tool call, the end, a stop or failure), measured on the executor clock as now
- [ ] Root cause found and named in the commit (e.g. the start is reset per reasoning item, the reasoning arrives in one burst at the end, or the end is taken at the start)
- [ ] A test with the test clock advanced between reasoning items and the end gives the right seconds; works for providers that stream reasoning deltas (Anthropic, OpenAI, Ollama) and for one that sends a redacted/empty thought