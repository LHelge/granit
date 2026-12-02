---
id: duj.hu
title: Run the agent's cave tools off the async runtime and register them from one list
status: done
priority: P2
created: "2026-12-02T20:19:57.831650500Z"
updated: "2026-12-02T22:24:33.057502897Z"
tags:
  - agent
  - backend
depends_on:
  - duj.bw
  - duj.4n
attempts: 1
---

## Summary
Every cave tool runs `with_shared_cave` synchronously inside `async fn call`, including full-cave scans and file-tree walks: `tools/navigation.rs:355` (`search_content_bounded` reads every note), `:275` (`list_folders`), `tools/organization.rs` `DeleteFolderTool::call`, and `approval.rs:389` (`check_delete` → `Cave::folder_contents` inside the async `on_dispatch` hook); `tools/web.rs:131` converts up to 512 KB of HTML inline. Separately, "which tools are registered" exists twice: `enabled_tool_names` (`tools/mod.rs:300`, "Mirrors the logic of `build_toolset`") and the `is_excluded` closure in `build_toolset` (`:335`), so the system prompt can disagree with the toolset.

## Acceptance Criteria
- [ ] One `pub(super) async` helper in `tools/mod.rs` runs a closure in `spawn_blocking(move || with_shared_cave(&cave, f))`; every tool that scans the cave or walks a folder uses it, and so do `DeleteApproval::on_dispatch` and the HTML conversion. Cheap index lookups may stay inline; say which and why in the helper's doc.
- [ ] `build_toolset` computes `enabled_tool_names(config, vector_index.is_some())` once and registers exactly those names; a test asserts the prompt's tool list equals the registered tools for a few configs (web search on/off, index present/absent, disabled tools).
- [ ] `Cave::resolve_slug_or_active(&self, slug: Option<&str>) -> Result<String, CaveError>` in `cave/` replaces the free `slug_or_active(cave, slug)` (`tools/writing.rs:63`) and the inline copy in `ReadNoteTool::call` (`tools/reading.rs:229-238`), with the "no note is currently open in the editor" message in one place; `header_state(cave, slug)` (`writing.rs:56`) is inlined.
- [ ] The 25 tool structs are no longer re-exported `pub` from `agent::tools` (`tools/mod.rs:15-30`); their fields are `pub(super)`; `build_toolset` and `IndexUpdates` are `pub(crate)`; `web_search_source`, `selected_provider_searches`, `enabled_tool_names` are `pub(crate)`. Stay `pub`: `tool_info_list`, `web_search_backend`, `WebSearchSource` (the app's settings use them).
- [ ] Every tool still overrides `Tool::map_error` with `tools::model_error`, and the existing test that each tool has a `tool_phrase` and a `tool_call_info` entry passes.
- [ ] `//!` added to `agent/tools/mod.rs`, `navigation.rs`, `organization.rs`, `reading.rs`, `semantic.rs`, `skills.rs`, `todos.rs`, `web.rs`, `writing.rs` (all lack one).
- [ ] Docs: `architecture/agent.md` (tools).

## Edge Cases
- Lock order inside the closure stays cave, then pending edits; no lock crosses an `.await`.
- A tool's result and its `CaveEvent` emission in the app are unchanged; reviewed (staged) edits still stage.
- Cancelling a run while a blocking tool is in flight: the closure finishes, its result is dropped.