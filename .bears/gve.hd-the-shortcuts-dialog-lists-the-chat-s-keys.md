---
id: gve.hd
title: The shortcuts dialog lists the chat's keys
status: done
priority: P2
created: "2026-11-29T21:47:54.142271748Z"
updated: "2026-11-29T21:49:23.342453677Z"
attempts: 1
---

Asked during the run. The shortcuts dialog (`granit-app/src/shortcuts.rs`) lists keymap bindings and the typed triggers, but nothing of the chat composer, whose keys are handled by the input itself and are not keymap bindings. Add a "Chat" group (a fixed list like `TYPED`, after "Completion" or where it reads best): `/` lists tasks and commands (`/clear`), Enter sends, Shift+Enter is a new line, Escape closes the `/` list. Use the chat's real behaviour, check it in `granit-app/src/chat/`. Draw keys per OS like the other rows (Kbd::format where it is a keystroke). Also update the composer placeholder ("Ask about your notes, or / for a task") to mention commands, e.g. "or / for a task or command". Plain editing keys (copy, select all, word moves) stay unlisted. Update CLAUDE.md (shortcuts.rs section) and the user docs where they describe the dialog or the placeholder. Acceptance: the shortcuts test asserts the Chat group and its rows.