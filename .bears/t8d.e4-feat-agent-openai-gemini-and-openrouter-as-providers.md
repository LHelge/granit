---
id: t8d.e4
title: "feat(agent): OpenAI, Gemini and OpenRouter as providers"
status: done
priority: P2
created: "2026-11-29T00:59:16.451008400Z"
updated: "2026-11-29T02:22:30.844670164Z"
tags:
  - agent
  - backend
  - frontend
depends_on:
  - t8d.8p
attempts: 1
---

## Summary
Add three providers on top of Ollama, Anthropic, Mistral and the generic OpenAI-compatible endpoint: native OpenAI (Responses API, where reasoning works properly), Google Gemini, and OpenRouter. Each needs only an API key.

## Acceptance Criteria
- [ ] `granit-types` `ProviderConfig` gains `OpenAi { api_key }`, `Gemini { api_key }` and `OpenRouter { api_key }`
- [ ] The existing generic variant keeps its serialized tag `openai` (caves have it in `config.yml` with a `base_url`); the new native OpenAI variant gets a different tag (e.g. `openai-api`). A test loads a config written by the current version with an `openai` provider plus `base_url` and gets `OpenAiCompatible`, and round-trips it unchanged
- [ ] `ProviderConfig::TYPES`, `empty`, `provider_type`, `default_model`, `validate`, `base_url` / `set_base_url` and the API-key accessors cover the new variants; labels: "OpenAI", "Gemini", "OpenRouter", and the generic one stays "OpenAI-compatible"
- [ ] `Agent::from_config` builds each: OpenAI on rig's default Responses route, Gemini on its native client, OpenRouter through rig's OpenRouter dialect; `list_models` works for all three (deduplicated as today)
- [ ] Default models are current ones, checked against the providers' model lists when the task is done, and the stale default of the generic variant (`gpt-4o-mini`) is reviewed
- [ ] Settings → Providers offers the new types in the type picker with a masked API key field; nothing else changes there
- [ ] Reasoning effort and the stream mapping work unchanged (no provider-specific code in the chat)
- [ ] Tests: build per provider without network, serde round-trips of every variant, the settings page lists seven types
- [ ] Docs: `CLAUDE.md` (Providers), `docs/content/wiki/ai-agent.md`, `configuration.md` (the provider YAML examples)

## Implementation Notes
- `granit-types/src/agent.rs` (`ProviderConfig`, `ProviderEntry`), `granit-core/src/agent/mod.rs` (`from_config`, `list_models`), `granit-app/src/settings/` (the providers page), `granit-app/src/agent_ops.rs`.
- rig 0.47: `OpenAIConfig` with the `OPENAI` dialect (Responses API by default), the `openrouter` dialect of the OpenAI client, `gemini` native client (GenerateContent). See `TYPED_OPTIONS.md`.
- OpenRouter's model list is very long: the chat's model picker is already searchable; check it stays usable and sorted sensibly.

## Edge Cases
- An empty API key fails `validate` with a message naming the provider, as for Anthropic today.
- Models that do not support tools (some OpenRouter ones; rig's `ModelInfo.supports_tool_calls`): leave them listed, but a tool-less model must fail with a readable error, not a hang.