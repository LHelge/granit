---
title: Cave Rules
category: Getting Started
tags: [cave, identity, slugs]
---

Granit's note model is built on a small set of strict rules about how notes are named and identified within a cave. Understanding these rules upfront avoids surprises when you organize notes into subfolders or link between them. This page covers the identity model: how filenames, titles, and slugs relate, and what Granit excludes from its scans. For an overview of the app, see [[getting-started]].

# Filenames are the identity

In Granit, a note's filename — without the `.md` extension and without any folder path — is its identity. That stem serves three roles at once:

- It is the note's **title**, shown in the explorer and the note header.
- It is the note's **slug**, used by wiki-links and the agent's tools.
- It is the key Granit uses to **resolve links** to the note.

Because the title comes from the filename, **frontmatter does not override the displayed title**. Renaming a note — from the title in its header or from the explorer — renames its file. The frontmatter is still used for other metadata such as tags, timestamps, an optional icon, and the `favorite` flag — see [[notes-and-markdown]] for the full frontmatter format.

# Filenames must be globally unique

> [!IMPORTANT]
> Filenames are globally unique across the entire cave. Two notes in different subfolders **cannot** share the same filename. Because the filename stem is the note's slug, a duplicate would make link resolution ambiguous, so Granit treats the whole cave as one flat namespace of names even though notes can be nested in folders.

Names are compared **ignoring case**: `Volvo` and `volvo` are the same name, and `[[volvo]]` links to a note named `Volvo`. Granit refuses to create a note, or to rename or move one, onto a name that another note already has in any case. Changing only the case of a note's own name (`volvo` to `Volvo`) is a plain rename and works.

If a cave already holds two notes whose names differ only by case, for example `Volvo.md` and `projects/volvo.md`, Granit refuses to open it and names both files. Rename one of them outside Granit and open the cave again.

This is why [[wiki-links]] of the form `[[note]]` resolve by filename across the whole cave rather than by relative path: there is only ever one note with a given name, no matter where it sits in the folder tree.

# What is excluded from scans

Not every file in the cave directory becomes a note:

- **Hidden directories** (those whose name begins with a dot) are excluded from note scans.
- **The `.granit/` directory** is excluded as well. It holds the cave's `config.yml`, its `templates/` folder, the agent's files under `agent/` (the [[system-prompt]], [[skills-and-tasks|skills, and tasks]]), and the chat's [[ai-agent#saved-conversation|saved conversation]] (`conversation.json`) beside the caches `embeddings.bin` and `backup.key`, rather than notes — see [[configuration]] for what lives there.

Templates are deliberately kept outside the note tree in `.granit/templates/` and use their own separate, flat slug namespace, so a template name never collides with a note name. See [[templates]] for details.

Slide templates of your own go in a `.granit/presentations/` folder, which you create when you write the first one; see [[presentations#templates]].

# Next steps

- Write your first notes with [[notes-and-markdown]].
- Connect notes together using [[wiki-links]].
- Adjust cave-local settings in [[configuration]].
