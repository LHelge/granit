---
id: 5m4
title: Keep a system prompt typed during a cave switch
status: open
priority: P3
created: "2026-12-02T22:32:11.226692630Z"
updated: "2026-12-02T22:32:11.226692630Z"
---

Pre-existing (found in duj.mh): the cave switch's `before_install` hook in granit-app/src/workspace.rs calls `save_pending_edits(None, …)`, so an open settings view's unsaved system prompt is not flushed, and the view's `flush_on_release` refuses to write once the cave has changed. A prompt typed while the new cave is being prepared can be lost.

Acceptance:
- The hook flushes the open settings view too (pass its weak handle).
- A test types a prompt, switches caves, and finds the prompt saved in the old cave.