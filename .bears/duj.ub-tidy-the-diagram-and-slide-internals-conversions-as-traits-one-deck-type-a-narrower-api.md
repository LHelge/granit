---
id: duj.ub
title: "Tidy the diagram and slide internals: conversions as traits, one deck type, a narrower API"
status: done
priority: P3
created: "2026-12-02T20:19:03.270791948Z"
updated: "2026-12-02T22:15:24.072457089Z"
tags:
  - backend
depends_on:
  - duj.z5
attempts: 1
---

## Summary
Rule slips in `granit-core/src/markdown/mermaid.rs`, `mermaid/slides.rs`, `presentation.rs` and `present/`. No slide DOM, CSS custom property or URL changes: those are a contract with users' templates.

## Acceptance Criteria
- [ ] `mermaid.rs:174` `classify(err: RenderError) -> MermaidError` becomes `impl From<RenderError> for MermaidError`, so `render_svg` uses `?`.
- [ ] `mermaid/slides.rs:326,340,434`: `rewrite`/`rewrite_tag` return a private `thiserror` enum (`Malformed`, `Unsafe`) instead of `Result<String, &'static str>`, joined into `MermaidError`; `for_slide` and the repeated message literals (`:441,451`) go.
- [ ] `mermaid.rs:107,188,205`: `render_mermaid(source, &MermaidTheme)`, `renderer_for(theme)`, `site_config(theme)` become `MermaidTheme::render(&self, source)` with private helpers (two app call sites). `slides.rs:177` `marker(slot)` becomes `Slot::marker(self)`.
- [ ] `presentation.rs:419,450`: `Deck` owns `slides`, `chapter` and `diagrams` for the loop, built once, with `Deck::push(&mut self, events, end)` replacing the free `push_slide`.
- [ ] `render_slides` is private; `DeckBody`, its fields and `render_deck` are `pub(crate)`; `Slide` is no longer re-exported (`markdown/mod.rs:21`).
- [ ] `present/mod.rs:186` no longer calls `crate::markdown::forget_slide_time_outs()` before rendering: the deck API does the purge itself (a "new deck" entry point or an argument), and the function is `pub(super)`. Its misplaced doc paragraph (`slides.rs:231`, which belongs to `cached` at `:245`) moves.
- [ ] `present/mod.rs:91` `fallback_template()`, public and returning a bare tuple but used only inside `present/`, goes: use the private constants.
- [ ] `present/mod.rs:180-211`: `present` inserts through `entry()` under one lock after rendering and keeps an existing deck (two concurrent calls for one slug no longer drop the first deck's `watch::Sender`); `update`'s early check is dropped or documented as deliberate. `Shared::cave_root` (`:397`) goes through `with_shared_cave`, or its doc says why it does not.
- [ ] Visibility: `slides.rs:190,229` `CACHE_CAPACITY`, `SLIDE_DEADLINE` private; `frontmatter.rs:163` `key_end` `pub(super)`; `highlight.rs:30,64` `Token`, `class` private; `markdown/mod.rs:17-20` stops re-exporting `MAX_MERMAID_BYTES`, `MERMAID_DEADLINE`, `PASSAGE_WORDS` (`MERMAID_FONT`, `mermaid_svg_size` stay: the app uses them); `presentation.rs:185,188` `SLIDE_WIDTH`/`SLIDE_HEIGHT` are `#[cfg(test)] pub` yet linked from the module docs: plain private consts or reword the doc.
- [ ] `present/tests.rs` and the presentation tests pass unchanged except where an API they call was narrowed.
- [ ] Docs: `architecture/presentations.md`; the `//!` of each module touched.

## Judged fine, leave alone
`colours_to_css`, `hsl_to_rgb` (no owned type to convert), `frontmatter_yaml`, `MermaidError::Invalid(String)` (must be `Clone + PartialEq` for the cache), `site_config_with` (two real callers).