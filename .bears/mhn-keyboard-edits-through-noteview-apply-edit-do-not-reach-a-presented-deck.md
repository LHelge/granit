---
id: mhn
title: Keyboard edits through NoteView::apply_edit do not reach a presented deck
status: open
priority: P3
created: "2026-12-01T22:49:10.927701706Z"
updated: "2026-12-01T22:49:10.927701706Z"
tags:
  - editor
---

## Summary

Found in the images epic (4na.5e). `NoteView::apply_edit` (the insert-link and toggle-task keys, among others) does not schedule a push to the presentation, so an open deck shows such an edit only after the next keystroke. `insert_image_links` schedules the push itself.

## Acceptance Criteria

- [ ] Every edit applied through `apply_edit` to a presented note schedules the push (`schedule_present_push`), with a test
- [ ] `insert_image_links` no longer needs its own push
