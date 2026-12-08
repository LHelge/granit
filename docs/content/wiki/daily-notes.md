---
title: Daily Notes
category: Notes & Writing
tags: [daily-notes, journal, templates]
---

Daily notes give you one note per day for journaling, logging, or planning. Granit can create or open today's note with a single action and seed it from a template, so each day starts from a consistent structure. Daily-note behavior is configured per cave — see [[configuration]] for the relevant settings.

# The daily-note folder

Each cave has a configurable daily-note folder, `Daily` by default. New daily notes are created there, named by their date as `YYYY-MM-DD`, keeping them grouped and separate from the rest of your notes. You set this folder on the **Notes** page of the settings; see [[configuration#daily-notes]] for details. In the explorer the folder has a calendar icon instead of the folder icon (see [[explorer#notes]]).

# Opening today's note

The daily-note button at the top of the sidebar opens today's note if it already exists, or creates it if it does not. You never have to think about whether today's note exists yet — one action gets you to it either way.

To mention today in another note, press `Cmd/Ctrl+Shift+K` in the editor: it inserts a link to today's note, `[[YYYY-MM-DD]]`, without creating the note (see [[wiki-links#writing-links]]).

# Template seeding

A new daily note can be seeded from a [[templates|template]]. Choose a daily-note template on the **Notes** page of the settings, and each freshly created daily note starts from that template's content — a heading layout, a task list, or whatever structure you want every day to begin with. The note takes the template's tags, icon and presentation as well; a daily note whose template sets no icon, or that has no template, gets the calendar icon. Existing daily notes are never overwritten; seeding applies only when the note is first created.

If the chosen template has been deleted or fails to render (a Tera syntax error, say), Granit creates no note and shows the error instead, under the calendar; fix the template or choose another one in the settings, then open the day again. An existing daily note still opens either way.

> [!TIP]
> Pair a daily-note template with task lists so each day starts with a fresh checklist. Those tasks then flow into the Todos tab — see [[todos]].

# Calendar

The calendar at the bottom of the sidebar, below every tab, shows one month at a time, weeks starting on Monday, with the week numbers on the left. Days that already have a daily note are bold, today is outlined in the accent colour, and the day of the open note is filled with it. Click any day to open its note, or to create it from the template if it does not exist yet. The arrows beside the month page between months, and clicking the month's name returns to the current month.

The chevron at the right of the month folds the calendar down to that one row, leaving more room for the panel above; click it again to show the month. The cave remembers whether its calendar is folded (`sidebar.calendar_visible`, see [[configuration#sidebar-panels]]). When the window is too short for both the panel and the month, the calendar shows only its month row until there is room again. Today's note stays one click away through the daily-note button at the top of the sidebar.

# Related pages

- [[templates]] — create and manage the template used to seed daily notes.
- [[explorer]] — the rest of the sidebar.
- [[todos]] — aggregate tasks written in your daily notes.
- [[configuration]] — set the daily-note folder and default template.
