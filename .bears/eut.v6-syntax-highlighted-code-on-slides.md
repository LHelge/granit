---
id: eut.v6
title: Syntax-highlighted code on slides
status: done
priority: P3
created: "2026-12-01T17:05:04.734594805Z"
updated: "2026-12-01T18:12:14.162976525Z"
tags:
  - backend
depends_on:
  - eut.wb
  - eut.9b
attempts: 1
---

## Summary

Fenced code blocks on slides are highlighted on the server, in Rust, as spans with classes, so a template colours them and no JavaScript highlighter is bundled. The editor already highlights code in notes; slides should not look plainer than the note.

## Acceptance Criteria

- [ ] A fenced block with a known language renders as `<pre><code class="language-x">` with token spans carrying stable, documented class names; an unknown or missing language renders as plain escaped code
- [ ] The base component layer maps the token classes to custom properties (`--code-keyword`, `--code-string`, `--code-comment`, …) with defaults; a template overrides the properties
- [ ] Each built-in template (`eut.9b`) sets the token properties to fit its palette
- [ ] Only slides are affected: `render_note` and the clipboard export are unchanged
- [ ] The slide's `data-hash` covers the highlighted output; highlighting a deck of 50 code slides adds no noticeable delay to a live reload (measure and state it in the commit)
- [ ] Tests for a highlighted block, an unknown language and HTML escaping inside tokens
- [ ] Docs: the Presentations wiki page (the token properties), `CLAUDE.md`

## Implementation Notes

- Pick the dependency by size and maintenance: `syntect` with class-based output (`ClassedHTMLGenerator`, default syntaxes, pure-Rust regex feature) is the obvious candidate; compare its effect on binary size and build time before committing to it and say what was measured.
- File: `granit-core/src/markdown/presentation.rs` (`render_slide`).

## Edge Cases

- A fenced `mermaid` block stays a plain code block.
- Very long lines are clipped by the slide as before.
