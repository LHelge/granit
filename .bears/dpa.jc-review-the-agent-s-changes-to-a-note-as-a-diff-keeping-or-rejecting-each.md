---
id: dpa.jc
title: Review the agent's changes to a note as a diff, keeping or rejecting each
status: done
priority: P1
created: "2026-11-28T21:41:31.817618478Z"
updated: "2026-11-28T23:26:38.710969089Z"
tags:
  - frontend
  - editor
  - agent
depends_on:
  - dpa.dx
  - 4mw.5b
attempts: 1
---

## Summary
Visual-design task (the orchestrator does this one). While a note has staged agent changes, the note view shows a review instead of the editor, as on `design/Review.dc.html`: a review bar ("N changes to review", +/− line counts, previous/next, Reject all, Keep all) and the note's changes as cards with removed lines struck through on a red tint, added lines on a green tint, changed words marked, and Keep / Reject per card. This task also adds the app operations and removes the interim auto-keep.

## Acceptance Criteria
- [ ] `granit-app/src/review_ops.rs`: `pending_summary`, `changes(slug)`, `keep(slug, index)`, `reject(slug, index)`, `keep_all(slug)`, `reject_all(slug)`, `keep_everything`, `reject_everything`. A keep writes through `cave_ops::save_note` (frontmatter kept, RAG index, `NotesChanged`) and then advances the base; every operation emits a new `CaveEvent::PendingEditsChanged`. Nothing else touches `PendingEdits` from the app
- [ ] The chat emits `PendingEditsChanged` after a tool result that staged something; the interim `keep_all_pending` from the core task is removed
- [ ] `NoteView` shows `ReviewView` instead of the editor when the open note has staged changes, and returns to the editor (reloading the body) when none remain; the header and top bar stay, with "Edited by the agent" in place of the save state
- [ ] The review draws context lines and changes as plain text in the note font (markdown source, not live preview), code-fence and table lines in the monospace font; the `+` / `−` gutter signs and the strikethrough carry the meaning besides the colours
- [ ] Previous/next move a highlighted current change and scroll it into view; keys while the review is shown: next/previous change, keep and reject the current one (new actions with doc comments, per-OS constants, listed by the shortcuts dialog)
- [ ] Before a message is sent to the agent, the open note's unsaved edits are written (so the staged `base` is what the editor showed); if that fails the message is not sent and the error shows
- [ ] `BaseChanged` on keep (the file changed underneath) shows in the review bar with the one way out, "Reject all"
- [ ] Find, copy-as-HTML and the header edits (tags, icon, rename) are disabled or work on the on-disk note while the review shows: rename works and the staged entry follows; find and copy are disabled with a tooltip
- [ ] Switching caves or quitting with staged changes asks first (a `window.prompt` like the restore dialogs): keep all, discard, or cancel
- [ ] Settings › Agent: a "Review edits" switch (`agent.review_edits`); turning it off while changes are staged is refused with a message
- [ ] Tests (`#[gpui::test]`): staged edit shows the review; keep one, reject one, keep all, reject all each leave the expected file and view; cave switch prompt; the setting
- [ ] Docs: `ai-agent.md` (a "Reviewing edits" section), `CLAUDE.md` (`note_view/`, `events.rs`, a `review_ops.rs` bullet, GPUI conventions' list of write paths)

## Implementation Notes
- New `note_view/review.rs`; `note_view/mod.rs` (which child shows), `events.rs`, `chat/mod.rs` (the tool-result hook, the pre-send flush through the workspace), `workspace.rs` (`save_before_switch`, quit), `settings/agent.rs`
- Colours: `success` and `danger` at ~15 % alpha for line tints, ~30 % for word marks; current change bordered in the accent. Use `ui.rs` builders for buttons and the bar
- The review is a plain GPUI list (`uniform_list` is not suitable: rows wrap); a note with thousands of changed lines should still scroll: render with `list` and variable heights

## Edge Cases
- The reviewed note is renamed, moved or deleted from the explorer: the review follows or closes
- The agent stages more changes while the review is open: the list updates and the current change stays if it still exists
- A staged change in a note that is not open: nothing changes in the main area (the chat card and sidebar tasks surface it)
- Templates, skills and tasks are never staged
