---
id: 4tn
title: Presenting a note renders its diagrams on the UI thread
status: open
priority: P3
created: "2026-12-02T00:37:20.230326090Z"
updated: "2026-12-02T00:37:20.230326090Z"
tags:
  - backend
  - editor
---

## Summary

Found in the epic review of the images and diagrams epic (4na.y7). `present_ops::present` calls `PresentationServer::present` on the foreground, which renders the deck synchronously; since mermaid on slides, every diagram not yet cached is rendered there, each for up to `SLIDE_DEADLINE` (500 ms) at worst. Normally about 17 ms for ten diagrams (release), but a deck of several near-limit diagrams freezes the window for seconds when the user presses Present. Live updates already run on the background executor.

## Acceptance Criteria

- [ ] The first render of a presented deck runs off the UI thread (the URL opens when it is ready), keeping `present`'s one-thread rule for inserting the deck
- [ ] A test that presenting does not render on the foreground
