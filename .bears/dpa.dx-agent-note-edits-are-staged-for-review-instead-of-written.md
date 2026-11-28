---
id: dpa.dx
title: Agent note edits are staged for review instead of written
status: done
priority: P1
created: "2026-11-28T21:41:10.686072736Z"
updated: "2026-11-28T23:11:44.114371591Z"
tags:
  - backend
  - agent
attempts: 1
---

## Summary
The core half: a staging area for the agent's body edits, a line diff into changes, and keep/reject operations. With `agent.review_edits` on (the default), `edit_note` and `update_note` stage instead of writing. No UI in this task: until the review view lands, the app keeps staged edits automatically (see the last criterion), so behaviour for the user is unchanged.

## Acceptance Criteria
- [ ] `granit-types`: `AgentConfig.review_edits: bool`, serde default `true`
- [ ] `granit-core/src/cave/pending.rs` (or `agent/pending.rs`): `PendingEdits`, held by `CoreState` behind its own mutex and cleared by `install_cave` and when a cave closes. Per note slug (case-insensitive like slugs): `base` (the body on disk when the first edit was staged) and `proposed`
- [ ] `PendingEdits::changes(slug) -> Vec<Change>`: a line diff of `base` → `proposed` with the `similar` crate (already in `Cargo.lock`; add it to `granit-core`), grouped into changes with up to 2 context lines; each `Change` has a stable index, the removed and added lines, the context lines, the 0-based body line it starts at, and for a one-line-for-one-line replacement the changed word ranges (`similar`'s inline diff)
- [ ] `summary() -> Vec<PendingSummary { slug, added, removed, changes }>` for the chat card and the sidebar
- [ ] `keep(slug, index)`: returns the body with that one change applied to `base`; the caller writes it, then `advance_base(slug, body)`; `reject(slug, index)`: removes that change from `proposed`. An entry whose `base == proposed` disappears. `keep_all(slug)` returns `proposed`; `reject_all(slug)` drops the entry. Property test: keeping every change one by one in any order yields `proposed`; rejecting all yields `base`
- [ ] Tools: with `review_edits` on, `edit_note` and `update_note` (body only; a rename, tag, icon, favorite or presentation change in `update_note` is still applied at once) stage into `PendingEdits`; `edit_note` finds `old_text` in the staged body when one exists; the `read_note` tool returns the staged body and says in its output that it has unreviewed changes. Tool outputs gain `"staged": true` so the model knows the change awaits the user's review
- [ ] `rename_note` / `move_note` carry the entry to the new slug; `delete_note` drops it (agent tools and `Cave` operations alike, so UI renames are covered)
- [ ] `review_edits` off: the tools write as today; switching it off with entries staged is refused by the app task, not here
- [ ] The system prompt template (`DEFAULT_SYSTEM_PROMPT_TEMPLATE`) gets one sentence, behind a `PromptContext` flag, saying edits are proposed and the user reviews them; existing `system.md` files are not rewritten
- [ ] Interim app behaviour: after each tool result the chat calls a small `cave_ops::keep_all_pending` so staged edits are written at once (removed by the review-view task)
- [ ] Docs: the AI agent and Architecture sections of `CLAUDE.md`; `agent-tools-and-rag.md` (tools' new behaviour), `configuration.md` (`agent.review_edits`)

## Implementation Notes
- `granit-core/src/agent/tools/writing.rs` (`EditNoteTool`, `UpdateNoteTool`), `tools/reading.rs`, `tools/organization.rs`, `tools/mod.rs` (`build_toolset` passes the shared `PendingEdits`), `state.rs`, `cave/notes.rs` (`edit_note`, `update_note`), `agent/prompt.rs`
- Errors: a `thiserror` variant on `CaveError` or a small `PendingError` (`NoSuchChange`, `BaseChanged`)
- `keep` must detect a changed file: compare the note's current body with `base` first and return `BaseChanged` if they differ

## Edge Cases
- CRLF notes: diff on lines without their terminators and rebuild with the note's own line ending
- A staged `update_note` to a note with no trailing newline; an edit that only changes the trailing newline
- Two edits to the same note in one turn merge into one entry with the original `base`
- `create_note` followed by `edit_note`: the note exists on disk (creation is immediate); the edit is staged against the created body
- Other read tools (`search_content`, `list_todos`, `semantic_search`) read the disk and do not see staged text: documented limitation
