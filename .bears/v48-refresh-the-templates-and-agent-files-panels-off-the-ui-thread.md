---
id: v48
title: Refresh the templates and agent files panels off the UI thread
status: open
priority: P3
created: "2026-12-02T20:49:32.477792070Z"
updated: "2026-12-02T20:49:32.477792070Z"
tags:
  - frontend
---

## Summary
After duj.76 the explorer, favorites, todos and tags panels refresh on the background executor, but `TemplatesPanel` (`granit-app/src/panels/templates.rs`) and `AgentFilesPanel` (`panels/agent_files.rs`) still list the cave synchronously on every cave event (`architecture/app-workspace.md` says so).

## Acceptance Criteria
- [ ] Both refresh like `panels/todos.rs` (`cx.background_spawn`, then `this.update`, replacing `_refresh` to drop a stale result); an inline rename in progress survives.
- [ ] One test per panel shows the list updating once the read lands.
- [ ] Docs: `architecture/app-workspace.md`.