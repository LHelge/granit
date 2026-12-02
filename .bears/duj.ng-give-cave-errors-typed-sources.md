---
id: duj.ng
title: Give cave errors typed sources
status: done
priority: P2
created: "2026-12-02T20:17:51.853110598Z"
updated: "2026-12-02T21:45:49.647548256Z"
tags:
  - backend
depends_on:
  - duj.na
  - duj.q8
attempts: 1
---

## Summary
`CaveError` (`granit-core/src/cave/error.rs:86-114`) fills `Io(String)`, `Yaml(String)` and `TemplateRender(String)` through three hand-written `From` impls that flatten the source. `check_containment` still writes `map_err(|e| CaveError::Io(e.to_string()))` where `?` works (`cave/mod.rs:588,593`), and four rollback failures are pushed into `Io(format!(…))` (`cave/templates.rs:204`, `cave/agent_docs.rs:355,421,558`).

## Acceptance Criteria
- [ ] `Io(#[from] std::io::Error)`, `Yaml(#[from] serde_yml::Error)`, `TemplateRender(#[from] tera::Error)`; the hand-written `From` impls and the stringifying `map_err`s go.
- [ ] A `RollbackFailed { … }` variant (the write error and the rollback error) replaces the four `Io(format!(…))`; its message says the note may be in a half-renamed state, in the user's terms.
- [ ] `cave/conversation.rs:206` `parse`, a private `Result<_, String>` with two `map_err(|e| e.to_string())`, gets a small private enum (`Json(#[from] serde_json::Error)`, `Version(u32)`) or joins `ConversationError`.
- [ ] Messages a user sees are unchanged except where they were wrong; the hand-written `Serialize` for `CaveError` (it uses `to_string()`) keeps working or is removed if nothing needs it.
- [ ] Code that needed `CaveError: Clone` or `PartialEq` (tests comparing errors, events carrying them) is adapted: match on the variant, or convert to text at the event boundary in the app.
- [ ] Docs: `architecture/core.md` if it lists the variants.

## Edge Cases
- `PendingError` joins `CaveError` with `#[from]` and must keep compiling.
- Agent tools turn `CaveError` into model-facing text with `tools::model_error`: the text stays free of paths outside the cave.