---
id: 4na.2t
title: "Spike: can a pure-Rust renderer draw our mermaid diagrams?"
status: done
priority: P1
created: "2026-12-01T18:28:40.039649464Z"
updated: "2026-12-01T23:37:17.965610814Z"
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

## Outcome (2026-12-02): go, with `merman` 0.11.0

**Recommendation: go.** Use `merman` 0.11.0 (MIT OR Apache-2.0, needs Rust 1.95). Fallback if it turns out badly in the app: `mermaid-svg` 0.8.0 (MIT). The user's rule (2026-12-02): if merman is better, the added binary size is fine.

### Candidates

Rasterized with resvg 0.45 and the system fonts, which is what GPUI 0.3.12's `SvgRenderer` does (it loads the system font database, so `<text>` labels show; `foreignObject` is not drawn). Not run through GPUI itself.

| Crate | Licence | Deps | Stripped test binary | 8 basic samples | Verdict |
|---|---|---|---|---|---|
| `merman` 0.11.0 | MIT OR Apache-2.0 | 156 (147 slimmed) | 30.7 MB (20.7 MB slimmed) | 8 correct with SVG text labels | chosen |
| `mermaid-svg` 0.8.0 | MIT | 10 | 3.4 MB | 8 correct | fallback |
| `mermaid-rs-renderer` 0.3.1 | MIT | 40 | 5.6 MB | about 5: class fails on `<<lazy>>`, messy flowchart and state layouts | out; 34 s on a 1,500-node flowchart; last release 2026-07 |
| `ferrigura` 0.11.0 | MIT | 106 | 14.0 MB | 1: styles through embedded CSS resvg does not apply, shapes come out black | out |
| `mermaid-little` 11.14.0-6 | MIT | 66 | – | labels in `foreignObject`, no switch; flowchart SVG does not parse in resvg; hangs on the large diagram | out |
| `mermaid-render` 0.10.0 | MIT | 17 | – | 0: its SVG does not parse in resvg; "ok" for garbage; hangs on the large diagram | out |
| `flowmaid` 0.40.2 | GPL-3.0-or-later | 2 | – | 7 (no gantt) | out on licence (Granit is MIT OR Apache-2.0) |

Samples: flowchart (nested subgraphs, long labels, `<` and `&` in a label), sequence, class, state, ER, gantt, pie, mindmap; four malformed inputs (broken flowchart, garbage, empty, broken sequence); a 1,500-node flowchart. The user's own diagrams are on another computer and were not tried.

### Why merman over mermaid-svg

On ten harder diagrams (styled LR flowchart, sequence with `box`/`par`/`critical`/`rect`, class with generics and a namespace, state with choice/fork/join/concurrency and `direction LR`, gitGraph, timeline, journey, quadrant, xychart, flowchart with a Markdown string and `@{ shape }`):

- merman drew all ten; its layouts follow Mermaid's (it is a parity port).
- mermaid-svg drew nine with defects: a multi-line Markdown-string label is a parse error for the whole diagram, the state diagram ignores `direction LR`, gitGraph branch labels are clipped at the left edge.
- merman is built for embedding: host-owned config (`MermaidEngine::with_site_config`), `OperationControl::with_deadline` and `cancel()`, `RenderResourcePolicy::interactive()`, built-in limits (the 1,500-node flowchart is refused in 2 ms with "edge limit exceeded").

mermaid-svg's strengths, should the fallback be needed: under 1 ms per diagram, 10 dependencies, a `Theme` struct whose strings are written verbatim (so `var(--slide-fg)` goes straight into the SVG; gantt and a few details keep built-in colours).

### Measured (merman, release, this machine)

- Per diagram: 1–10 ms with a themed site config and a deadline (0.1–4 ms with defaults). Rasterizing with resvg: 5–35 ms per diagram.
- Malformed input: an error with the diagram type and reason ("Diagram parse error (flowchart-v2): Unterminated node label (missing `]`)", "No Mermaid diagram type detected"), no panic, no hang.
- Size: standalone test binaries only (above). **Not measured: the size added to Granit's release binary**; measure it in `4na.54` and state it in the commit.
- Maintenance: first published 2026-02-23, 32 versions, last 2026-11-21, about 390k downloads.

### How to use it (what the two feature tasks need)

- Features: `default-features = false`, then `svg`, **`layout-cytoscape` (without it the mindmap is drawn as a plain tree with black edges)** and the `diagram-*` features wanted. `layout-elk` only if ELK layouts are wanted. Dropping the layouts and rarer diagrams took the test binary from 30.7 to 20.7 MB.
- API: `Renderer::new().with_presentation_engine(MermaidEngine::new().with_site_config(SourcePresentationConfig::from_value(json)))`, then `renderer.render(RenderRequest::svg(source, OperationControl::new().with_deadline(..), SvgRequest { .. }))` → `RenderOutput::Svg(Some(svg))`, `svg.svg()`. `RenderOutput::Svg(None)` / "No Mermaid diagram type detected" for a source that is no diagram.
- **Labels must be SVG text**: by default merman writes labels as HTML in `foreignObject` (flowchart, class, state, ER, mindmap), which resvg and so GPUI do not draw. Set `"htmlLabels": false` plus `"flowchart"/"class"/"state": {"htmlLabels": false}` in the site config: all labels are then `<text>` and fit their boxes. The `SvgPipeline::resvg_safe()` pipeline alone also removes `foreignObject` but clipped labels at both ends in class, ER and state diagrams ("oreState"); do not rely on it alone. The journey diagram kept 6 `foreignObject`s with `htmlLabels` off: check it.
- No `<script>` in any output. With `htmlLabels` off there is no `foreignObject` (journey excepted), which is also what the slides task's "safe to inline" bullet asks.
- Theming: Mermaid's own `"theme": "base"` with `themeVariables` (`darkMode`, `background`, `primaryColor`, `primaryTextColor`, `primaryBorderColor`, `lineColor`, `secondaryColor`, `tertiaryColor`, `textColor`, `mainBkg`, `noteBkgColor`, `noteTextColor`, …) as concrete colours: a Catppuccin Mocha set recoloured all eight samples. Gaps seen: the gantt's excluded-weekend bands and done-task bars stayed light, pie slices are derived shades. There is also a typed theme API (`merman::diagram_theme`, `ThemeDesignV1`), not tried.
- **Open for the slides task**: whether `themeVariables` take `var(--…)` strings was not tried, and Mermaid derives shades from them, so probably not. The fallback in the task stands: render with fixed marker colours and post-process them into `var(--…)` once. merman's SVG carries its colours in a `<style>` block scoped by the diagram id (`SvgRenderOptions::diagram_id`), which a slide can also override with CSS.
- Fonts: text is measured by merman's own tables; `fontFamily` and `themeVariables.fontSize` are config. With the default font the labels fit; a custom `fontFamily` was not checked with `htmlLabels` off.

### Not done in the spike

- The user's own mermaid blocks (on another computer).
- Rendering through GPUI's `SvgRenderer` itself, and the size added to Granit's release binary.
- The throwaway code was not committed.
