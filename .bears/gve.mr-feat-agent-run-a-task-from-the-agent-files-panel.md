---
id: gve.mr
title: "feat(agent): run a task from the agent files panel"
status: done
priority: P2
created: "2026-11-29T13:24:22.521942461Z"
updated: "2026-11-29T14:58:09.903982863Z"
tags:
  - agent
  - frontend
attempts: 1
---

## Summary

A task row in the sidebar's agent files panel gets a "Run" button that starts the task in the chat, as typing `/name` and sending it would. Tasks one runs every day (folding today's notes into the brain) are then one click.

## Acceptance Criteria

- [ ] Each row of the Tasks section in `AgentFilesPanel` has a run button (a play icon) with the tooltip "Run task", among the row's action buttons (`ui::row_actions`, shown on hover or for the open row, sized like rename/delete). Skill rows have none.
- [ ] A click emits a new `PanelEvent::RunTask { name }`; it does not open the task in the editor.
- [ ] The workspace answers it by showing the chat (`Workspace::show_chat`, so a hidden or collapsed chat appears) and asking the chat to run the task; the chat sends it through the same path as a typed `/name` with no arguments (same transcript bubble, same prompt, same `before_send` hook that writes the open note's unsaved edits).
- [ ] While a reply is running, or a delete question waits, nothing is sent and the running reply is not stopped; the composer's text, if any, is left as typed in every case.
- [ ] A task that no longer exists (deleted between render and click) sends nothing and shows the chat's usual error.
- [ ] The button has a debug selector (`agent-task-run-<name>`) and `#[gpui::test]`s cover: the click sends the task's prompt; a click during a running reply sends nothing; the composer's draft survives.
- [ ] Docs: `CLAUDE.md` (the `AgentFilesPanel` and chat descriptions, `PanelEvent`), `docs/content/wiki/skills-and-tasks.md`.

## Implementation Notes

- Panel: `granit-app/src/panels/agent_files.rs`; events in `granit-app/src/panels/` (`PanelEvent`), handled in `granit-app/src/workspace.rs` beside `PanelEvent::OpenAgentDoc`.
- Chat: task parsing and rendering is in `granit-app/src/chat/tasks.rs` (`parse_task_invocation`); `ChatPanel::send` (`granit-app/src/chat/mod.rs`) reads the composer. Add a `ChatPanel::run_task(name, window, cx)` that shares the sending code with `send` after the point where the composer's text has been read, rather than writing `/name` into the input and calling `send` (which would lose a draft).
- The task runs in the chat's current mode, provider and model; an Ask-mode run simply has no mutating tools.
- A play icon: use the Kit's `IconName` if it has one, else add an `AppIcon` from `icondata_lu` in `granit-app/src/assets.rs`.
- The repo owner is less experienced with GPUI: keep the change small and say in the commit body what was added where.

## Edge Cases

- No provider/model usable: the chat's normal error path shows it.
- Attached notes stay attached and go with the task like with any message.
