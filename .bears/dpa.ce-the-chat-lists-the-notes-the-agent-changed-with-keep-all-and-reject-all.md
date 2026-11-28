---
id: dpa.ce
title: The chat lists the notes the agent changed, with keep all and reject all
status: done
priority: P2
created: "2026-11-28T21:41:46.551284986Z"
updated: "2026-11-28T23:33:50.942219359Z"
tags:
  - frontend
  - agent
depends_on:
  - dpa.jc
  - 4mw.t4
attempts: 1
---

## Summary
Visual-design task (the orchestrator does this one). A review card in the chat panel, as on `design/Review.dc.html`: "N notes to review", one row per note with its `+added −removed` counts (a click opens the note, which shows its review), and Reject all / Keep all for everything staged.

## Acceptance Criteria
- [ ] The card is pinned between the transcript and the composer (not part of the Markdown transcript, so it always reflects the current staging area rather than one reply) and shows only while something is staged
- [ ] Rows come from `review_ops::pending_summary`, refreshed on `CaveEvent::PendingEditsChanged`; the open note's row is highlighted; a click emits `ChatEvent::OpenNote`
- [ ] Keep all / Reject all call `review_ops::keep_everything` / `reject_everything`; a note whose keep fails (`BaseChanged`) stays listed with its error and the others are still kept
- [ ] More than five notes: the list scrolls within about five rows
- [ ] "New conversation", changing provider/model/mode and a stopped reply leave staged changes in place (they belong to the cave, not the conversation); the card stays
- [ ] Tests: the card appears after a staged tool result, its buttons empty the staging area and write or discard as expected, a row click opens the note
- [ ] Docs: `ai-agent.md` ("Reviewing edits"), the `chat/` bullet in `CLAUDE.md`

## Implementation Notes
- `chat/mod.rs` (render between transcript and composer), a small `chat/review_card.rs`
- Uses `ui::list_row` and the buttons of the look-and-feel epic

## Edge Cases
- The chat panel is hidden while changes are staged: the note's own review bar and the sidebar marker still show them
- A cave switch clears the card with the chat
