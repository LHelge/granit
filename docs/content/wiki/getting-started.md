---
title: Getting Started
category: Getting Started
tags: [basics, cave, ui]
---

Granit organizes your notes around a single concept called a cave: a local directory of markdown files that the app opens, reads, and writes. This guide explains what a cave is, how to open your first one, what Granit stores alongside your notes, and how to find your way around the window. If you have not installed Granit yet, start with [[installation]].

# What is a cave?

A cave is any directory on your computer that holds your markdown notes. Granit does not impose its own database or file format — your notes stay as plain `.md` files that you can read, back up, or edit with any other tool. Notes may live directly in the cave or in nested subfolders.

When Granit opens a directory as a cave, it also manages a small `.granit/` folder inside it for app-specific data. Each cave is self-contained: its settings travel with it, so different caves can have different themes, daily-note folders, and agent configurations.

# Opening your first cave

On the first launch Granit asks for a folder. Any folder works — pick an existing collection of markdown notes, or create a new empty directory to start fresh. Granit scans the directory, indexes your notes, and shows them in the sidebar.

Granit remembers the last cave you opened and reopens it on the next launch, so you only need to choose a cave once. To switch caves, click the cave's name at the top of the sidebar or press `Cmd/Ctrl+O`. With no cave open, Granit shows a welcome screen with **Open cave…** and **Restore from backup…** (see [[backups#disaster-restore]]). With a cave open and no note selected, the main area offers **New note**, **Today's daily note**, and **Search notes** to get you to one.

> [!TIP]
> Filenames are the identity of your notes in Granit, and they must be unique across the whole cave. Read [[cave-rules]] before you start organizing notes into subfolders.

# What `.granit/` contains

The first time Granit opens a directory, it creates a `.granit/` folder for cave-local data:

```text
<cave>/
  .granit/
    config.yml
    templates/
    agent/
```

- **`config.yml`** stores this cave's settings: sidebar and chat panel widths and visibility, theme, fonts, the daily-note folder, an optional daily-note template, backup credentials, and agent/provider settings. See [[configuration]] for the full list of options.
- **`templates/`** holds reusable note templates in their own flat namespace. See [[templates]] for how to create and use them.
- **`agent/`** holds the agent's [[system-prompt]], [[skills-and-tasks|skills, and tasks]].

The `.granit/` directory and any other hidden directories are excluded from note scans, so nothing inside them appears as a note. The path of the currently open cave is remembered separately by the app, not inside `config.yml`.

# A quick tour of the window

Granit's window is split into the sidebar on the left, the open note in the center, and an optional AI agent chat panel on the right.

## Sidebar

A rail of icons at the window's left edge switches between the [[explorer|sidebar]]'s panels; at its bottom are the buttons that list the keyboard shortcuts, show the About dialog, and open the settings. The top of the sidebar holds the cave's name (click it to open another cave) and buttons for today's daily note and for hiding the sidebar. Below them sits the selected panel, with a month calendar for [[daily-notes]] under it. The panels are:

- **Notes** — the folder and note tree, with drag-and-drop moves, inline rename, multi-select, and context-menu actions for notes and folders.
- **Search** — full-text search across every note in the cave (`Cmd/Ctrl+Shift+F`).
- **Todos** — task-list checkboxes collected from your notes; see [[todos]].
- **Tags** — the tags declared in note frontmatter, and the notes carrying each.
- **Favorites** — notes you have marked as favorite.
- **Templates** — the note [[templates]] stored in `.granit/templates/`.
- **Agent files** — the agent's [[skills-and-tasks|skills and tasks]].

A footer counts the notes in the cave. `Cmd/Ctrl+Shift+E` hides or shows the sidebar.

## The note editor

Selecting a note opens it in a live-preview editor: you write Markdown, and it is formatted as you type — headings, lists, tables, code blocks, task checkboxes, and [[wiki-links]] — with the Markdown markers shown only around the caret. There is no separate reading mode. Edits save automatically, and a plain click on a link follows it. Above the text, the note header shows the title, icon, tags, dates, and backlinks. See [[notes-and-markdown]] for the editor, its shortcuts, and the note format.

## Agent panel

The [[ai-agent]] panel (`Cmd/Ctrl+Shift+A`) hosts a streaming chat assistant that can read and modify notes in your cave through a set of tools. You choose the provider and model, and in Ask mode the agent can draw on retrieval over your cave. See [[agent-tools-and-rag]] for what the agent can do and how retrieval works.

When the window is too narrow for the note beside the sidebar and the chat, the chat folds away until there is room again. Opening it then hides the sidebar to make room.

## Settings and shortcuts

The settings button at the bottom of the icon rail (or `Cmd/Ctrl+,`) shows the settings in the main area, in place of the note: Appearance, Notes, Agent, Providers, and Backup. There is no Save button; a change is saved as you make it. See [[configuration]] for what each setting means.

The keyboard button next to it lists every keyboard shortcut, read from the app itself, so the list is always current.

# Next steps

- Learn the naming and identity model in [[cave-rules]].
- Start writing in [[notes-and-markdown]] and connect notes with [[wiki-links]].
- Tune the app to your cave in [[configuration]].
