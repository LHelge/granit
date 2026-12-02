---
id: duj.7w
title: Read a code fence's language in one place
status: done
priority: P2
created: "2026-12-02T20:16:06.133491958Z"
updated: "2026-12-02T20:39:57.272865007Z"
tags:
  - backend
  - editor
attempts: 1
---

## Summary
Three places read the language of a fenced block and disagree: `markdown/presentation.rs:690` uses `info.split(' ').next()`, `markdown/render.rs:451` and `markdown/links.rs:395` use `split_whitespace()`. With a tab after the language (` ```mermaid\ttitle `) the editor finds a mermaid block the slide renderer does not. Fix it with the other small "one parser" slips in `markdown/`.

## Acceptance Criteria
- [ ] One `pub(super) fn info_language(info: &str) -> &str` (or a method) is used by all three; a test covers a tab and trailing words after the language for the slide renderer and `fenced_block_starts`.
- [ ] `base_options()` + `insert(Options::ENABLE_WIKILINKS)` written out at `render.rs:14,33,117,183` and `presentation.rs:223` is replaced by `links::link_options()` (`links.rs:191`), which is that function.
- [ ] `render.rs:279` `rewrite_wiki_span` is deleted: the replacement is built from `WikiLinkSpan::label`, which `link_spans` already derives.
- [ ] The disabled-checkbox HTML and the `Tag::Image` source-rewriting arm copied between `render.rs:385,407` and `presentation.rs:647,656` are shared helpers in `render.rs` (skip the copies that the "remove the Tauri reader's HTML path" task deletes if it has landed).
- [ ] Docs: `architecture/markdown.md` where it lists the single parser's entry points.