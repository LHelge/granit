---
id: eut.wb
title: Coloured boxes and slide layouts in presentations
status: done
priority: P2
created: "2026-12-01T17:04:41.040419676Z"
updated: "2026-12-01T17:53:33.404057812Z"
tags:
  - backend
  - theme
depends_on:
  - eut.dw
attempts: 1
---

## Summary

A built-in component layer for slides, in standard Markdown: GitHub alerts (`> [!NOTE]` …) become coloured boxes, and a small vocabulary of layout classes on a slide's first heading arranges its content. The layer ships structure and sensible defaults driven by custom properties; templates only set colours, or override freely.

## Acceptance Criteria

- [ ] Alerts render on slides with the same markup as the note renderer (`alert_open_html` in `markdown/render.rs`), one class per type; the base layer draws them as boxes with a title row, coloured through custom properties (`--box-note`, `--box-tip`, `--box-important`, `--box-warning`, `--box-caution`, each with a default)
- [ ] Layout classes, each working with every template that does not override it: `title` (centred title slide), `section` (chapter divider), `center` (content centred both ways), `split` (heading across the slide, text left, the slide's images or else its last block right), `quote` (one large blockquote with its attribution), `image` (the first image fills the slide, text over it)
- [ ] The whole layer is in `@layer granit-components`, declared after `granit-base`, so a template's unlayered rules always win
- [ ] A shared set of colour and type custom properties (`--slide-bg`, `--slide-fg`, `--accent`, `--muted`, `--font-body`, `--font-heading`, `--font-code`) that the layer uses with defaults, so a template can be twenty lines of variables
- [ ] Core tests for the rendered markup and classes
- [ ] Docs: the Presentations wiki page (boxes, the layout table with a Markdown example each, the custom properties), module docs, `CLAUDE.md`

## Implementation Notes

- Files: `granit-core/src/markdown/presentation.rs` (`render_slide`), `presentation.css` or a second embedded stylesheet beside it.
- `split` in pure CSS: grid with the heading spanning, `:has(img)` to send image paragraphs to the second column.
- Visual defaults here are structural (spacing, radius, title row); the designed looks come with the templates task.

## Edge Cases

- An alert inside a `{.steps}` list item reveals with it.
- A `split` slide with no image and one block stays single-column.
- Several classes on one heading combine (`{.split .steps}`).
