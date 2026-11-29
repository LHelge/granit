---
id: gve.72
title: "feat(agent): the agent can list the notes changed since a date"
status: done
priority: P2
created: "2026-11-29T13:24:22.504363144Z"
updated: "2026-11-29T15:17:11.881379012Z"
tags:
  - agent
  - backend
depends_on:
  - gve.fu
attempts: 1
---

## Summary

`list_notes` gains a `modified_since` argument, so an agent that folds new notes into its brain (or writes a weekly summary) asks for exactly the notes changed since its last run instead of listing the cave and comparing dates itself. It also gains `exclude_folder`, so that run can leave out the brain folder the agent itself keeps writing to.

## Acceptance Criteria

- [ ] `NoteFilter` (`granit-core/src/cave/listing.rs`) gains `modified_since: Option<DateTime<Utc>>` (keeps notes whose `modified`, the frontmatter's `modified_at` else the file time, is at or after it; a note with no known time is left out) and `exclude_folder: Option<&str>` (same matching and normalization as `folder`, inverted; blank is no exclusion).
- [ ] `list_notes` takes `modified_since` as a local date `YYYY-MM-DD` (from the start of that day, local time) or a local `YYYY-MM-DD HH:MM:SS`, the two formats its own `modified` output and `read_note` already use; anything else is `CaveError::InvalidArguments` with a message naming the formats.
- [ ] `list_notes` takes `exclude_folder`; with `folder` and `exclude_folder` both set, both apply.
- [ ] The filters combine with `query`, `tag`, `sort` and `limit`; `total` and `truncated` count after filtering.
- [ ] The tool's description and argument docs say what both do; `agent/activity.rs` `tool_call_info` shows them in the call's main argument (e.g. `since 2026-11-20`) and the phrase test still passes.
- [ ] Tests: core filter tests (boundary instant, missing time, exclusion of a nested folder, `brain` vs `brainstorm`); tool tests for both date formats and a malformed one.
- [ ] Docs: `CLAUDE.md` (the `list_notes` description in AI agent → Tools), `docs/content/wiki/agent-tools-and-rag.md`.

## Implementation Notes

- Tool: `ListNotesArgs` / `ListNotesOutput` in `granit-core/src/agent/tools/navigation.rs`; listing in `Cave::find_notes` (`granit-core/src/cave/listing.rs`).
- Reuse the folder matching `NoteFilter::folder` already has for `exclude_folder`; do not write a second path matcher (the brain-folder check of the previous task has the same shape: share one function if it fits).
- Local-time parsing with `chrono`, as the output formatting does.

## Edge Cases

- A date in the future lists nothing (not an error).
- A local time that does not exist or is ambiguous at a DST change: take the earliest valid instant.
- Header-only edits stamp `modified_at`, so they count as changes; that is intended.
