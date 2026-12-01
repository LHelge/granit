---
id: eut.m5
title: "Presentation server in the core: slides over localhost with live reload"
status: done
priority: P1
created: "2026-12-01T17:03:50.792059884Z"
updated: "2026-12-01T17:20:55.550357010Z"
tags:
  - backend
attempts: 1
---

## Summary

A host-agnostic presentation server in `granit-core` (new module, e.g. `granit-core/src/present/`): an axum server on `127.0.0.1:0` that serves a note's presentation page, its slide fragments, an SSE stream of changes, the template CSS with its assets and the cave's images. Internal groundwork; the app wires it up in the next task.

## Acceptance Criteria

- [ ] `PresentationServer::start(shared cave, tokio handle)` binds `127.0.0.1:0` and serves until dropped; a host API to present a note (`present(slug) -> url`), push a new body for it (`update(slug, body)`), and close every deck (cave switch), all values returned, nothing announced
- [ ] Every route is under `/<token>/…` with a random token per server (at least 128 bits); a wrong token is 404, a `Host` header other than `127.0.0.1:<port>` / `localhost:<port>` is refused
- [ ] Routes: the page of a presented note; its slides as an HTML fragment (the `<section>`s, each with a `data-hash` of its rendered content and classes, plus the body's custom properties); an SSE stream that sends an event whenever the deck changed and one when the deck is closed; the template CSS and other files of `.granit/presentations/`; files under the cave root for images. No path escapes its root (`..`, absolute paths, symlinks out) and `.granit/` is served only through the presentations route
- [ ] The page links images and the template CSS as relative http URLs of these routes (`Markdown::with_image_base` and the `template_css_href` argument), not `granit://`
- [ ] The template is the note's `presentation` frontmatter field; without one, or when the named template is missing, a built-in default stylesheet embedded in the binary is used. CSS responses are `Cache-Control: no-store`, so a browser reload shows an edited template
- [ ] Page script (`markdown/presentation.js`): on a change event it fetches the fragment, replaces only the sections whose `data-hash` differs, adds and removes sections, updates the body's custom properties and keeps the current slide (clamped when slides were removed); when the deck is closed or the connection is lost for good it shows a small "presentation ended" notice. The Tauri window code and the mermaid loading are removed from the script and from `render_presentation`
- [ ] An `update` with an unchanged rendering sends no event
- [ ] Tests: token and Host checks, path traversal, fragment hashes stable for unchanged slides, an SSE client receiving a change after `update`, template fallback
- [ ] `cargo tree -p granit-core -i gpui-pre` finds nothing
- [ ] Docs: `CLAUDE.md` (workspace layout, Markdown > Presentations, the `granit://` paragraph)

## Implementation Notes

- Read `granit-core/src/markdown/presentation.rs` (module docs are the DOM contract, keep it), `presentation.js`, `presentation.css`, `granit-core/src/cave/presentations.rs`, `granit-core/src/urls.rs` (the `granit://` builders; drop what nothing uses any more, including `MERMAID_ASSET`).
- axum 0.8 is already used by `backend/`; add it to `granit-core` with only the features needed (`http1`, `tokio`). SSE via `axum::response::sse`. Deck state per slug in a `tokio::sync::watch`.
- Errors: a `thiserror` enum for the module, no `anyhow`.
- Render through `CoreState::with_shared_cave` only for the short read of the template name and paths; never hold the cave lock across an await.
- Fenced `mermaid` blocks render as ordinary code blocks on slides.

## Edge Cases

- A note renamed or deleted while presented: the deck closes (the host calls close or `update` under the new slug; keep it simple and close).
- Several browser tabs on one deck all follow it.
- A slug with spaces or non-ASCII in the URL (percent-encoding).
