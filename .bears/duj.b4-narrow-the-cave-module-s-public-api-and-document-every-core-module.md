---
id: duj.b4
title: Narrow the cave module's public API and document every core module
status: done
priority: P3
created: "2026-12-02T20:20:47.926537776Z"
updated: "2026-12-02T23:34:14.706608051Z"
tags:
  - backend
  - docs
depends_on:
  - duj.4n
  - duj.z5
  - duj.kx
  - duj.2j
  - duj.ub
attempts: 1
---

## Summary
The last core sweep, after the refactors: items that are `pub` but used only inside `cave/` and its neighbours, and the core files that still lack a `//!`. Check each with a grep across the workspace (including `granit-app`) first; leave what gained a caller, skip what an earlier task already removed.

## Acceptance Criteria
- [ ] Private or `pub(super)`:
  - `cave/mod.rs`: `scan_recursive`, `scan_templates`, `scan_flat_dir`, `check_containment`, `migrate_config` (if it still exists)
  - `cave/notes.rs`: `build_link_graph`, `collect_anchors`, `rebuild_link_indexes`
  - `cave/folders.rs`: `update_child_paths` (public, it lets any caller desync the notes index)
  - `cave/agent_docs.rs`: `scan_skills`, `read_skill_raw`, `read_task_raw`
  - `cave/presentations.rs`: `scan_presentations`
  - `cave/templates.rs`: `read_template_body`, the four `initial_*_for_new_note`
  - `cave/pending.rs`: `CONTEXT_LINES`; `cave/conversation.rs`: its three consts
  - `urls.rs`: `SCHEME`, `ROUTE_CAVE`, `base_url`, `route_url` (`cave_file_url`, `encode_path`, `encode_segment` stay)
  - `config.rs`: `rag_index_action` (the app imports only `RagIndexAction`)
- [ ] Every non-test `.rs` file in `granit-core/src/` has a `//!` that says how the module works. Lacking one at the time of the review: `cave/mod.rs`, `error.rs`, `folders.rs`, `helpers.rs`, `notes.rs`, `search.rs`, `tags.rs`, `templates.rs`, `todos.rs`; `markdown/mod.rs`, `builder.rs`, `frontmatter.rs`, `render.rs`; `state.rs`; and any agent file the earlier tasks left. `cave/mod.rs` states the invariants (slug identity, the indexes a mutation must keep in sync); `state.rs` states the lock order.
- [ ] The docs do not repeat `architecture/`: how the module works here, decisions and reasons there; link, do not copy.
- [ ] A check stays in the repo so this does not regress: a small test (or a line in the pre-commit hook, `.githooks/`) that fails when a tracked non-test `.rs` file lacks a leading `//!`.
- [ ] `cargo tree -p granit-core -i gpui-pre` still finds nothing; clippy and tests pass.
- [ ] Docs: none beyond the module docs, unless a narrowed item was named in `architecture/core.md`.