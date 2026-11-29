---
id: 98d
title: "fix(editor): wiki-links and other inline markup in headings render as links"
status: open
priority: P2
created: "2026-11-29T15:11:20.466878806Z"
updated: "2026-11-29T15:11:20.466878806Z"
tags:
  - frontend
  - upstream
---

## Summary

In the editor, a heading such as `## [[Some note]]` shows its `[[`/`]]` brackets and is drawn in the heading colour, while the same link in a paragraph hides the brackets and is drawn in the link accent. Reported by the user while testing (2026-11-29). The broken-link dimming does work in headings (Granit diagnostics from `Markdown::link_spans`, `granit-app/src/note_view/links.rs`), so Granit finds the link; only the editor styling skips it.

## Cause (zorite-editor 0.11.8)

`src/markdown_syntax.rs`: `scan_line` (~575-641) returns after `apply_heading` (~604, and ~635 for a heading inside a list item) before `scan_inline` (~640). `apply_heading` (~544-571) hides the `#` marker and pushes one flat bold span over the rest of the line; its doc comment says the rest "is not scanned for inline constructs". So no inline markup in a heading is styled: wiki-links, `[text](url)`, `**bold**`, `` `code` ``, `#tag`, `==mark==`. Granit cannot work around it: `Diagnostic` is only a range with one global style, and `SyntaxStyle` has no hook for heading inlines.

## Fix (upstream)

In `apply_heading`, replace the flat push with the existing `scan_styled_body(text, marker_end, end, st, out, Style { bold: true, ..Default::default() }, 0, &mut next_id)` (the helper bold/italic bodies use), update the doc comment, add a test like `hidden_runs("## [[Note]]", …)` giving display text `Note` (template: `heading_nested_in_list_item`). Heading size comes from `line_scale`, unaffected. Then release zorite-editor 0.11.9 and bump Granit, or meanwhile a `[patch.crates-io]` fork pin.

## Acceptance Criteria

- [ ] `## [[Note]]` in the editor hides the brackets and draws the link in the accent (bold, heading size); a broken one is dimmed as now; a click opens it
- [ ] Other inline markup in headings is styled as in paragraphs
- [ ] Granit uses a zorite-editor release (or a fork pin, noted on `bvr`) with the fix; app tests pass

Upstream tracking: `bvr`.