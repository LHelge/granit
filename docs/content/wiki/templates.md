---
title: Templates
category: Notes & Writing
tags: [templates, notes]
---

Templates are reusable note scaffolds stored per cave. When you create a note from a template, Granit copies the template's content into the new note so you start from a consistent structure instead of a blank page. Templates are especially useful together with [[daily-notes]], which can seed each new day's note from a template.

# Where templates live

Templates live in the cave's `.granit/templates/` directory, alongside the cave's `config.yml`. They sit **outside** the normal note tree, so they never appear in the [[explorer]] note tree or in cave note scans, and they are not valid [[wiki-links]] targets.

Each template is a Markdown file. Templates use their own **flat slug namespace** — separate from note slugs and not nested into subfolders. A template's slug is its filename stem, just like a note's.

> [!NOTE]
> Because templates are stored under `.granit/`, they are part of the cave's configuration rather than its content. See [[cave-rules]] for what `.granit/` contains and [[configuration]] for the per-cave config model.

# Managing templates

The **Templates** tab of the [[explorer]] sidebar lists the cave's templates with their icons. Its **New note template** button creates one, opens it, and lets you name it at once; each row shows rename and delete buttons when you point at it (and while its template is open). Clicking a template opens it in the note editor with a **Template** badge in the bar above it, where you set its icon and tags and rename it through the title, as for a note. The template is saved as you type, exactly as written.

A template's links may be placeholders (`[[{{ yesterday }}]]`), so they are never marked broken, and clicking one that does not resolve creates nothing; `[[` completion and links to existing notes work as usual. Relative images resolve from `.granit/templates/`.

# Creating notes from templates

In the Notes tab, **New note from template** in the header lists the templates and creates a note from the chosen one in the cave root; right-click a folder for **New note here from template** to create it there. Granit renders the template into the new note, which opens with its name ready to edit — see [[notes-and-markdown]] for the editing flow. The template set as the daily-note template is left out of these lists. The AI agent can create notes from templates too, through its `create_note` tool — see [[agent-tools-and-rag]].

A template is just Markdown, so it can include frontmatter fields, headings, task lists, and placeholder text that you fill in each time. The `tags` and `icon` frontmatter fields of a template are copied to notes created from it.

# Template variables

A template body is a [Tera](https://keats.github.io/tera/) template, rendered when the note is created:

| Variable | Available | Contents |
|----------|-----------|----------|
| `slug` | Always | The new note's slug |
| `date` | Daily notes only | The note's date as `YYYY-MM-DD` |
| `tomorrow`, `yesterday` | Daily notes only | Neighboring dates as `YYYY-MM-DD` |
| `year`, `month`, `day` | Daily notes only | The note's date components |
| `weekday`, `weekday_short` | Daily notes only | Weekday name, full and abbreviated |

The date variables are set when the new note's slug matches the daily-note date format `YYYY-MM-DD` — see [[daily-notes]]. Full Tera syntax works, including conditionals and filters. The **Template parameters** section of the Templates tab lists these variables while you edit.

# Related pages

- [[daily-notes]] — seed each daily note from a template.
- [[notes-and-markdown]] — edit notes created from a template.
- [[skills-and-tasks]] — the agent's own Tera-templated files.
- [[configuration]] — per-cave settings, including the default daily-note template.
- [[cave-rules]] — the role of the `.granit/` directory.
