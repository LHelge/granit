---
id: eut.dw
title: Slide transitions and step-by-step lists in presentations
status: done
priority: P2
created: "2026-12-01T17:04:29.323359959Z"
updated: "2026-12-01T17:43:58.325543724Z"
tags:
  - backend
  - theme
depends_on:
  - eut.29
attempts: 1
---

## Summary

The presentation engine (the built-in page script and base stylesheet) gets motion: animated slide changes that a template chooses in CSS, and lists that appear one item per keypress. Both are opt-in per template or slide, so existing templates look as before.

## Acceptance Criteria

- [ ] Slide changes run inside `document.startViewTransition` where the browser has it (instant switch elsewhere and under `prefers-reduced-motion`); `<html>` carries `data-direction="forward|back"` during the change
- [ ] A template chooses the transition with one custom property on `:root` or a slide, `--transition: none | fade | slide | zoom` (default `none`); the base stylesheet implements the three with `::view-transition-old/new(root)` keyframes, direction-aware for `slide`, with `--transition-duration` (default about 400 ms). The engine reads the property and sets it as an attribute the base CSS selects on
- [ ] A template may give elements a `view-transition-name` (documented example: the slide heading) so they morph between slides; the engine does nothing to prevent it
- [ ] `{.steps}` on a slide's first heading: its top-level list items start hidden and each forward key reveals the next before the slide advances; going back hides them again and entering a slide backwards shows it complete. The engine only sets classes (`step`, `step-shown`, `step-current`); the base CSS gives a default fade/rise that a template can override
- [ ] A live reload keeps the step position of the current slide where the list still has that many items, and never replays a transition for an unchanged slide
- [ ] `steps` joins the documented class vocabulary; `slide` and `active` stay reserved
- [ ] Core tests for the rendered classes; the script's behaviour is described in the module docs and checked by hand in a browser (say so in the commit, with the browsers tried)
- [ ] Docs: the Presentations wiki page (choosing a transition, `{.steps}`, the morph example), module docs of `markdown/presentation.rs`, `CLAUDE.md`

## Implementation Notes

- Files: `granit-core/src/markdown/presentation.js`, `presentation.css`, `presentation.rs`.
- Put the base stylesheet's new visual defaults in `@layer granit-base` so unlayered template rules always win; mechanics that must not be overridden (hidden inactive slides) keep their `!important`.
- No third-party JavaScript.

## Edge Cases

- A `{.steps}` slide without a list behaves like a plain slide.
- Nested lists reveal with their parent item.
- Rapid key presses during a transition must not skip or lose a slide (`transition.skipTransition()` on the running one).
