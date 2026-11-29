---
id: gve.r9
title: "feat(chat): the working status sits below the last entry of the conversation"
status: done
priority: P2
created: "2026-11-29T19:32:17.392787464Z"
updated: "2026-11-29T19:50:57.069008224Z"
tags:
  - frontend
attempts: 1
---

## Summary

Asked by the user: the spinner and status label ("Thinking…", a tool phrase, the thought tail) are pinned at the bottom of the chat panel, above the composer; they should sit right below the last entry of the transcript and scroll with it, as in Claude Code.

## Acceptance Criteria

- [ ] While a reply runs and no text streams, the spinner, label and thought tail show directly after the last transcript entry, inside the scrolled transcript, and the view keeps following the bottom
- [ ] It disappears as now (text arrives, the reply ends, fails or is stopped); the delete card, review card and composer stay where they are
- [ ] Nothing of it is part of the saved transcript, the copied text or `partial_turn`; animations still stop when it is gone
- [ ] CLAUDE.md (the status row paragraph) and tests follow