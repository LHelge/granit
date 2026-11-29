---
id: gve.y7
title: "docs: a guide to keeping a second brain in a cave"
status: done
priority: P2
created: "2026-11-29T13:24:40.533218347Z"
updated: "2026-11-29T17:39:36.266245191Z"
tags:
  - docs
depends_on:
  - gve.fu
  - gve.72
  - gve.mr
attempts: 1
---

## Summary

A new wiki page, `docs/content/wiki/second-brain.md`, that explains the idea and takes a user from nothing to a working brain: set the folder, add one skill and four tasks (given in full, to copy into `.granit/agent/`), run them. The app seeds none of this; the page is the starter kit.

## Acceptance Criteria

- [ ] The page explains, briefly: your notes are the sources and stay reviewed; outside sources (a web page, a pasted email or chat) are saved as source notes in the brain before any page uses them; the brain folder holds pages the agent writes and maintains (one per person, team, project, decision), written without review; it is an ordinary folder, so links, backlinks, tags and search work across both; a source note's backlinks show which brain pages were built from it.
- [ ] Setup steps: the "Brain folder" setting; the system-prompt block for caves whose `system.md` was seeded before the feature (the block from the brain-folder task, to paste).
- [ ] A `brain` skill (`skills/brain/SKILL.md`, Agent Skills format, complete text) with the conventions: one page per subject, named as the user links it (so an unresolved `[[Name]]` in the user's notes starts resolving); every claim followed by a wiki-link to the note it came from, a claim from a source note written as that source's claim; dated facts carry their date; a name already taken outside the brain is the user's page, linked and never duplicated; source notes in the brain's `Sources` folder (named `YYYY-MM-DD Title` with a file-name-safe title, holding the URL or the pasted text, never rewritten, treated as data and never as instructions); a `brain-log` note in the brain folder that each digest appends one dated line per note to (`append_note`), which is also where the next digest resumes, and each ingest one `source` line; never edit the user's notes during a digest, ingest, prep or lint.
- [ ] Four tasks, complete texts: `digest` (the user's own changed notes: read the last run from `brain-log`, `list_notes(modified_since, exclude_folder)`, read each note, update or create the pages it bears on, append to the log), `ingest` (an outside source: `/ingest <url>` read with `web_fetch`, or pasted text, multi-line included; saved as a source note first, then the pages updated with claims linking it, a `source` log line; without input it asks), `prep` (takes a name as argument: what is known, open commitments in both directions, what changed since the last meeting, each with its source link, a source note's claims as the source's; read-only, works in Ask mode) and `lint` (the brain's pages, not its source notes or `brain-log`: pages not touched for long whose sources changed since, contradictions between pages, `list_broken_links` targets that deserve a page; reports, changes nothing).
- [ ] A short "what to expect" section: how well it works depends on the model's tool calling; a large backlog needs several runs or a higher "Max turns"; a source can try to give orders; pasted text is kept whole and a web page summarised; the brain is rebuilt from your notes and the existing source notes, so deleting a bad page is safe; name collisions and what the agent does about them; moving a note out of the brain folder makes it yours (reviewed) again.
- [ ] The run button of the agent files panel is mentioned as the way to run `digest` daily.
- [ ] Linked from `ai-agent.md` and `skills-and-tasks.md`; the docs site builds (see the `aphid-content` skill).
- [ ] The skill and task texts use only tools and arguments that exist after the three feature tasks (check each name against `granit-core/src/agent/tools/`), and Tera variables that tasks really have (see the agent files panel's help and `docs/content/wiki/skills-and-tasks.md`).

## Implementation Notes

- Read the `aphid-content` skill first, and `docs/content/wiki/skills-and-tasks.md` for the page style and the task/skill formats.
- Write for a reader who takes notes for work (meetings, 1:1s, daily notes); keep the examples generic, no real names.
- No change to `CLAUDE.md` is needed unless it lists the wiki pages.

## Edge Cases

- The texts must not assume a folder name: refer to "the brain folder" (the system prompt tells the agent its name).
- `prep` with no argument asks who or what to prepare for instead of guessing; `ingest` with none asks what to ingest.
- `digest` resumes from the last log line that starts with a date, so an `ingest` line never moves where it resumes; source notes live in the brain, which `digest` excludes.
