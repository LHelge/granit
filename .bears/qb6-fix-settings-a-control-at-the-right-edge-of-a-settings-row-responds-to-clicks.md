---
id: qb6
title: "fix(settings): a control at the right edge of a settings row responds to clicks"
status: open
priority: P3
created: "2026-11-29T08:09:50.238233869Z"
updated: "2026-11-29T08:09:50.238233869Z"
tags:
  - frontend
---

## Summary
Found in the agent epic (t8d.8p). In the settings' horizontal item layout the fifth segment of a segmented control ("High" of Reasoning) did not respond to clicks in the test window, probably covered at the right edge (the page's scrollbar was suspected, not confirmed). The Reasoning item uses the vertical layout as a workaround.

## Acceptance Criteria
- [ ] Find the cause (what covers the right edge of a row) with a `gpui::test` that clicks a control at the row's right edge
- [ ] Fix it in the app if it is ours, or record it on Bears `bvr` (GPUI Kit upstream) if it is the Kit's
- [ ] Check the other settings pages for right-edge controls that are affected
- [ ] Put Reasoning back in the horizontal layout if that reads better once fixed