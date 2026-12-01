---
id: b8p
title: Seed the brain and slides skills into a cave that lacks them
status: open
priority: P2
created: "2026-12-01T22:13:43.246455411Z"
updated: "2026-12-01T22:13:43.246455411Z"
tags:
  - agent
  - backend
  - docs
---

## Summary
Granit ships two skills, `brain` and `slides`, whose texts today only exist in the user docs to copy by hand (`docs/content/wiki/second-brain.md`, `docs/content/wiki/presentations.md`). When a cave is opened, a skill that does not exist is written to `.granit/agent/skills/<name>/SKILL.md`, as `system.md` is seeded today. A skill the user has changed is never overwritten.

## Acceptance Criteria
- [ ] The two skill texts live once in the repository (files beside the code, `include_str!`, like `cave/presentations/default.css`), and the docs pages show the same text (a test compares them, as one does for the system prompt's paragraph if practical, else the docs say the skill is seeded and stop repeating it).
- [ ] Opening a cave (`granit_core::open::prepare_cave`) writes each skill whose folder does not exist. An existing `SKILL.md`, changed or not, is left byte for byte.
- [ ] A skill the user deleted is not seeded again on the next open (see Edge Cases for how this is remembered).
- [ ] An unchanged seeded skill is replaced when Granit ships a newer text; a changed one never is. "Unchanged" is decided by comparing the file with the texts Granit has seeded (a hash of what was written, kept with the marker below), not by modification time.
- [ ] The seeded skills show in the Agent files tab and in the system prompt's skill list like any other skill; seeding during open needs no agent reset of its own (the agent is built after).
- [ ] A failed write (read-only cave) is logged and does not stop the cave from opening.
- [ ] Tests: missing → seeded; present and modified → untouched; deleted → stays deleted; unchanged with a newer shipped text → updated.
- [ ] Docs: `second-brain.md` and `presentations.md` say the skill is there already and how to change or remove it; `skills-and-tasks.md` mentions the seeded skills; CLAUDE.md's Agent documents paragraph.

## Implementation Notes
- Seeding of `system.md`: `granit-core/src/open.rs` (`prepare_cave`) and `granit-core/src/cave/agent_docs.rs`; skills are written with `save_skill` / created under `skills/<name>/SKILL.md`.
- The texts to ship are the fenced blocks in the two docs pages (frontmatter `name` and `description` included).
- The tasks of the brain page (`digest`, `ingest`, `prep`, `lint`) and `/deck` are not part of this task: only the two skills.
- Remember what was seeded in one small file in `.granit/agent/` (for example `seeded.json`: per skill name, the hash of the text written). It answers both "was this deleted by the user" (name recorded, folder gone → leave) and "is this unchanged" (file hash equals the recorded one → may update). It is part of the cave, so it follows backups.

## Edge Cases
- A cave that already has a `brain` or `slides` skill the user pasted from the docs, with no marker: treat it as the user's, never overwrite, and record nothing that would make it look seeded.
- The `brain` skill is only useful with a brain folder set (`agent.brain_folder`). Decide in the task: seed it always (simplest, the description keeps the model from loading it without a brain), or only once a brain folder is configured. Recommended: always, so the docs' setup has one step less.
- A skill folder that exists without `SKILL.md`: leave it.
- An in-place restore opens the restored cave through the same path; the marker comes from the backup, so nothing is re-seeded unexpectedly.
