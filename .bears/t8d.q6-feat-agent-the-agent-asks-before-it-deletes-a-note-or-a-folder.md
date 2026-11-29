---
id: t8d.q6
title: "feat(agent): the agent asks before it deletes a note or a folder"
status: done
priority: P2
created: "2026-11-29T01:00:10.693881639Z"
updated: "2026-11-29T02:45:08.561399515Z"
tags:
  - agent
  - frontend
  - backend
depends_on:
  - t8d.e4
attempts: 1
---

## Summary
The agent's edits are staged for review, but `delete_note` and `delete_folder` run at once and cannot be undone. Make them wait for the user: the chat shows what is about to be deleted with Allow and Deny.

## Acceptance Criteria
- [ ] Core: before `delete_note` or `delete_folder` runs, the agent asks its host and waits. The request says the tool, the target and what it covers (for a folder: how many notes and subfolders, read from the cave at that moment). The core stays UI-free: the host supplies the answer through a small trait or channel given to `Agent::from_config` / the stream; with none supplied (tests, other hosts) deletes are **denied**, not allowed
- [ ] Implemented with rig's `AgentHook::on_dispatch` (`DispatchAction::{Proceed, Deny}`): Deny gives the model a refused tool result saying the user declined, so it can carry on; it is not an error in the chat
- [ ] Chat: a card pinned above the composer (like the review card) with the question, e.g. "Delete the folder Projects/Old with 12 notes?", and Deny / Allow buttons (Deny is the default focus; Allow in the danger colour). The status row says "Waiting for you…" meanwhile
- [ ] Waiting for the answer never times out the reply: `AgentStream::ITEM_TIMEOUT` does not run while a request is pending
- [ ] Stopping the reply, New conversation, a provider/model/mode change, a cave switch and a restore all cancel a pending request as a denial; nothing is deleted after the reply was stopped
- [ ] A turn with several deletes asks for each, one at a time, in order
- [ ] There is no setting: deletes always ask, in Agent mode (Ask mode has no delete tools)
- [ ] The default system prompt gains one sentence that deletions need the user's approval
- [ ] Tests: core (allow runs the delete, deny leaves the cave untouched and returns the refusal, no approver denies) and chat (`gpui::test`: the card appears, Allow deletes and emits `NotesRemoved`/`NotesChanged`, Deny keeps the note, stop while pending deletes nothing, the timeout does not fire while waiting — advance the clock past 120 s)
- [ ] Docs: `docs/content/wiki/ai-agent.md`, `agent-tools-and-rag.md`, `CLAUDE.md` (AI agent, `chat/`)

## Implementation Notes
- `granit-core/src/agent/mod.rs` (builder: `add_hook`; `AgentStream::next_item`'s timeout), `granit-core/src/agent/tools/organization.rs` (the two delete tools; the folder's note count from the `Cave`), `granit-app/src/chat/mod.rs` and `review_card.rs` as the model for a pinned card, `ui.rs` for sizes.
- One way to keep the timeout honest: the approval request travels as an `AgentStreamItem::ApprovalRequested { id, .. }` and the host answers through a handle on the stream; `next_item` skips the timeout while one is open.
- Staged edits of a deleted note are dropped by `Cave::delete_note` as today.

## Edge Cases
- The note or folder was already removed by the user while the card was shown: Allow returns the tool's normal not-found error to the model.
- The window closes or the app quits with a request pending: treated as denied.
- The target named by the model does not exist: no card, the tool's error goes straight back.