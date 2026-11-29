---
id: gve.y7
title: "docs: a guide to keeping a second brain in a cave"
status: open
priority: P2
created: "2026-11-29T13:24:40.533218347Z"
updated: "2026-11-29T13:24:40.533218347Z"
tags:
  - docs
depends_on:
  - gve.fu
  - gve.72
  - gve.mr
---

## Summary

A new wiki page, `docs/content/wiki/second-brain.md`, that explains the idea and takes a user from nothing to a working brain: set the folder, add one skill and three tasks (given in full, to copy into `.granit/agent/`), run them. The app seeds none of this; the page is the starter kit.

## Acceptance Criteria

- [ ] The page explains, briefly: your notes are the sources and stay reviewed; the brain folder holds pages the agent writes and maintains (one per person, team, project, decision), written without review; it is an ordinary folder, so links, backlinks, tags and search work across both; a source note's backlinks show which brain pages were built from it.
- [ ] Setup steps: the "Brain folder" setting; the system-prompt block for caves whose `system.md` was seeded before the feature (the block from the brain-folder task, to paste).
- [ ] A `brain` skill (`skills/brain/SKILL.md`, Agent Skills format, complete text) with the conventions: one page per subject, named as the user links it (so an unresolved `[[Name]]` in the user's notes starts resolving); every claim followed by a wiki-link to the note it came from; dated facts carry their date; a name already taken outside the brain is the user's page, linked and never duplicated; a `brain-log` note in the brain folder that each run appends one dated line per changed page to (`append_note`), which is also where the last run's date is read from; never edit the user's notes during an ingest.
- [ ] Three tasks, complete texts: `ingest` (read the last run from `brain-log`, `list_notes(modified_since, exclude_folder)`, read each note, update or create the pages it bears on, append to the log), `prep` (takes a name as argument: what is known, open commitments in both directions, what changed since the last meeting, each with its source link; read-only, works in Ask mode) and `lint` (pages not touched for long whose sources changed since, contradictions between pages, `list_broken_links` targets that deserve a page; reports, changes nothing).
- [ ] A short "what to expect" section: how well it works depends on the model's tool calling; a large backlog needs several runs or a higher "Max turns"; the brain is rebuilt from your notes, so deleting a bad page is safe; name collisions and what the agent does about them; moving a note out of the brain folder makes it yours (reviewed) again.
- [ ] The run button of the agent files panel is mentioned as the way to run `ingest` daily.
- [ ] Linked from `ai-agent.md` and `skills-and-tasks.md`; the docs site builds (see the `aphid-content` skill).
- [ ] The skill and task texts use only tools and arguments that exist after the three feature tasks (check each name against `granit-core/src/agent/tools/`), and Tera variables that tasks really have (see the agent files panel's help and `docs/content/wiki/skills-and-tasks.md`).

## Implementation Notes

- Read the `aphid-content` skill first, and `docs/content/wiki/skills-and-tasks.md` for the page style and the task/skill formats.
- Write for a reader who takes notes for work (meetings, 1:1s, daily notes); keep the examples generic, no real names.
- No change to `CLAUDE.md` is needed unless it lists the wiki pages.

## Edge Cases

- The texts must not assume a folder name: refer to "the brain folder" (the system prompt tells the agent its name).
- `prep` with no argument asks who or what to prepare for instead of guessing.
