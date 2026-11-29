---
id: t8d.pp
title: "feat(chat): provider icons in the provider picker"
status: done
priority: P3
created: "2026-11-29T00:59:42.082361496Z"
updated: "2026-11-29T02:38:26.303945098Z"
tags:
  - agent
  - frontend
  - theme
depends_on:
  - t8d.e4
attempts: 1
---

## Summary
The chat's provider picker and the settings' provider list show providers as text only. Give each provider type its icon, so the configured providers are recognisable at a glance. A small visual design task: the orchestrator checks the look in the running app.

## Acceptance Criteria
- [ ] One monochrome SVG icon per provider type: Ollama, Anthropic, Mistral, OpenAI, Gemini, OpenRouter, and a generic one (e.g. a plug or server) for "OpenAI-compatible"; added as `AppIcon`s in `granit-app/src/assets.rs` and served by the asset source
- [ ] The icons are drawn in the theme's text colours (`currentColor`-style, like every other icon), never in brand colours, at `ui::row_icon_size()` in menu rows and a matching size in the picker button; they look right in all four Catppuccin flavours
- [ ] Chat composer: the provider picker's button shows the selected provider's icon before its name, and each row of its menu has the icon; the picker still truncates before the send button moves
- [ ] Settings → Providers: each provider's row / type picker entry shows the same icon
- [ ] The mapping is one function from `ProviderConfig` (or its `provider_type`) to `AppIcon`, with a test that every entry of `ProviderConfig::TYPES` has an icon
- [ ] Each icon's source and licence is recorded where the other bundled assets are credited (or in a short comment beside the SVGs)
- [ ] Docs: `CLAUDE.md` (`chat/` layout, Icons)

## Implementation Notes
- `granit-app/src/chat/mod.rs` `render_provider_picker`, `granit-app/src/settings/` providers page, `granit-app/src/assets.rs` (`AppIcon`, how the Kit's icon bundle is extended).
- Source: Simple Icons (CC0 SVG paths) has Ollama, Anthropic, Mistral AI, OpenAI (check: it was removed from some icon sets on request), Google Gemini and OpenRouter. The logos are trademarks used only to identify the provider; if one is unavailable under a usable licence, use the generic icon for it and say so in the hand-back.

## Edge Cases
- A provider entry with a custom name keeps its name; the icon follows its type.
- Icons must be single-path, 24×24-viewBox SVGs like the rest so they tint and scale with `icon_size`.