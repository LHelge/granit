---
id: duj.z5
title: Make the markdown text queries methods on Markdown
status: done
priority: P2
created: "2026-12-02T20:17:51.910983128Z"
updated: "2026-12-02T22:00:23.503306881Z"
tags:
  - backend
  - editor
depends_on:
  - duj.q8
  - duj.z6
attempts: 1
---

## Summary
A dozen functions are namespaced on `Markdown` but take the text the type exists to own: `link_spans(text)`, `tag_query(text, spans, cursor)`, `headings(text)`, `preformatted_lines(text)`, `fenced_block_starts(text, lang)`, `link_destinations(text, scheme)` (`markdown/links.rs:202-406`), `strip(md)`, `rename_wiki_links(text, …)` (`render.rs:13,248`), `passages(body)` (`passages.rs:80`), `stream_spans(text)`, `closing_fence(text)` (`stream.rs:51,64`), `merge_tags(frontmatter, body)` (`frontmatter.rs:51`). The type's own methods call them as `Markdown::link_spans(self.body())`. `Markdown::body_only` already exists for "this text is a body".

## Acceptance Criteria
- [ ] They are `&self` methods over `self.body()`, called as `Markdown::body_only(text).link_spans()`; `tag_query` becomes `LinkSpans::tag_query(&self, text, cursor)` since it needs spans of that same text.
- [ ] `Markdown::rebuild(existing_raw, new_body, …)` (`builder.rs:77`), which does `Markdown::new(existing_raw)` inside, and the free `splice_frontmatter_scalar(raw, key, value)` (`:156`) become `&self` methods (`Markdown::new(raw).rebuild(new_body, …)`, `.splice_scalar(key, value)`).
- [ ] Every caller in `granit-core` and `granit-app` follows; no behaviour changes; no body is parsed more often than before on the editor's per-keystroke paths (`note_view/links.rs`, `chat/transcript.rs`).
- [ ] `Markdown::word_count` (`render.rs:32`), called only by `stats()`, is private.
- [ ] A function that stays free or associated gets a doc line with the reason.
- [ ] Docs: `architecture/markdown.md` names the entry points in their new form; so does the "One parser" bullet in `.claude/rules/granit-core.md` if its wording (`Markdown::link_spans`) needs it.

## Implementation Notes
- Mechanical but wide (many app call sites): do it in one pass and let the compiler find them.
- If constructing `Markdown::body_only` per call costs an allocation, make it borrow.