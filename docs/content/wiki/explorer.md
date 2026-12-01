---
title: Explorer
category: Notes & Writing
tags: [explorer, sidebar, navigation, search]
---

The explorer is the sidebar on the left of the Granit window. A narrow rail of icons at the window's edge switches between its panels — the note tree, full-text search, todos, tags, favorites, templates, and the agent's files — and holds the keyboard-shortcuts, About, and settings buttons at its bottom. Beside the rail, the sidebar shows the cave's name (click it to open another cave), buttons for today's daily note and for hiding the sidebar, the selected panel, a month calendar, and a footer that counts the notes in the cave. This page summarizes each part; several have their own dedicated pages for detail.

# Showing, hiding, and resizing

`Cmd/Ctrl+Shift+E`, or the hide-sidebar button at its top, hides the sidebar; the rail stays, and clicking one of its panel icons brings the sidebar back on that panel. Drag the sidebar's right edge to resize it, between 240 and 600 pixels. Both its visibility and its width are saved per cave (see [[configuration#sidebar-panels]]).

# Notes

The **Notes** tab shows your notes and folders as a tree, including nested subfolders. Its header has buttons for **New note**, **New note from template** (a list of the cave's [[templates]]), and **New folder**, all in the cave root; right-clicking the empty space below the tree offers the same three.

- **Context menus** — right-click a note to rename or delete it. Right-click a folder for **New note here**, **New note here from template**, **New folder here**, rename, and delete.
- **Drag and drop** — drag notes and folders onto a folder to move them.
- **Multi-select** — `Cmd/Ctrl`-click adds or removes a note from the selection without opening it, and `Shift`-click selects the range from the last clicked note. Dragging a selected note moves the whole selection, and the context menu's **Delete N notes** deletes it, without asking first.

A new note opens at once with its name ready to edit.

Three folders with a role of their own have their own icon: the agent's [[ai-agent#brain-folder|brain folder]] a brain, the [[daily-notes|daily-note folder]] a calendar, the [[configuration#images-folder|images folder]] a picture. Only that folder itself, not the folders inside it; the path must be the one in the settings (ignoring case and slashes around it), so a `work/Brain` folder is plain unless the setting says `work/Brain`. If several settings name the same folder, it shows the brain, else the calendar. The icons follow the settings: rename such a folder and it turns plain until you change the setting too.

A small dot at the right of a note's row means the [[ai-agent|agent]] changed that note and the changes wait for your [[ai-agent#reviewing-edits|review]]; a collapsed folder shows the dot when a note inside it has one. The same dot marks such notes in the Favorites and Search tabs, and while any note is waiting the sidebar's footer says **N to review**: click it to open the first of them.

> [!NOTE]
> Renaming a note changes its slug, since the filename is the note's identity. Granit rewrites the wiki-links to a renamed note — see [[wiki-links]] and [[cave-rules]].

# Search

The **Search** tab runs a full-text search across the notes in your cave as you type. `Cmd/Ctrl+Shift+F` jumps to its search box from anywhere, showing the sidebar if it is hidden. Results list each matching note with its matching lines; clicking a line opens the note with that line at the top.

# Todos

The **Todos** tab gathers the task checkboxes of the whole cave, grouped by note — see [[todos]].

# Tags

The **Tags** tab lists every tag in the cave, from the `tags` frontmatter field and from `#tags` written in the notes' text alike, with the number of notes carrying it. Click a tag to list its notes below it. Clicking a `#tag` in a note, or a tag pill in its header, opens this tab on that tag. See [[notes-and-markdown#tags]] for how to tag a note.

# Favorites {#favorites}

The **Favorites** tab lists notes marked as favorite with the star above the note (the `favorite` frontmatter field), with a count, giving you quick access to the notes you return to most.

# Templates

The **Templates** tab lists the cave's note [[templates]] with their icons. Click one to edit it, or use the new button and each row's rename and delete buttons, shown when you point at the row. A foldable **Template parameters** section lists the variables a template can use.

# Agent files

The **Agent files** tab manages the agent's [[skills-and-tasks|skills and tasks]] in two sections, each with new, rename, and delete buttons, plus a foldable help section on their formats and variables. The [[system-prompt]] is edited in the settings instead.

# Calendar

The calendar below the panel shows a month, weeks starting on Monday. Days that have a [[daily-notes|daily note]] are bold, today is outlined, and the open note's day is filled. Click a day to open or create its note, page between months with the arrows, and click the month's name to return to the current month. The chevron beside the arrows folds the calendar to its month row; see [[daily-notes#calendar]].
