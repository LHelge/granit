---
id: t8d.cz
title: "feat(agent): Ask mode adds only the relevant passages of your notes"
status: done
priority: P2
created: "2026-11-29T01:00:10.673970416Z"
updated: "2026-11-29T07:28:29.322707254Z"
tags:
  - agent
  - backend
  - frontend
depends_on:
  - t8d.3v
  - t8d.e4
attempts: 1
---

## Summary
In Ask mode every message gets the **full text** of the 5 most similar notes, however weak the match and however long the notes, even for "hi". With the passage index in place, inject the matching passages instead: only those above a relevance threshold, within a size limit, each labelled with its note so the model can cite and read on.

## Acceptance Criteria
- [ ] Ask mode's automatic context is passages from `CaveVectorIndex` (slug, heading path, text), not whole notes
- [ ] Only passages with a score at or above `rag.min_score` are added; a message that matches nothing gets no note context at all
- [ ] The added context is capped (`rag.max_context_chars`, default about 6000) and at most `rag.top_n` passages (default stays 5; its meaning changes from notes to passages)
- [ ] Each passage is presented with its note as a wiki-link target and heading (e.g. `[[Volvo]] > Service > Brakes`), and the default system prompt's Ask paragraph says the excerpts are passages and that `read_note` gets the whole note
- [ ] `granit-types` `RagConfig`: `min_score` and `max_context_chars` with serde defaults; existing caves load unchanged. The default `min_score` is chosen from measurements with the bundled model on the fixture cave (related vs unrelated queries) and the numbers are reported in the hand-back
- [ ] Settings → Agent → RAG: number fields for the two new values beside "top N" (typed fields through `SettingsCtx::typed_setter`), with one-line hints; changing them resets the agent like other agent config, without rebuilding the index
- [ ] Agent mode is unchanged: no automatic context, `semantic_search` on demand
- [ ] Tests: below-threshold passages are left out, the cap cuts whole passages (never mid-passage), no context for an unrelated message, config defaults and round-trip
- [ ] Docs: `docs/content/wiki/agent-tools-and-rag.md` (Ask mode, the three RAG settings), `configuration.md`, `system-prompt.md` if it quotes the default prompt, `CLAUDE.md` (Modes, RAG, settings)

## Implementation Notes
- `granit-core/src/agent/mod.rs` `configure_agent` (`dynamic_context(rag_top_n, index)`), `vectordb.rs` (`VectorStoreIndex::top_n`, which builds the injected document: apply the threshold and the cap there or in a small wrapper type given to `dynamic_context`), `granit-types/src/agent.rs` (`RagConfig`, `DEFAULT_SYSTEM_PROMPT_TEMPLATE`), `granit-core/src/config.rs` (`rag_index_action`: the new fields must not trigger an index rebuild).
- Existing caves keep their own `system.md`; only the built-in default changes. The `rag` template variable keeps its meaning.

## Edge Cases
- The index is still building: whatever passages exist are used, as today.
- A staged (unreviewed) note: passages come from the disk, as for the other read paths.
- `rag.enabled: false` or no index: no context and no `semantic_search`, as today.