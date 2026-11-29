---
id: gve.ss
title: "feat(agent): pick the reasoning effort beside the model in the chat"
status: done
priority: P2
created: "2026-11-29T18:06:32.163785654Z"
updated: "2026-11-29T18:20:08.413898861Z"
tags:
  - agent
  - frontend
attempts: 1
---

## Summary

Asked by the user while trying the epic: the reasoning effort belongs in the chat panel beside the model picker, not in Settings → Agent, and its default becomes medium.

## Acceptance Criteria

- [ ] The composer footer has a reasoning picker (Auto, Off, Low, Medium, High) next to the model picker; Settings → Agent no longer shows "Reasoning"
- [ ] A new cave, and a cave that never chose an effort, use Medium; an effort a cave stored stays
- [ ] Changing it saves the cave config and takes effect from the next message without clearing the conversation, if the providers allow it; otherwise it behaves like a model change
- [ ] Docs and CLAUDE.md follow; tests cover the picker and the default