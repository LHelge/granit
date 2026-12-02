---
id: jzt
title: Draw diagrams larger than their natural size on slides
status: open
priority: P3
created: "2026-12-02T00:37:20.254149517Z"
updated: "2026-12-02T00:37:20.254149517Z"
tags:
  - theme
---

## Summary

Found in the images and diagrams epic (4na.y7). On a slide a mermaid diagram only scales down to fit, never up, so a small diagram stays at Mermaid's natural size with text of about 16 px, small beside a slide's body text. Decide whether a diagram should grow to fill the space it has (a custom property a template can set, or a class on the slide), and what the limit is before it looks coarse.

## Acceptance Criteria

- [ ] A decision with the user on the default (natural size, or fill) and how a template or slide overrides it
- [ ] The components layer implements it; `presentations.md` describes it
