---
id: eut
title: "Presentations: present a note as slides in the browser"
type: epic
status: done
priority: P2
created: "2026-12-01T17:03:34.455800057Z"
updated: "2026-12-01T18:22:05.073122918Z"
tags:
  - presentations
---

## Summary

Bring presentations back to the GPUI app (they went with the Tauri window, see `zem.t7`; this replaces the idea on record in `74m`). A note is presented in the system browser from a small local axum server inside the app: the server renders the slides with the core's existing slide splitting (`granit-core/src/markdown/presentation.rs`), serves the cave's CSS template and images, and pushes changes to the page over SSE so the slides follow the editor as it is typed in. On top of that the built-in base gets livelier: slide transitions, step-by-step lists, coloured boxes, layouts and a new designed built-in template (the old default templates are dropped).

## Design decisions (agreed with the user, 2026-12-01)

- **Delivery**: one lazily started server bound to `127.0.0.1:0`, alive until the app quits, in `granit-core` (no UI dependency). URLs carry an unguessable token and the server checks the `Host` header, so no other local process or web page can read notes.
- **Fullscreen** is the browser's: `f` in the page (needs a user gesture; no kiosk flags).
- **Live source** is the editor buffer, pushed debounced by the app, not the saved file.
- **No HTMX**: server-rendered slide fragments plus SSE and a small vanilla script that replaces only changed slides and keeps the current one. No third-party JavaScript is bundled.
- **Templates stay one CSS file per cave** on a richer built-in base (engine script + component CSS in a cascade `@layer`, so any template rule wins). No per-template HTML or JS.
- **No mermaid** on slides (notes have none either). Everything is standard Markdown: GitHub alerts are the coloured boxes, `{.class}` on a slide's first heading picks layouts and options.
- The existing DOM contract (module docs of `markdown/presentation.rs`) is kept as the base; compatibility with the old default templates is not a goal.

## Acceptance Criteria

- [ ] A note can be presented from the app: the browser opens its slides, which follow edits within a moment without losing the current slide
- [ ] A note's template can be chosen in the app among the built-in one and those in `.granit/presentations/`
- [ ] Transitions, step-by-step lists, alert boxes and layouts work with the built-in template and are documented for template authors
- [ ] `cargo tree -p granit-core -i gpui-pre` still finds nothing
- [ ] `CLAUDE.md` and a Presentations wiki page describe all of it
