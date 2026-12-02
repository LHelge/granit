---
id: duj.q8
title: Remove the Tauri reader's HTML path and other API only tests call
status: done
priority: P2
created: "2026-12-02T20:17:13.683645014Z"
updated: "2026-12-02T21:36:42.159803205Z"
tags:
  - backend
depends_on:
  - duj.7w
attempts: 1
---

## Summary
Code kept from the Tauri app that nothing but tests reaches any more ("build what the task needs"). Each item below was checked by grep across the workspace; check again before deleting, and leave anything that has gained a caller.

## Acceptance Criteria
- [ ] `granit-core/src/markdown/render.rs`: `Markdown::render`, `render_html`, `render_with_links` (`:142,165,173`), with `render_core` (`:320`), `mermaid_blocks` (`:444`), `Lookup`, and their tests. The helpers the slide path and `render_for_export` use stay (`alert_open_html`, `sanitize_html_event_vec`, `rewrite_image_src`, `escape_html`). `RenderedDocument` in `granit-types` goes if it then has no user.
- [ ] `granit-core/src/markdown/presentation.rs`: `Markdown::slide_at` and `render_presentation` (`:262,271`), called only from tests; their tests go through `render_deck`; the free `slide_index` folds into `DeckBody::slide_at`.
- [ ] `granit-core/src/cave/templates.rs:158-221` `update_template` (one caller, a test), `cave/mod.rs:477` `list_anchors` (superseded by `anchor_notes`).
- [ ] `cave/agent_docs.rs:318-368` `update_skill` and `:524-571` `update_task`: the only caller (`agent/tools/skills.rs:243,246`) passes the same name twice, so the rename and rollback branches are unreachable. Reduce both to `(name, body, description)`.
- [ ] `granit-core/src/agent/mod.rs:88` `Agent::from_config`: only tests call it; make it `#[cfg(test)]` or pass `None` to `from_config_probed`.
- [ ] Error variants built nowhere: `CaveError::Window`, `CaveError::Clipboard` (`cave/error.rs:49,92`), `BackupError::OpenRestored` (`backup/mod.rs:56`), `AgentError::Task` (`agent/error.rs:27`).
- [ ] Failure-case coverage that existed only through the deleted functions (raw-HTML sanitizing, wiki-link resolution) is kept by tests on the paths that remain.
- [ ] Docs: `architecture/markdown.md` still says "the reader's `mermaid_blocks` is unchanged": rewrite that section for the paths that exist.

## Edge Cases
- Config fields only the Tauri app used are **kept** (CLAUDE.md): this task removes code, not config.
- The hand-written `Serialize` impls on `CaveError`, `BackupError` and the derive on `AgentError` look like Tauri leftovers too: remove one only after proving no `Serialize` bound needs it.