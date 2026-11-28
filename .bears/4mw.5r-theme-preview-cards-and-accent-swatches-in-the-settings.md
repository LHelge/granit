---
id: 4mw.5r
title: Theme preview cards and accent swatches in the settings
status: done
priority: P2
created: "2026-11-28T21:23:26.860184347Z"
updated: "2026-11-28T22:22:53.232571673Z"
tags:
  - frontend
  - theme
depends_on:
  - 4mw.ex
attempts: 1
---

## Summary
Visual-design task (the orchestrator does this one). Replace the Appearance page's theme, dark-flavour and accent dropdowns with the canvas' "Settings: Appearance" controls: a System / Light / Dark segmented control, four flavour cards with a miniature window drawn in each flavour's own colours (Latte marked Light, the chosen dark flavour ringed), and a row of 14 accent swatches.

## Acceptance Criteria
- [ ] `fields::theme_cards` (custom `SettingField` render like `font_field`): four cards; clicking a dark card sets `dark_flavour`; the Latte card is shown ringed as the light flavour and is not a choice; each miniature uses that flavour's `base`, `mantle`, `surface1`, `text` and the current accent, read from the parsed `themes.json`, not hard-coded
- [ ] `fields::accent_swatches`: 14 round 24 px buttons in the current flavour's accent colours, the chosen one ringed, each with a tooltip naming it; a click sets `accent`
- [ ] Mode: a three-segment control writing `ThemeChoice` as today
- [ ] All three save at once through `SettingsCtx::setter` and re-theme the whole window immediately, the cards and swatches included
- [ ] Keyboard: cards and swatches are focusable and activate with Enter/Space
- [ ] `settings/tests.rs`: clicking a card and a swatch changes the config and the active theme
- [ ] Docs: `themes.md` describes the cards and swatches; the Appearance bullet in `CLAUDE.md`

## Implementation Notes
- `settings/appearance.rs`, `settings/fields.rs`, `theme.rs` (expose the per-flavour colours the miniatures need)
- The settings search must still find "theme", "accent", "flavour" (item titles and descriptions)

## Edge Cases
- A narrow settings area: the four cards wrap to two rows; swatches wrap to two rows of seven
