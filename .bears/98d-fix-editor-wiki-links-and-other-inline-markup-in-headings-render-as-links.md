---
id: 98d
title: "fix(editor): wiki-links and other inline markup in headings render as links"
status: in_progress
priority: P2
created: "2026-11-29T15:11:20.466878806Z"
updated: "2026-11-29T17:36:53.366015458Z"
tags:
  - frontend
  - upstream
attempts: 1
---

## Summary

In the editor, a heading such as `## [[Some note]]` shows its `[[`/`]]` brackets and is drawn in the heading colour, while the same link in a paragraph hides the brackets and is drawn in the link accent. Reported by the user while testing (2026-11-29). The broken-link dimming does work in headings (Granit diagnostics from `Markdown::link_spans`, `granit-app/src/note_view/links.rs`), so Granit finds the link; only the editor styling skips it.

## Cause (zorite-editor 0.11.8)

`src/markdown_syntax.rs`: `scan_line` (~575-641) returns after `apply_heading` (~604, and ~635 for a heading inside a list item) before `scan_inline` (~640). `apply_heading` (~544-571) hides the `#` marker and pushes one flat bold span over the rest of the line; its doc comment says the rest "is not scanned for inline constructs". So no inline markup in a heading is styled: wiki-links, `[text](url)`, `**bold**`, `` `code` ``, `#tag`, `==mark==`. Granit cannot work around it: `Diagnostic` is only a range with one global style, and `SyntaxStyle` has no hook for heading inlines.

## Fix (upstream)

In `apply_heading`, replace the flat push with the existing `scan_styled_body(text, marker_end, end, st, out, Style { bold: true, ..Default::default() }, 0, &mut next_id)` (the helper bold/italic bodies use), update the doc comment, add a test like `hidden_runs("## [[Note]]", …)` giving display text `Note` (template: `heading_nested_in_list_item`). Heading size comes from `line_scale`, unaffected. Then release zorite-editor 0.11.9 and bump Granit, or meanwhile a `[patch.crates-io]` fork pin.

## Progress (2026-11-29)

- Fork `~/dev/zorite-editor`, branch `fix/heading-inline`, stacked on `feat/hover-style` (← `feat/diagnostic-style` ← upstream `main` 0.11.8). Uncommitted, waiting for the user's review.
- `apply_heading` now runs `scan_styled_body` over the heading body with bold as the base style. A trailing attribute block (`{#id}`, `{.cls}`; new helper `heading_attributes_start`, pulldown-cmark's rule) is left out of the scan and stays plain bold, otherwise Granit's `# Volvo {#volvo}` anchors would draw `#volvo` in the tag colour.
- Test `heading_body_is_scanned_for_inline_markup`. `cargo test` (81) and `cargo clippy --all-targets -D warnings` pass.
- Found, not changed: the editor shows an aliased `[[Note|label]]` as `Note|label` in paragraphs and headings alike (the alias is not hidden). A separate upstream issue if wanted.
- Click-to-open in headings already worked (`zorite_markdown::syntax::link_at` is not heading-aware).
- Reviewed and committed as `4029133`, pushed to the fork. Granit's `[patch.crates-io]` pin moved to it (Cargo.lock: only the zorite-editor source line), noted on `bvr`; `cargo test -p granit-app` passes (385).
- Next: open the upstream PR (stacked on #8 and #9), try `## [[Note]]` in the running app.

## Acceptance Criteria

- [ ] `## [[Note]]` in the editor hides the brackets and draws the link in the accent (bold, heading size); a broken one is dimmed as now; a click opens it
- [ ] Other inline markup in headings is styled as in paragraphs
- [ ] Granit uses a zorite-editor release (or a fork pin, noted on `bvr`) with the fix; app tests pass

Upstream tracking: `bvr`.