---
id: p4x.nc
title: "feat(tags): #tags in a note's text count as its tags"
status: done
priority: P1
created: "2026-11-29T10:12:06.789170345Z"
updated: "2026-11-29T10:29:04.007363449Z"
tags:
  - backend
  - agent
  - docs
attempts: 1
---

## Summary

The core finds `#tags` in a note's body and counts them as the note's tags together with the frontmatter `tags:` list, so the Tags panel, the agent's tag tools and `list_notes(tag)` see a tag written in the text. The rule for what is a tag is decided once, in the same pulldown-cmark pass as wiki-links, so the editor, the reader and the index agree.

## Acceptance Criteria

- [ ] `Markdown::link_spans` (granit-core/src/markdown/links.rs) also returns the body's inline tags: `LinkSpans::tags: Vec<TagSpan { range, name }>`, `range` covering the `#` and the name, `name` without the `#`
- [ ] A tag is a `#` not preceded by a word character (ASCII alphanumeric or `_`), followed by one or more tag characters (ASCII alphanumeric, `_`, `-`, `/`): the same rule zorite-editor colours by (`zorite_markdown::syntax::is_tag_char` / `is_word_char`), so every coloured `#word` is indexed and nothing else is
- [ ] No tag inside fenced, indented or inline code, raw HTML, a wiki-link (`[[a#b]]`, `[[x|#y]]`), a Markdown link's destination, an autolink or a bare `http(s)://` URL (`https://x.se/#frag`)
- [ ] A heading's `# ` is never a tag (it is followed by a space); `#tag` at a line start is one
- [ ] `Markdown::all_tags()` (or similar): the frontmatter tags plus the inline ones, normalized with `cave::normalize_tag` and without duplicates, in first-seen order (frontmatter first)
- [ ] `Cave::list_tags`, `Cave::tag_counts` and `Cave::find_notes`' tag filter use it; `list_notes` and `read_note` output `tags` list all of a note's tags
- [ ] The note header, `edit_note_header`, templates' tags and the agent's `create_note` / `update_note` `tags` argument still read and write only the frontmatter list (a `#tag` in the text cannot be removed from a pill); the tool descriptions say so
- [ ] Tests: span extraction (each exclusion above, line start, `#a/b-c_d`, non-ASCII stops the name), `tag_counts` / `find_notes` / `list_tags` with a body-only tag and a tag in both places counted once
- [ ] Docs: `docs/content/wiki/notes-and-markdown.md` (tags: frontmatter and inline), `explorer.md` (the Tags tab lists both), `agent-tools-and-rag.md`; `CLAUDE.md` Markdown and AI agent sections

## Implementation Notes

- `Markdown::link_spans` already walks the body once with the renderer's options and records code ranges; add the tags in that pass from `Event::Text` outside links (track `Start(Tag::Link)` / `End`), and drop any inside `code` or wiki-link ranges.
- All readers today call `Markdown::tags()` (frontmatter only): granit-core/src/cave/tags.rs, listing.rs:116, header.rs, templates.rs:341. Only the listing/indexing ones switch; `tags()` keeps meaning the frontmatter list.
- `list_tags` keys are raw today while `tag_counts` normalizes: with inline tags both go through `normalize_tag`.
- Agent: `agent/tools/navigation.rs` (`list_notes`, `list_tags`), `tools/reading.rs` (`read_note`), `tools/writing.rs` descriptions.

## Edge Cases

- `#123` is a tag under the editor's rule; keep the rule identical to the editor's unless the user decides otherwise.
- A note's tag in both frontmatter and text counts once.
- Existing caves: no file changes; tags appear on the next scan.
