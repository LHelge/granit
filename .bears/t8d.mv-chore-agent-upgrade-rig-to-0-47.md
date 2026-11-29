---
id: t8d.mv
title: "chore(agent): upgrade rig to 0.47"
status: done
priority: P0
created: "2026-11-29T00:57:44.401071148Z"
updated: "2026-11-29T01:15:46.490733499Z"
tags:
  - agent
  - backend
attempts: 1
---

## Summary
Move `rig-core` and `rig-agent` from 0.42.0 to 0.47.x. Versions 0.43–0.45 rewrote the client, run and tool layers, so `granit-core/src/agent/mod.rs`, every tool and the vector index change. Behaviour for the user stays exactly as it is; this task only makes the later ones possible.

## Acceptance Criteria
- [ ] `granit-core/Cargo.toml`: `rig-core` and `rig-agent` 0.47.x, with rig-core's `reqwest` feature (no longer on by default) and rustls as today; `Cargo.lock` updated; one `reqwest` major in `granit-core` if possible
- [ ] The four providers build and stream as before:
  - Ollama through the **native** `/api/chat` route (`native_completion`, not the new `/v1` default)
  - Anthropic, keeping a `max_tokens` fallback for model ids rig's catalog does not know (`ANTHROPIC_FALLBACK_MAX_TOKENS`)
  - Mistral (now a dialect of the OpenAI client)
  - the generic OpenAI-compatible provider on the **Chat Completions** route (`Route::Chat` / `.chat(model)`), never the Responses API
- [ ] `Agent::stream_with_history` uses `agent.prompt(..).history(..).max_turns(..).stream()`; `AgentStreamItem` keeps its current variants and meaning (`Text`, `ToolCall`, `ToolResult`, `Done`, `Other`), so `granit-app` compiles with at most import changes
- [ ] All tools implement `rig_core::tool::Tool` (`call(&self, &mut ToolContext, args)`) instead of `PortableTool`; names, descriptions, parameters and outputs unchanged
- [ ] `CaveVectorIndex` implements the new `VectorStoreIndex` (`VectorSearchResult` / `VectorSearchIdResult`); Ask mode's `dynamic_context` still injects the same notes
- [ ] `list_models` uses the inherent `list_models()`; `dedup_model_infos` stays
- [ ] The existing agent, tool and chat tests pass; add a test per provider that `Agent::from_config` builds (no network)
- [ ] `CLAUDE.md`: the rig version notes in "AI agent" (e.g. how a provider is added) match the new API

## Implementation Notes
- Unpack `rig-core-0.47.1` and `rig-agent-0.47.1` from crates.io into a scratch directory and read `TYPED_OPTIONS.md` and the changelogs first.
- Clients: `Anthropic::new(key)`, `OllamaConfig::new().with_base_url(u).client()`, `OpenAIConfig::with_key(&dialect, key).with_base_url(u).client()`, `mistral::new(key)`; agents with `AgentBuilder::new(client.completion(model))`. `.preamble()`, `.dynamic_context()`, `.tool_server_handle()` and `ToolServer::new().tool(..)` are unchanged.
- `MultiTurnStreamItem` is `#[non_exhaustive]`: `StreamAssistantItem(Item<StreamEvent>)` with `StreamEvent::{Start, Text, Reasoning, Arguments, End}`, `ToolCall`, `ToolExecutionStarted`, `ToolResultItem`, `ToolResult`, `CompletionCall`, `FinalResponse(PromptResponse)`. Map only what today's `AgentStreamItem` needs; later tasks add the rest.
- rig no longer forces serde_json's `preserve_order`: check that no test or tool output relies on JSON key order.
- rig's driver has its own idle timeout (5 min, provider frames only); keep `AgentStream::ITEM_TIMEOUT`.

## Edge Cases
- An Anthropic model id outside rig's catalog must still get `max_tokens`.
- A custom OpenAI-compatible server that ends a stream without a finish reason: see rig's `Quirks` (`done_without_finish_reason`) if a test server shows the problem; do not add quirks speculatively.
- Errors are now one `ProviderError` / `PromptError`: `AgentError` keeps its variants, with messages at least as informative as today.