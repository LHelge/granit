---
id: t8d
title: "Epic: A better agent: thinking, memory, more providers, sharper tools and retrieval"
type: epic
status: open
priority: P1
created: "2026-11-29T00:57:28.347041084Z"
updated: "2026-11-29T00:57:28.347041084Z"
tags:
  - agent
  - backend
  - frontend
---

## Scope
A pass over the whole agent, built on an upgrade of rig from 0.42 to 0.47.

- **Foundation**: rig 0.47 (new client, streaming and tool APIs), behaviour unchanged.
- **Chat**: an animated status while the agent works, the model's reasoning with an effort setting, a token/context meter with prompt caching, a conversation that survives a restart, and a question before the agent deletes anything.
- **Memory**: the agent keeps the tool calls and results of earlier turns, so it does not re-read notes.
- **Providers**: native OpenAI and Gemini, OpenRouter, provider icons in the picker, and provider-hosted web search.
- **Tools**: fewer overlapping tools (26 → 23), bounded outputs, and the missing ones (tags/favorite, append, partial reads, broken links).
- **Retrieval**: the RAG index embeds passages instead of the first few hundred words of each note, and Ask mode adds only relevant passages within a size limit.

Decided with the user on 2026-11-29: providers are OpenAI, Gemini and OpenRouter (no xAI/DeepSeek/Groq presets, no ChatGPT/Copilot sign-in); Ask mode keeps automatic context; reasoning is shown, not only an indicator.

## Out of scope
MCP servers, image or PDF attachments, ChatGPT / Copilot subscription sign-in, several saved conversations (only the current one is kept), semantic search in the sidebar's search panel.

## Acceptance Criteria
- [ ] `rig-core` / `rig-agent` are 0.47.x and nothing of the 0.42 API is left
- [ ] Every task's behaviour is covered by `granit-core` tests (canned streams, the fake cave) and, for the chat, `#[gpui::test]`s; no test reaches a provider
- [ ] `granit-core` still has no UI dependency (`cargo tree -p granit-core -i gpui-pre` finds nothing)
- [ ] Existing caves load unchanged: every new config field has a serde default, removed tool names in `disabled_tools` are ignored
- [ ] `CLAUDE.md` (AI agent, `chat/`, settings) and `docs/content/wiki/` (`ai-agent.md`, `agent-tools-and-rag.md`, `configuration.md`, `system-prompt.md`) describe the agent as built
- [ ] The manual provider check (last task) has been run by the user

## Notes
- The rig 0.47.1 sources and the 0.42 → 0.47 findings: unpack the crates from crates.io again if needed; the best single reference is `TYPED_OPTIONS.md` in `rig-core-0.47.1`.
- GPUI Kit (`gpui-component` 0.10) has `Spinner`, `Shimmer` and `Collapsible`; use them instead of custom animation code.
- Related: Bears `bgy.5z` (docs: AI agent pages) rewrites the same wiki pages; each task here only updates what it changes.