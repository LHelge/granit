---
id: gve.u8
title: "Built-in chat commands: /clear starts a new conversation"
status: done
priority: P2
created: "2026-11-29T21:33:10.052034849Z"
updated: "2026-11-29T21:37:47.190408449Z"
attempts: 1
---

Asked during the run: typing `/clear` in the chat composer should do exactly what the header's New conversation button does (`ChatPanel::new_conversation`: stop a running reply, empty the transcript and the agent's history, delete the saved conversation; staged edits and attachments stay as the button leaves them).

Built-in commands are a small fixed list in the app (start with `/clear` only; build no registry beyond what this needs).

- `/clear` alone (surrounding whitespace ignored) runs the command; nothing is sent to the model and no `/clear` bubble is added. The composer empties.
- It works while a reply streams, like the button.
- `/clear` followed by more text is not the command: it is handled as today (a task named `clear` with that input, else plain text).
- The `/` completion popup lists built-in commands beside the tasks, each with a one-line description ("Start a new conversation"), so they are discoverable; a task of the same name is shadowed in the popup and by `/clear` alone (the agent files panel's Run task button still runs the task).
- Docs: `docs/content/wiki/ai-agent.md` (and `skills-and-tasks.md` where it lists task names) mention `/clear`; CLAUDE.md's chat section too.

Acceptance: app tests for `/clear` clearing transcript, history and saved conversation, for streaming, for `/clear text` with and without a `clear` task, and for the popup listing it.