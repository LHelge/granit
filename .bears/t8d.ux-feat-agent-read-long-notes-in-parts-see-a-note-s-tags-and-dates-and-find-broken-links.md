---
id: t8d.ux
title: "feat(agent): read long notes in parts, see a note's tags and dates, and find broken links"
status: done
priority: P2
created: "2026-11-29T00:58:54.120356570Z"
updated: "2026-11-29T02:22:56.957117912Z"
tags:
  - agent
  - backend
depends_on:
  - t8d.57
attempts: 1
---

## Summary
`read_note` returns the whole body and nothing about the note's frontmatter, so a huge note floods the context and the agent cannot see a note's tags or dates. Make reading bounded and richer, and give the agent the broken-link list the core already computes.

## Acceptance Criteria
- [ ] `read_note(slug?, offset?, limit?)`: `offset` is a 1-based body line, `limit` a line count. Without them the body is returned up to a default cap (2000 lines); the output has `total_lines` and `truncated`, and when truncated a notice saying how to read the rest
- [ ] `read_note` output also has `tags`, `favorite`, `icon`, `created`, `modified` (from `Cave::note_header`) and `headings` (the note's ATX/setext headings with their body line), so the model can jump to a section of a long note
- [ ] A staged note still returns the staged body with its notice; `offset`/`limit` apply to the staged body
- [ ] New read-only tool `list_broken_links`: the wiki-link targets that resolve to nothing, each with the notes that contain it (`Cave::list_broken_links`, extended in the core if it only returns targets)
- [ ] Catalogue, `enabled_tool_names`, `build_tool_call_info` and (for the status row) the tool phrase are updated; `list_broken_links` is available in Ask mode
- [ ] Tests: line windows at the edges (offset past the end, limit 0, CRLF notes), the metadata fields, headings inside code blocks are not listed, broken links with their sources
- [ ] Docs: `docs/content/wiki/agent-tools-and-rag.md`, `CLAUDE.md` (Tools)

## Implementation Notes
- `granit-core/src/agent/tools/reading.rs`; headings from the core's markdown pass (`Markdown::link_spans` already knows headings and code ranges), not a second parser.
- Line numbers are body lines (frontmatter excluded), the same numbering `search_lines` uses.

## Edge Cases
- `edit_note` works on text, not line numbers, so partial reads do not change how edits are made.
- A note with no frontmatter returns empty tags and no dates rather than an error.