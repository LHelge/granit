---
title: Skills and Tasks
category: AI Agent
tags: [agent, skills, tasks, slash-commands, customization]
---

Skills and tasks are the two ways to teach the agent your own workflows, both stored as files in the cave's `.granit/agent/` directory. A **skill** is a set of reusable instructions the agent loads on demand when a request matches its description. A **task** is a reusable prompt you invoke yourself by typing `/task-name` in the chat. Both are managed from the **Agent files** tab in the [[explorer]] sidebar and edited in the same editor as notes.

# Skills

Skills follow the [Agent Skills specification](https://agentskills.io/specification): each skill is a folder in `.granit/agent/skills/` containing a `SKILL.md` file whose frontmatter declares a `name` and a `description`, followed by the instructions.

```
.granit/agent/skills/
  research-summary/
    SKILL.md
```

The agent sees every skill's name and description in its [[system-prompt]]. When a request matches a description, it calls the `use_skill` tool to load the full instructions — so many skills can exist without bloating every conversation. Write the description to say *what the skill does and when to use it*; that is what triggers it.

Skill names are kebab-case: lowercase letters, digits, and hyphens, up to 64 characters, matching the folder name (Granit keeps the frontmatter `name` in sync when you rename).

> [!TIP]
> Because Granit follows the open specification, a skill folder written for another spec-compliant agent can be dropped straight into `.granit/agent/skills/` and works. Frontmatter fields Granit does not manage — `license`, `compatibility`, `metadata`, `allowed-tools` — are preserved when you edit the skill in the app. Only `SKILL.md` itself is used: bundled `scripts/` and `references/` folders are ignored, so fold any essential reference material into the main file.

# Tasks

Tasks are Markdown files in `.granit/agent/tasks/`, one per task, with a `description` in the frontmatter and a [Tera](https://keats.github.io/tera/) template as the body. Typing `/` in the chat input opens a list of your tasks with their descriptions, after the chat's built-in commands (`/clear`, see [[ai-agent]]), filtered as you type — arrow keys to navigate, Enter or a click to complete, Escape to dismiss. Submitting `/task-name some text` renders the task's template and sends the result as the prompt. Avoid naming a task `clear`: `/clear` typed alone is the built-in command that starts a new conversation, so such a task runs only with input after its name or from its **Run task** button.

A task you run often can also be started with one click: point at its row in the **Agent files** tab and click the play button (**Run task**). It is sent as `/task-name` with no input would be, in the chat's current mode, provider and model, with any attached notes; the chat opens if it was hidden, and whatever you were typing in the chat input stays there. While the agent is still replying (or waiting for you to answer a delete question), the button sends nothing.

The template has access to:

| Variable | Contents |
|----------|----------|
| `input` | The text typed after the task name (may be empty) |
| `active_note` | Slug of the note open in the editor — only set while a note is open |
| `today`, `tomorrow`, `yesterday` | Dates as `YYYY-MM-DD` |
| `year`, `month`, `day`, `weekday`, `weekday_short` | Today's date components |

A minimal example, `.granit/agent/tasks/summarize.md`:

```markdown
---
description: Summarize the given text or the open note.
---

Summarize {% if input %}{{ input }}{% else %}[[{{ active_note }}]]{% endif %}
in three bullet points, in the note's own language.
```

For a larger worked example, [[second-brain]] gives a skill and four tasks that keep a knowledge base of people, projects and topics from your notes and from the emails, chats and web pages you hand it.

Unlike the [[system-prompt]], a task template that fails to render reports the error in the chat instead of silently sending broken text — guard optional variables like `active_note` with `{% if %}` or the `default` filter.

# Editing and the Agent files tab

The **Agent files** tab in the [[explorer]] sidebar lists the cave's skills and tasks in two sections, each row with its name and description. The section's new button creates `untitled-skill` or `untitled-task` and lets you name it at once; each row shows rename and delete buttons when you point at it (and while it is open), and a task's row also a run button. A foldable **Agent files help** section summarizes the formats and the tasks' variables. The [[system-prompt]] is edited in the settings, not here.

Clicking a skill or task opens it in the note editor, with a **Skill** or **Task** badge in the bar above it. The title renames it, a description field below the title edits the frontmatter description (saved on Enter or when you leave the field), and the body is ordinary Markdown — you never touch raw YAML. Editing a skill clears the agent's conversation history so the next message sees the change; editing a task does not.

A task's body is a Tera template, so its wiki-links may be placeholders: they are never marked broken. A skill is sent to the model verbatim, never rendered as a template, so its broken links are marked like a note's. In neither does clicking a broken link create a note.

# The agent can improve its own skills and tasks

Through the `read_agent_doc` and `write_agent_doc` tools, the agent itself can review, refine, and create skills and tasks — ask it in the chat to "create a task that…" or "improve the research-summary skill", and iterate together. Deleting and renaming remain manual operations in the Agent files tab. See [[agent-tools-and-rag]] for the tool details.

# Related pages

- [[system-prompt]] — where the skill listing is injected, and its template variables.
- [[ai-agent]] — modes and provider setup.
- [[agent-tools-and-rag]] — `use_skill`, `read_agent_doc`, `write_agent_doc`, and the rest of the toolset.
- [[templates]] — note templates, the third kind of Tera-templated file in a cave.
