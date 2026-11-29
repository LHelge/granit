---
title: System Prompt
category: AI Agent
tags: [agent, system-prompt, templates, customization]
---

The agent's system prompt — the standing instructions sent with every conversation — is an editable file in your cave: `.granit/agent/system.md`. It is a [Tera](https://keats.github.io/tera/) template rendered when the agent starts, with access to variables describing the current configuration, so one prompt can adapt itself to the active mode, the registered tools, and your [[skills-and-tasks|skills]]. This page covers where the file lives, the available variables, and how to edit it.

# Where it lives

Granit seeds `.granit/agent/system.md` with the default prompt the first time a cave is opened, and never overwrites an existing file. If an older cave had a custom prompt in the `system_prompt` config setting, that value is migrated into the file automatically — see [[configuration#agent]].

The file sits under `.granit/`, outside the note tree, so it never appears in the [[explorer]] note tree and is not a [[wiki-links]] target. See [[cave-rules]] for the role of the `.granit/` directory.

# Editing the prompt

The prompt is edited in the **System prompt** group of **Settings → Agent**, a text area holding the raw template. It is saved when you pause typing, when you leave the text area, and when the settings close. **Reset to the default prompt** puts the built-in template back (and can be undone in the text area). A saved change applies immediately: the next message you send uses the new prompt, no restart needed, though it also clears the agent's conversation history.

If the file cannot be written, the settings show the error and keep your text, and Granit retries it with the next save; until then it does not switch to another cave, so the change is not lost.

> [!NOTE]
> Edits made outside the app (in another editor) take effect the next time the agent is rebuilt — for example after changing any agent setting or reopening the cave.

# Template variables

The template is rendered with the following context:

| Variable | Contents |
|----------|----------|
| `mode` | `"agent"` or `"ask"` — the active operating mode |
| `tools` | Names of the tools actually registered for this agent (disabled and unavailable tools are excluded) |
| `icons` | The note icon IDs the agent may assign |
| `skills` | The cave's [[skills-and-tasks|skills]], each with `name` and `description` |
| `rag` | `true` when note context is injected automatically (Ask mode with embeddings enabled) |
| `review_edits` | `true` when the agent's note edits are [[agent-tools-and-rag#reviewed-edits|staged for review]] (Agent mode with `agent.review_edits` on) |
| `brain_folder` | The [[ai-agent#brain-folder|brain folder]] (`agent.brain_folder` cleaned up, so `./Brain/` is `Brain`) in Agent mode; unset in Ask mode or when none is set |
| `today` | Today's date as `YYYY-MM-DD` |
| `year`, `month`, `day` | Today's date components |
| `weekday`, `weekday_short` | Weekday name, full and abbreviated |

Full Tera syntax is available — conditionals, loops, and filters. The default template is a working example of the common patterns:

```jinja2
{% if mode == "agent" -%}
You may create, edit, and organize notes with your tools.

When creating notes you can set an icon using one of these IDs:
{{ icons | join(sep=", ") }}
{%- else -%}
You are in read-only Ask mode: do not offer to modify notes.
{%- endif %}

{% if skills -%}
The following skills are available:
{% for skill in skills -%}
- {{ skill.name }}: {{ skill.description }}
{% endfor -%}
{%- endif %}

Today's date is {{ today }}.
```

Because `tools` reflects what is actually registered, a template can state things conditionally and never mislead the model — for example `{% if "semantic_search" in tools %}` only renders its content when the [[agent-tools-and-rag#retrieval-rag|vector index]] is available.

> [!TIP]
> A template error never breaks the agent: if the file fails to render, Granit falls back to using it as plain text and logs a warning.

# The brain folder block {#brain-folder}

The default prompt tells the agent about the [[ai-agent#brain-folder|brain folder]] when one is set. A cave's `system.md` is never rewritten, so a cave whose prompt was seeded before the setting existed lacks this block. Paste it into the prompt, for example after the `{% if review_edits %}` block, or use **Reset to the default prompt** if you never changed the prompt:

```jinja2
{% if brain_folder %}
The folder "{{ brain_folder }}" is your own knowledge base: pages you synthesize from the user's notes, such as people, projects, topics and decisions. Your edits to notes in that folder, and in the folders below it, are written at once{% if review_edits %}, while your edits to notes anywhere else are still proposed for the user's review{% endif %}. Each page there links the notes it was built from with wiki-links. Note names are unique across the whole cave: when a name is already taken by a note outside the folder, that note is the user's page for the subject, so link to it and do not create a second page under another name.
{% endif %}
```

# Related pages

- [[ai-agent]] — provider setup and the two operating modes.
- [[skills-and-tasks]] — skills listed in the prompt, and slash-command tasks.
- [[agent-tools-and-rag]] — the tool names usable in `{{ tools }}` conditions.
- [[configuration]] — the agent settings block and the legacy `system_prompt` migration.
