---
id: t8d.3v
title: "feat(agent): semantic search finds passages anywhere in a note, not only its beginning"
status: done
priority: P2
created: "2026-11-29T00:59:42.102349134Z"
updated: "2026-11-29T07:12:03.573752292Z"
tags:
  - agent
  - backend
depends_on:
  - t8d.8f
attempts: 1
---

## Summary
`CaveVectorIndex` embeds each note as one vector of its whole body. The embedding model reads only its first few hundred tokens, so everything after the opening of a long note is invisible to semantic search and to Ask mode. Index notes in passages instead, and let `semantic_search` return the passage that matched.

## Acceptance Criteria
- [ ] Notes are split into passages in the core: along headings first, then paragraphs, each passage at most what the embedding model reads (a size constant sized for the default model, about 200 words), never splitting inside a fenced code block unless the block alone is too large. A short note is one passage
- [ ] The text embedded for a passage is prefixed with the note's title and the heading path (`Volvo > Service > Brakes`), so a passage keeps its topic; the prefix is not part of what is returned
- [ ] Each passage records its note slug, heading path and body line range
- [ ] `.granit/embeddings.bin` has a new format version: a cache of the old format (or another model) is discarded and rebuilt, never misread. A note is re-embedded only when its mtime changed, as today, and all its passages are replaced together
- [ ] `CaveVectorIndex::search` ranks passages; `semantic_search` returns per result `slug`, `heading`, `line` (first body line), `snippet` (the passage text, capped) and `score`, at most 2 passages per note so one note cannot fill the results
- [ ] `update_note` / `remove_note` / rebuild cancellation behave as today (debounce, superseded index never writes the cache)
- [ ] The rig `VectorStoreIndex` impl keeps working for Ask mode with whole-note content for now (the next task changes what Ask injects)
- [ ] Tests: the splitter (headings, long paragraphs, code blocks, CRLF, empty note, setext headings), cache round-trip and old-format discard, a passage deep in a long note is found by a query that the old whole-note embedding misses (use the bundled model as existing index tests do, or a fake embedder if they use one)
- [ ] Measure and report in the hand-back: passages and rebuild time for the fixture cave and, if available, a large cave; the cache size
- [ ] Docs: `docs/content/wiki/agent-tools-and-rag.md` (how notes are indexed, that the index rebuilds once after the update), `CLAUDE.md` (RAG)

## Implementation Notes
- `granit-core/src/agent/vectordb.rs` (`EmbeddingEntry`, `EmbeddingCache`, `rebuild`, `update_note`, `search`, `load_cache`, `EMBED_CHUNK_SIZE`), `granit-core/src/agent/tools/semantic.rs`.
- Headings and code ranges come from the core's markdown pass, not a second parser; put the splitter in `granit-core/src/markdown/` or beside the index with its own tests.
- Search is a linear scan over all vectors; that stays fine for tens of thousands of passages. Do not add an ANN index.

## Edge Cases
- Frontmatter is never embedded (the body only, as today).
- A note of one enormous paragraph or table is cut on line boundaries.
- Rebuilding a big cave takes several times longer than before (more vectors): the rebuild must still be cancellable between batches and must not block opening the cave.