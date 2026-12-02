---
id: duj.kx
title: Narrow the agent module's API and put its helpers on their types
status: done
priority: P3
created: "2026-12-02T20:20:26.227679283Z"
updated: "2026-12-02T23:23:54.667710432Z"
tags:
  - agent
  - backend
depends_on:
  - duj.hu
  - duj.xh
attempts: 1
---

## Summary
Items in `granit-core/src/agent/` that are `pub` but used only inside the module, and free functions over types the module owns. (The tools have their own task.)

## Acceptance Criteria
- [ ] `approval.rs:39,133,147`: `DENIED_MESSAGE`, `DeleteCheck`, `check_delete` are private; `check_delete(cave, tool, args)` becomes `DeleteApproval::check(&self, tool, args)`.
- [ ] `context.rs:40,44,65,81`: `mod context;` (not `pub mod`, `mod.rs:3`) with items private or `pub(crate)`; `passage_header(found)` → `PassageMatch::header(&self)`; `context_documents(found, limits)` → `ContextLimits::documents(&self, found)`.
- [ ] `prompt.rs:11,34,66`: `mod prompt;`, `pub(crate) struct PromptContext` with private fields, `PromptContext::render(&self, base: &str) -> String` replacing `assemble_system_prompt`; the stale doc on `from_config` ("…and when rendering the editor preview": no such caller) is fixed.
- [ ] `usage.rs:240,249,255,275`: `context_percent`, `is_near_limit`, `format_tokens`, `format_cost` are private (the app uses only `.label()`, `.tooltip()`, `.near_limit()`); `TurnUsage::of_run` (`:95`) is `pub(crate)`.
- [ ] `activity.rs:430,482,489,17,20`: `ReplyActivity::update` and `end_thought` are private (the test at `web_search_tests.rs:598` switches to `follow`), `text_arrived` folds into `update`, `THINKING`/`WAITING` are `pub(crate)`: a host can no longer record a thought with `seconds == 0`.
- [ ] `reasoning.rs:159,172,206`: `facts_of`, `model_reasoning`, `probe_reasoning` become associated functions of `ModelReasoning` (`of_model`, `of`, `probe`); callers `state.rs:93`, `granit-app/src/chat/mod.rs:726`, `agent/mod.rs:160`.
- [ ] `vectordb.rs:796`: `resolve_model_name` is no longer `pub` for `open.rs:93`: `CaveVectorIndex::new` takes `Option<&str>` and resolves inside.
- [ ] `///` added: `build_agent_prompt` (`mod.rs:1232`; it defines the wire format the model sees: `<attached_notes>`, `<selected_text>`, `<user_request>`), `AgentStreamItem::Other` (`:1087`).
- [ ] `//!` added to `agent/mod.rs`, `agent/error.rs`, `agent/vectordb.rs`.
- [ ] No behaviour change; agent tests pass.
- [ ] Docs: `architecture/agent.md`.

## Judged fine, leave alone
`parse_model_name` and `parse_local_since` (foreign types, private; the `Tz` parameter is a test seam); `tool_call_info`/`tool_phrase` (both types foreign).