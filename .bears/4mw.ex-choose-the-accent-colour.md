---
id: 4mw.ex
title: Choose the accent colour
status: done
priority: P2
created: "2026-11-28T21:22:21.114823286Z"
updated: "2026-11-28T22:03:42.477749531Z"
tags:
  - theme
  - frontend
  - backend
depends_on:
  - 4mw.xz
attempts: 1
---

## Summary
Let the user pick which of Catppuccin's 14 accents the app uses for links, the selected row, primary buttons, focus rings and the caret. Mauve stays the default, so nothing changes until a choice is made.

## Acceptance Criteria
- [ ] `granit-types`: `Accent` enum of the 14 Catppuccin accents (`rosewater` … `lavender`) with `ALL`, `label()`, `config_value()`; `AppConfig.accent` with a serde default of `Mauve`; an unknown value reads as the default
- [ ] `theme.rs`: the accent's hex per flavour (a table for the four flavours, tested against the official palette for at least Mauve and Blue in each) overrides `primary`, `ring`, `link`, `sidebar.primary` (and the selection tint if it is accent-derived) of the installed light and dark theme configs before `Theme::change`
- [ ] The foreground on the accent (`primary.foreground`) keeps a contrast of at least 4.5:1 against every accent in every flavour (a test computes it); use `crust`/`base` as today and fall back to `text` where that fails
- [ ] Settings › Appearance: an "Accent" dropdown (swatches come with the preview-cards task); a pick saves at once and re-themes through `ConfigEvent { theme }`
- [ ] `#[gpui::test]`: picking Blue changes `cx.theme().primary` in the current mode
- [ ] Docs: `themes.md`, `configuration.md` (`accent` key), `CLAUDE.md` (`theme.rs`, Appearance)

## Implementation Notes
- `granit-types/src/config.rs`, `granit-app/src/theme.rs` (`install` / `sync`: build the `ThemeConfig` for the flavour, then patch the accent keys), `granit-app/src/settings/appearance.rs`
- The editor's `markdown_style` reads `theme.link` / `theme.primary`, so it follows without changes; check `alert_important` (primary) still reads well

## Edge Cases
- Semantic colours (info blue, success green, warning yellow, danger red) never change with the accent, so a Red accent and a danger button can look alike: acceptable, note it in the docs
- Syntax highlighting is not affected by the accent
