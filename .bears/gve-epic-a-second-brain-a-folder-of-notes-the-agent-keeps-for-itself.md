---
id: gve
title: "Epic: A second brain: a folder of notes the agent keeps for itself"
type: epic
status: done
priority: P2
created: "2026-11-29T13:23:38.321083185Z"
updated: "2026-11-29T19:50:57.074669649Z"
tags:
  - agent
  - backend
  - frontend
  - docs
---

## Scope

Let the agent keep a "second brain" inside the cave: a folder of ordinary notes (people, teams, projects, decisions) that it synthesizes from the user's own notes and from outside sources the user hands it, and maintains itself. The user's notes stay the sources and the agent's edits to them stay reviewed; the brain folder is agent-owned and written without review, but it is a normal folder, so the user reads it in the explorer and wiki-links, backlinks, tags and RAG work across both.

Decided with the user:

- **Not OKF.** The Open Knowledge Format has no wiki-links, identifies notes by path and reserves `index.md` / `log.md` per directory, all of which clash with the cave model.
- **A visible folder**, not a hidden one (`.brain` would be outside note scans: no links, no backlinks).
- **Agent-owned**: the agent may rewrite a brain page; the user's own thinking belongs in their notes.
- **One slug namespace, one page per name.** Brain notes share the cave's globally unique slugs. `create_note` already refuses an existing name (`CaveError::AlreadyExists`), so the cave can never be left unopenable; the prompt tells the agent that a name already taken outside the brain is the user's note, which it links to (and proposes changes to through review) instead of making a second page under another name. Ownership follows location: moving a note into or out of the brain folder hands it over.
- **Two ways in, both tasks in the docs**: `digest` folds the user's own changed notes into the brain; `ingest` files an outside source (a URL, or pasted text such as an email or a chat) by saving it as a source note in the brain first, so every claim has a note to link.
- **No scheduling, no import of non-notes files, no provenance fields, no brain panel** in this epic.

## Acceptance Criteria

- [ ] A cave setting names a brain folder; the agent's body edits to notes inside it are written at once while edits elsewhere are still staged for review.
- [ ] The default system prompt tells the agent about the brain folder and the one-page-per-name rule when one is set.
- [ ] The agent can list the notes modified since a date, so a digest finds what changed.
- [ ] A task can be run from the agent files panel without typing it in the chat.
- [ ] The user docs explain how to set a brain up, with a skill and tasks to copy (digest for your own notes, ingest for outside sources).
- [ ] A cave without a brain folder behaves exactly as before.
