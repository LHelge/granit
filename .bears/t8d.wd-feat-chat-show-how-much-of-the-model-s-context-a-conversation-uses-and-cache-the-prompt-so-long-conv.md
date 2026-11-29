---
id: t8d.wd
title: "feat(chat): show how much of the model's context a conversation uses, and cache the prompt so long conversations cost less"
status: done
priority: P2
created: "2026-11-29T01:00:24.401470908Z"
updated: "2026-11-29T07:10:37.278059676Z"
tags:
  - agent
  - frontend
  - backend
depends_on:
  - t8d.q6
attempts: 1
---

## Summary
Now that turns keep their tool calls and results, a conversation's context grows quickly and the user cannot see it. Show the tokens the last request used against the model's context size, and turn on prompt caching so the growing, unchanged prefix (system prompt, tools, earlier turns) is not paid for in full on every request.

## Acceptance Criteria
- [ ] Core: `AgentStreamItem::Done` carries the turn's usage from `PromptResponse` (input, output, cached and reasoning tokens as rig reports them; each may be missing) and the input tokens of its **last** completion call, which is the size of the context now
- [ ] Core: the model's context size from rig's catalog when it knows the model (`Catalog::builtin()`), else unknown
- [ ] Chat: a small muted meter in the composer's footer (`TEXT_META`): with a known context size "42% of 200k" with a thin bar, in the warning colour from 80%; with an unknown size just the token count ("18.4k tokens"). Hidden until the first reply of a conversation. Its tooltip gives the breakdown: input, cached, output, reasoning tokens of the conversation, and rig's cost estimate when it has a price
- [ ] The meter resets with New conversation, a provider/model/mode change and a cave switch
- [ ] Prompt caching is requested for every provider through rig's portable `GenerationOptions::cache(CacheRetention::Short)`, ignored where unsupported; a test asserts the option is set, and the Anthropic request in particular carries a cache breakpoint (verify against rig's request building, not a live call)
- [ ] When a provider reports a context overflow (`ProviderError::is_context_overflow`), the chat's error says the conversation is too long and suggests New conversation, instead of the raw provider message
- [ ] Tests: usage summed over a canned two-turn conversation, missing counters, the percentage and its warning threshold as a pure function, the overflow message
- [ ] Docs: `docs/content/wiki/ai-agent.md`, `CLAUDE.md` (`chat/` layout, AI agent)

## Implementation Notes
- `granit-core/src/agent/mod.rs` (`map_item`: `MultiTurnStreamItem::CompletionCall` / `FinalResponse`; the builder's `options()`), `granit-app/src/chat/mod.rs` (`render_input`: the footer with the provider and model pickers, which must still truncate first), `ui.rs`.
- No setting for caching and none for the meter. No automatic compaction or summarising in this task: `max_history` still trims whole turns.
- The visual part (the meter's look) is the orchestrator's to check in the running app.

## Edge Cases
- Ollama and custom endpoints often report no usage in streams (rig's `without_stream_usage` quirk): the meter stays hidden rather than showing 0.
- A stopped reply has no final usage: keep the previous numbers.
- Cached tokens must not be counted twice in the context percentage (check how rig reports input vs cached per provider).