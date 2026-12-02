---
id: duj.bw
title: Give the agent, the search index and the web tools typed errors
status: done
priority: P2
created: "2026-12-02T20:19:03.248553674Z"
updated: "2026-12-02T21:25:29.635796619Z"
tags:
  - agent
  - backend
depends_on:
  - duj.wg
  - duj.qm
attempts: 1
---

## Summary
`AgentError` (`granit-core/src/agent/error.rs:1-28`) flattens typed errors to strings (`Build`, `Stream`, `ModelListing`, `Embedding`, `ContextOverflow`, hand-written `From` impls calling `to_string()`); its `serde::Serialize` derive, which forces the strings, has no caller that serializes it. `vectordb.rs` has no error enum: ten `map_err`s push `io::Error`, `JoinError` and fastembed errors into `AgentError::Embedding(format!(..))`, and `encode_cache`, `decode_cache` and the `save_cache` closure return `Result<_, String>`. `tools/web.rs:41-48,206-211` has two enums, each with a catch-all `Other(String)`.

## Acceptance Criteria
- [ ] `vectordb.rs` gets `VectorIndexError`: `Io(#[from] io::Error)`, `Join(#[from] JoinError)`, `Model(#[from] fastembed::Error)`, `UnknownModel(String)`, `NoCaveOpen`, `Cache(..)`; joined into `AgentError` with `#[from]`. Messages are in the user's terms (not "spawn_blocking panicked: …", "rkyv serialization failed").
- [ ] `AgentError`: `Serialize` dropped once nothing needs it; `ModelListing(#[from] ProviderError)`; `Stream` keeps its source with `#[source]`, the context-overflow classification stays in a constructor.
- [ ] `tools/web.rs`: one `WebError` with `Request(#[from] reqwest::Error)`, `Status(StatusCode)`, `NotHtml { content_type }`, `TooLarge { bytes }`, `Conversion(..)`; no `Other(String)`.
- [ ] The model still gets the same kind of text for a failed tool call (`tools::model_error`), and the chat shows the same messages for provider failures; the context-overflow test (`agent/mod.rs:2589`) passes.
- [ ] `vectordb.rs:146-157`: the two identical `load_model_hf` arms become one `match`.
- [ ] No error gains a URL with a credential or a key (provider keys go in headers; keep it so).
- [ ] Docs: `architecture/agent.md` if it lists error types.

## Edge Cases
- Code that clones or compares `AgentError` (events to the chat panel): convert to text at that boundary.
- Provider response bodies are echoed in `Stream`/`ModelListing` today; leave that, but do not add headers.