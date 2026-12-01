---
id: 4na.2t
title: "Spike: can a pure-Rust renderer draw our mermaid diagrams?"
status: open
priority: P1
created: "2026-12-01T18:28:40.039649464Z"
updated: "2026-12-01T18:28:40.039649464Z"
tags:
  - manual
  - editor
---

## Summary

A timeboxed investigation (half a day), run in a session with the user rather than handed to an implementer (hence `manual`): find out whether a pure-Rust Mermaid-to-SVG crate is good enough to bring diagrams back to notes and to slides. It ends with a written recommendation in this task and a go or no-go for the two mermaid tasks, not with a feature.

## Acceptance Criteria

- [ ] Candidates compared: `mermaid-rs-renderer`, `merman`, `flowmaid`, and any other found (crates.io names as of 2026-12-01; none has been tried). For each: licence, maintenance, dependency weight, whether it needs anything but Rust
- [ ] A fixed sample set rendered by each: flowchart (with subgraphs and long labels), sequence, class, state, ER, gantt, and the mermaid blocks that exist in the user's own cave. Results recorded per diagram: renders correctly, renders badly, fails
- [ ] Measured: time per diagram, added release binary size, and whether the SVG rasterizes through GPUI's `SvgRenderer` (as `note_view/images.rs` does for `.svg` files; it has no system-font text unless fonts are provided, so check that labels show)
- [ ] Theming answered: can colours and fonts be set so a diagram fits the app's four flavours and a slide template's custom properties (CSS variables in the SVG, a theme struct, or post-processing)
- [ ] Error behaviour answered: an invalid diagram gives an error to show, never a panic or a hang (run each crate on malformed input and a very large diagram)
- [ ] The outcome written into this task's body: the chosen crate and version or "no-go" with the reason; the mermaid tasks (`mermaid in notes`, `mermaid on slides`) updated to match or cancelled
- [ ] Throwaway code is not committed; only this task file changes

## Implementation Notes

- The editor hook: `EditorState::set_block_mermaid_provider(Fn(&str) -> Option<(Arc<RenderImage>, f32, f32)>)` and `zorite_editor::mermaid_sources(content)` to pre-render (zorite-editor 0.11.8 `lib.rs`); the host renders and caches off-thread, like `ImageCache`.
- The reader already recognizes the blocks (`mermaid_blocks` in `granit-core/src/markdown/render.rs`); slides currently show them as plain code (`markdown/presentation.rs`).
- Fallback worth a note if every crate fails: none (no mermaid.js; the Tauri app's bundle is gone on purpose).
