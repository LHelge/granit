---
id: 4mw.55
title: "Refined editor typography: headings, code blocks, alerts and links"
status: done
priority: P2
created: "2026-11-28T21:23:00.562713827Z"
updated: "2026-11-28T22:16:56.373228504Z"
tags:
  - editor
  - theme
depends_on:
  - 4mw.xz
attempts: 1
---

## Summary
Visual-design task (the orchestrator does this one). Tune the live-preview styling to the canvas within what `zorite-editor`'s `SyntaxStyle` and editor options allow: code on the `mantle` surface instead of the hover surface, inline code on `surface0`, links in the accent without underline, broken links as a dashed danger underline, softer markers, highlight as a 35 % yellow tint, alert colours per type, and a line height of about 1.65.

## Acceptance Criteria
- [ ] `markdown_style` maps: `code_bg` → panel surface, inline code distinguishable from blocks if the editor has separate keys (else documented), `link` → accent, `rule` → border, `marker` → muted at 50 %
- [ ] Heading sizes and line height are set if `zorite-editor` 0.11 exposes them; what it does not expose is listed in the task's commit body and filed as a note on Bears `bvr` (zorite-editor workarounds) rather than worked around
- [ ] Code-block token colours verified readable in all four flavours (a test asserts every `highlight.syntax` colour of each flavour has at least 3:1 contrast on that flavour's `mantle`)
- [ ] The `[[` completion popup uses the popover surface, 6 px row radius and the accent tint for the highlighted row
- [ ] No change to what is parsed or saved; `note_view/tests.rs` passes
- [ ] Docs: none unless `notes-and-markdown.md` describes colours

## Implementation Notes
- `note_view/style.rs` (`markdown_style`, `CodeHighlighter`), `note_view/links.rs` (popup rendering); read the `SyntaxStyle` and `EditorState` docs of `zorite-editor` 0.11.8 first to see what is configurable
- Runs in parallel with the note-header task: do not touch `header.rs` or the note view layout

## Edge Cases
- Latte: the yellow highlight tint and the alert tints must stay readable on the light base

## What zorite-editor 0.11.8 allows (checked in its source)
- Host-set: every `SyntaxStyle` colour (`marker`, `code`, `code_bg`, `link`, `tag`, `quote`, the five `alert_*`, `rule`, `mark_bg`, the `popover_*` set), `alert_icons` (SVG asset paths; `None` today), the `mono` font, code-block token colours (`set_code_highlighter`), and the body font family, size and text colour through the ambient text style
- `link` is also the editor's accent: checked task boxes, the selection tint, table handles and the drag-drop bar all derive from it
- `code_bg` is shared by inline code and fenced blocks: they cannot have different backgrounds
- Fixed in the crate: line height (`LINE_HEIGHT_RATIO` 1.45), heading scales (1.8 / 1.5 / 1.3 / 1.15 / 1.05), heading weight and colour, block radii and paddings, link underline, find-match colours, and the selection menu's `TEXT_COLORS` / `HIGHLIGHT_COLORS` swatches
- So: drop the 1.65 line height and custom heading sizes from this task; set `alert_icons`; anything else wanted from the fixed list is an upstream request, not a workaround
