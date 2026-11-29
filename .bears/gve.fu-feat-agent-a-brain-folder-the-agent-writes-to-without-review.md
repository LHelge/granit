---
id: gve.fu
title: "feat(agent): a brain folder the agent writes to without review"
status: done
priority: P1
created: "2026-11-29T13:24:22.483589264Z"
updated: "2026-11-29T15:03:26.961190991Z"
tags:
  - agent
  - backend
  - frontend
attempts: 1
---

## Summary

A new cave setting, `agent.brain_folder`, names a folder that belongs to the agent. With `review_edits` on, `edit_note`, `append_note` and `update_note` write the body of a note inside that folder (at any depth) at once, and keep staging every other note for review. The default system prompt tells the agent the folder exists and how to use it. Nothing changes for a cave that sets no brain folder.

## Acceptance Criteria

- [ ] `AgentConfig.brain_folder: Option<String>` in `granit-types/src/agent.rs`, serde default `None`, not serialized while unset; an existing `config.yml` loads and saves unchanged.
- [ ] A normalizing accessor (e.g. `AgentConfig::brain_folder()`) trims whitespace and leading/trailing `/`; a blank value is `None`. The cave root can therefore never be the brain folder (that would silently switch review off for everything).
- [ ] Whether a note is in the brain is decided in `granit-core` by one function over the note's path relative to the cave root (the folder itself or any folder below it; path components compared, so `brain` does not match `brainstorm/`; compared case-insensitively like slugs).
- [ ] With `review_edits` on and a brain folder set: `edit_note`, `append_note` and `update_note` (with `content`) on a brain note write it and return `"staged": false`; on any other note they stage as today.
- [ ] A note that already has a staged edit keeps being staged, wherever it is (it was moved into the brain, or the setting changed, while staged): the new edit merges into the staged body as today.
- [ ] With `review_edits` off, or no brain folder, behaviour is byte-for-byte what it is now (existing tests untouched and passing).
- [ ] `delete_note` / `delete_folder` inside the brain still ask for approval.
- [ ] `PromptContext` gains `brain_folder: Option<String>` (set in Agent mode only) and `DEFAULT_SYSTEM_PROMPT_TEMPLATE` gains a block, rendered only when it is set, that says in plain sentences: the folder is the agent's own knowledge base of pages it synthesizes from the user's notes; its edits there are written at once (and, when `review_edits` is on, that edits elsewhere are still proposed); pages there link the notes they were built from with wiki-links; and note names are unique across the whole cave, so when a name is already taken by a note outside the folder that note is the user's page for the subject: link to it and do not create a second page under another name.
- [ ] The tool descriptions of the three body tools stay truthful: where they say the change is staged, they say it is not for notes in the brain folder (name the folder in the description when one is set).
- [ ] Settings → Agent: a "Brain folder" text field right under "Review edits" (`fields::text_field`, `SettingsCtx::typed_setter`, so it commits on the typing pause, Enter or blur), with a one-line description; an empty field unsets it.
- [ ] Changing it is an agent config change: the agent is reset (it is part of `AgentConfig`, so this should follow; a test checks it), the RAG index is not rebuilt.
- [ ] Tests in `granit-core`: brain note written / other note staged in one run; nested folder; `brain` vs `brainstorm`; already-staged note stays staged; prompt renders the block only when set. A `granit-app` test that the settings field writes the config.
- [ ] Docs: `CLAUDE.md` (Reviewed edits, the settings' Agent group, the prompt's context), `docs/content/wiki/ai-agent.md` and `configuration.md` (and `system-prompt.md` for the new template variable).

## Implementation Notes

- The three tools get their flag in `build_toolset` (`granit-core/src/agent/tools/mod.rs`, around the "body-editing tools" comment) as `review_edits: config.review_edits`, and branch on it in `granit-core/src/agent/tools/writing.rs` (`if self.review_edits` / `if !self.review_edits`). Replace the bool with a small policy value (review on/off plus the normalized brain folder) and ask it per call, with the resolved note's relative path, whether to stage. Keep the "is this path in the brain" function on the core side (e.g. beside `Cave::stage_note_body` in `granit-core/src/cave/mod.rs`, or in `cave/pending.rs`), not in the tool.
- "Already staged" is `cave.pending_edits().lock().contains(&slug)`; lock order is cave, then pending edits.
- `create_note` already writes at once everywhere and header changes (tags, favorite, icon, presentation) are never staged; neither changes.
- Prompt: `granit-core/src/agent/prompt.rs` (`PromptContext::from_config`, `context.insert`), template in `granit-types/src/agent.rs` next to the `{% if review_edits %}` block. Existing caves have their own seeded `system.md`, which is not rewritten: say so in the docs, with the block to paste.
- Settings: `granit-app/src/settings/agent.rs`, beside the `review_edits` switch.

## Edge Cases

- The folder does not exist yet: fine, nothing is in it; `create_note` with that folder creates it as it does any folder.
- The folder is renamed or moved by the user or by `move_folder`: the setting is not rewritten (it is a name, not a handle). Document it; do not build tracking.
- A brain note moved out of the folder is the user's from then on: the next edit is staged.
- Ask mode has no mutating tools; the prompt block is not rendered there.
- The agent's `toggle_todo` refusal for staged notes is unchanged (a brain note is rarely staged).
