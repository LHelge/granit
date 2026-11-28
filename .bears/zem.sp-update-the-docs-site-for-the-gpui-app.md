---
id: zem.sp
title: Update the docs site for the GPUI app
status: open
priority: P2
created: "2026-11-26T21:10:43.317023Z"
updated: "2026-11-28T21:11:18.867531001Z"
tags:
  - gpui
  - port
  - docs
depends_on:
  - zem.8h
---

## Summary

The docs site (`docs/`, aphid) described the Tauri app: reader and edit modes, DaisyUI themes, presentations, installation. Rewrite what changed for the GPUI app.

## Acceptance Criteria

- [x] Every page under `docs/content/` checked; pages describing reader/edit mode, themes, the explorer, the agent chat and installation match the new app
- [x] Removed features (per the mermaid and presentations decision) are removed or marked as gone, including the presentation template DOM contract page
- [x] New behaviour documented: live-preview editing, `[[` completion, a plain click following links, streamed chat formatting
- [ ] Screenshots replaced
- [x] Build-from-source instructions are cargo-only

## State (2026-11-28)

`307381a docs: describe the GPUI app` and `81876e2` did the rewrite. A grep of `docs/content/` finds no rpm, DaisyUI, Node or Trunk mentions; presentations and mermaid are described as gone (`notes-and-markdown.md`, `cave-rules.md`). The wiki pages reference no screenshots.

## Left

- Decide whether the site needs screenshots of the GPUI app (none are referenced now), and add them if so.
- Build the site locally (`aphid build`) and check that links resolve, then close.
