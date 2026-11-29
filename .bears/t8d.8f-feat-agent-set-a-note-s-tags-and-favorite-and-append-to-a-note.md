---
id: t8d.8f
title: "feat(agent): set a note's tags and favorite, and append to a note"
status: done
priority: P2
created: "2026-11-29T00:59:16.430918328Z"
updated: "2026-11-29T02:38:44.479399371Z"
tags:
  - agent
  - backend
depends_on:
  - t8d.ux
attempts: 1
---

## Summary
The agent can set a note's icon and presentation but not its tags or favorite, and to add a line to a note it must either rewrite the whole body or find text to replace. Close both gaps.

## Acceptance Criteria
- [ ] `create_note` and `update_note` take optional `tags` (the full list, normalized with `granit_core::cave::normalize_tag`: trimmed, lowercased, no duplicates) and `favorite` (bool). Like icon and presentation, they are written at once through the core's header edit (`Cave::edit_note_header`), not staged, and touch only their own frontmatter keys
- [ ] `update_note`'s `content` becomes optional, so tags, favorite, icon or presentation can change without resending the body; a call with nothing to change is an error that says what can be passed
- [ ] New tool `append_note(slug?, text)`: adds `text` at the end of the body after exactly one blank line (none for an empty note), keeping the note's line ending; `slug` omitted means the open note. With `agent.review_edits` on it stages like `edit_note` (appending to the staged body when there is one) and returns `"staged": true`
- [ ] `append_note` is in `MUTATING_TOOLS`, the catalogue, `build_tool_call_info` and has a status phrase; tool descriptions say when to prefer it over `edit_note` / `update_note`
- [ ] Tests: tags normalized and deduplicated, unknown frontmatter keys and comments survive, body bytes unchanged by a tags-only update; append on empty, LF and CRLF notes, staged and unstaged, twice in a row
- [ ] Docs: `docs/content/wiki/agent-tools-and-rag.md`, `CLAUDE.md` (Tools, Reviewed edits)

## Implementation Notes
- `granit-core/src/agent/tools/writing.rs` (`UpdateNoteTool`, `CreateNoteTool`, `STAGED_NOTE`), `granit-core/src/cave/header.rs` (`HeaderEdit`), `cave/pending.rs` (`Cave::stage_note_body`, `staged_or_disk_body`).
- A daily note is appended to with `open_daily_note` then `append_note`; no separate journaling tool.

## Edge Cases
- `tags: []` removes all tags.
- A header edit on a note with a staged body must not move the note off its staged `base` (the header edit keeps the body as on disk; add a test that the staged entry survives and is still keepable).
- An invalid icon id is still rejected as today.