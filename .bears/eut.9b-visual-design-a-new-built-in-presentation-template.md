---
id: eut.9b
title: "Visual design: a new built-in presentation template"
status: done
priority: P2
created: "2026-12-01T17:05:04.714028411Z"
updated: "2026-12-01T18:01:17.858230620Z"
tags:
  - theme
depends_on:
  - eut.wb
  - eut.aa
attempts: 1
---

## Summary

Visual design work (done by the orchestrator, not handed to an implementer agent): one new, designed presentation template that uses the transitions, steps, boxes and layouts. It is designed with Claude Design first (the user's decision, 2026-12-01), then implemented as CSS. It is built into the binary, so it is available in every cave without seeding and improves with the app; a cave customizes it by importing it and overriding. The old `default-dark` / `default-light` templates are removed: the user does not like them and does not need them kept.

## Acceptance Criteria

- [ ] The look is designed with Claude Design (a design artifact showing the title, section, content, split, quote, image, code and alert-box slides) and shown to the user; the CSS template is built from it
- [ ] One built-in template styling every layout class, the five alert boxes, code blocks, tables, lists and a slide number/progress indicator, with a chosen slide transition and step animation; it follows the browser's light/dark preference or offers both through one custom property, whichever the design settles on
- [ ] The built-in is served by the presentation server under a `builtin/` route and listed by the template picker beside the cave's templates; a cave template of the same name wins; it is the "Default" of a note without the field
- [ ] A cave template can start with `@import url("builtin/<name>.css");` and override variables; documented with a complete example of about twenty lines
- [ ] Only system and generic font stacks (no bundled or downloaded fonts); body text meets 4.5:1 on the slide background
- [ ] `default-dark.css` and `default-light.css` are removed from the core (`cave/presentations/`, `DEFAULT_DARK_CSS`, `DEFAULT_LIGHT_CSS`) together with the open-cave flow's seeding (`seed_presentation_defaults`, `ensure_presentation_defaults`) and their tests; copies already in a cave are ordinary cave templates and are not deleted
- [ ] A demo deck in the docs (a Markdown note showing every layout, box and step) that doubles as the manual test
- [ ] Docs: the Presentations wiki page (the template with screenshots, customizing), `CLAUDE.md` (cave model > presentation templates, open-cave flow)

## Implementation Notes

- Files: `granit-core/src/cave/presentations.rs` and `presentations/`, `granit-core/src/open.rs`, the server's routes, the picker from `eut.aa`, the agent prompt's `presentations` list (`agent/prompt.rs`) so the agent can name the built-in.
- Adding further built-ins later must be a new CSS file and one table entry.

## Edge Cases

- A note naming `default-dark` in a cave without that file: falls back to the built-in, as for any missing template.
