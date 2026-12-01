---
id: 4na.54
title: Mermaid diagrams in notes
status: done
priority: P2
created: "2026-12-01T18:28:49.224719741Z"
updated: "2026-12-01T23:53:42.140466002Z"
tags:
  - backend
  - editor
depends_on:
  - 4na.2t
  - 4na.dg
attempts: 1
---

## Summary

A fenced `mermaid` block in a note is drawn as its diagram while the caret is elsewhere, and as its source while it is edited. Stands on the spike (`4na.2t`): the renderer named there; cancelled if the spike says no-go.

## Acceptance Criteria

- [ ] Core: one function from mermaid source to SVG (`granit-core/src/markdown/`, with a `thiserror` error for an invalid diagram), themed by a small colour/font struct; no UI dependency (`cargo tree -p granit-core -i gpui-pre` finds nothing)
- [ ] App: the note view installs `set_block_mermaid_provider`; diagrams are rendered and rasterized on the background executor and cached by (source, theme), pre-rendered from `zorite_editor::mermaid_sources` on load and on edits, like `ImageCache`; the provider only reads the cache
- [ ] Diagram colours follow the app's theme and re-render on a theme change
- [ ] An invalid diagram stays shown as its source (and never panics or blocks typing); a diagram over a size limit stays source
- [ ] Notes, templates, skills and tasks alike
- [ ] Tests: core rendering of a flowchart and an invalid source; a `#[gpui::test]` that a note with a mermaid block gets its diagram into the cache
- [ ] Docs: `docs/content/wiki/notes-and-markdown.md`, `CLAUDE.md` (Markdown, note view); the settings' "not offered" note about Mermaid settings stays true or is updated

## Implementation Notes

- **Spike outcome (`4na.2t`, read its "Outcome" section first)**: `merman` 0.11.0, `default-features = false` with `svg`, `layout-cytoscape` and the `diagram-*` features wanted. Site config through `MermaidEngine::with_site_config`: `"htmlLabels": false` (also under `flowchart`, `class`, `state`), since GPUI's resvg does not draw `foreignObject`; `"theme": "base"` with `themeVariables` as concrete colours from the app's theme. Give every render an `OperationControl::with_deadline` and `RenderResourcePolicy::interactive()`; merman's own limits refuse huge diagrams with an error. Fallback crate if merman fails in the app: `mermaid-svg` 0.8.0.
- Measure and state in the commit: the size merman adds to the release binary, and that a diagram rasterizes through GPUI's `SvgRenderer` with its labels (the spike used resvg directly).
- Document what was seen not to theme (gantt weekend bands, pie shades) and any diagram type left out by features.
- `Cargo.toml` / `Cargo.lock` change: a shared seam.

## Edge Cases

- A block being typed (incomplete source) re-renders at most once per edit pause.
- The clipboard export and `render_note` are unchanged unless trivially sharing the SVG.
