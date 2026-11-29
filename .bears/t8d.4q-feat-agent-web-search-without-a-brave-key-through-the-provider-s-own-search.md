---
id: t8d.4q
title: "feat(agent): web search without a Brave key, through the provider's own search"
status: done
priority: P3
created: "2026-11-29T01:00:50.845956607Z"
updated: "2026-11-29T07:57:24.050988034Z"
tags:
  - agent
  - backend
  - frontend
depends_on:
  - t8d.cz
  - t8d.q6
attempts: 1
---

## Summary
`web_search` needs a Brave API key, so most caves have no web search. Anthropic, OpenAI and Gemini can search the web themselves as a provider-hosted tool. Use that when there is no Brave key and the selected provider offers it.

## Acceptance Criteria
- [ ] First, a short spike inside the task: confirm against the rig 0.47 sources how a provider-hosted tool is registered (`AgentBuilder::provider_tool(ProviderToolDefinition::new(..))`) and how its calls, results and citations appear in the multi-turn stream for Anthropic, OpenAI (Responses) and Gemini. If hosted search cannot be made to work reliably through rig for a provider, leave that provider out and say so in the hand-back; if for none, stop and report instead of building around it
- [ ] Which search is used: a Brave key set → the existing Brave `web_search` tool, as today; no key and the provider supports hosted search → the hosted tool; otherwise none. `web_search` in `disabled_tools` switches both off
- [ ] `enabled_tool_names` / the prompt's `tools` variable list `web_search` in either case, so the default system prompt needs no change
- [ ] The chat shows a hosted search like any tool call: the status row says "Searching the web for "…"…" and the transcript gets its `[!tool]` line; source links in the reply are ordinary Markdown links that open in the browser
- [ ] Settings → Agent → Tools: the web search entry says which search is in effect ("Brave", "the provider's own search", or "not available: add a Brave key or pick Anthropic, OpenAI or Gemini")
- [ ] Hosted search is available in Ask mode too (it is read-only)
- [ ] Tests: the selection rule for every combination (key / no key × provider × disabled), the tool is registered for a supporting provider (no network), a canned stream with a hosted search renders its line
- [ ] Docs: `docs/content/wiki/agent-tools-and-rag.md` (web search: the two sources, that hosted search is billed by the provider), `CLAUDE.md` (Tools)

## Implementation Notes
- `granit-core/src/agent/tools/mod.rs` (`build_toolset`, `enabled_tool_names`: the Brave gate), `granit-core/src/agent/mod.rs` (`from_config`, `configure_agent`), `granit-app/src/settings/` (the tools list with the Brave key).
- Hosted tool names and versions are provider-specific (Anthropic `web_search_…`, OpenAI `web_search`, Gemini Google Search grounding); keep them in one table beside the provider match.
- No new config field: the rule above needs none.

## Edge Cases
- Hosted search costs extra per search on the provider's bill: state it in the settings hint.
- A model of a supporting provider that does not support the tool returns an error from the provider: surface it as the chat's error, and mention `disabled_tools` in the docs as the way out.
- OpenRouter, Mistral, Ollama and custom endpoints: Brave only.