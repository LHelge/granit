---
id: zab
title: Keep daily notes working when their configured template is deleted
status: open
priority: P2
created: "2026-12-02T21:16:11.809797522Z"
updated: "2026-12-02T21:16:11.809797522Z"
tags:
  - backend
  - frontend
---

## Summary
Since duj.na a daily note whose configured template is missing fails with "Template not found" instead of silently becoming a blank note. Deleting the template that `daily_note_template_slug` names does not clear that setting, so from then on every new daily note fails until the user changes it in Settings.

## Acceptance Criteria
- [ ] Deleting (or renaming) the template the daily-note setting names clears or follows that setting, through `config_ops`, or the user is told at delete time; pick one and say why.
- [ ] Test: delete the configured daily template, then open a new daily note: it is created.
- [ ] Docs: `docs/content/wiki/daily-notes.md` (it currently says the note fails until the setting changes).