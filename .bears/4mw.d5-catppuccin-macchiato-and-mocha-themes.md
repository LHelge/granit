---
id: 4mw.d5
title: Catppuccin Macchiato and Mocha themes
status: done
priority: P1
created: "2026-11-28T21:21:48.243602824Z"
updated: "2026-11-28T21:53:49.703793309Z"
tags:
  - theme
  - frontend
  - backend
attempts: 1
---

## Summary
Add the two missing Catppuccin dark flavours. The `theme` key stays the mode (`system` / `light` / `dark`); a new `dark_flavour` key says which dark flavour "System" and "Dark" show. Latte remains the only light flavour.

## Acceptance Criteria
- [ ] `granit-types`: `DarkFlavour { Frappe, Macchiato, Mocha }` with `ALL`, `label()` and `config_value()` (`frappe`, `macchiato`, `mocha`), and `AppConfig.dark_flavour` with a serde default of `Frappe`, so existing caves load and look unchanged; an unknown value reads as the default without failing the load
- [ ] `themes.json` holds all four flavours (UI colours and the `highlight.syntax` palette of each, from the official Catppuccin palette); a test checks each flavour's background and keyword colour like the existing `embedded_themes_parse_into_light_and_dark`
- [ ] `theme::sync` installs the configured dark flavour as the Kit's dark theme before `Theme::change`; changing the flavour in the settings re-themes at once (the existing `ConfigEvent { theme }` path), including the editor's `markdown_style` and code highlighting
- [ ] Settings › Appearance: a "Dark flavour" dropdown under Theme (the preview cards come in a later task); the Theme description no longer says "Latte or Frappé"
- [ ] Tests: config round-trip with and without `dark_flavour`; `#[gpui::test]` that picking Mocha changes `cx.theme().background` while the mode is dark
- [ ] Docs: `docs/content/wiki/themes.md` (table of flavours, the `dark_flavour` key), `configuration.md`, and the `theme.rs` / Appearance / Cave model parts of `CLAUDE.md`

## Implementation Notes
- `granit-types/src/config.rs` (`ThemeChoice`, `AppConfig::theme_choice`), `granit-app/src/theme.rs` (`themes()` currently returns one light/dark pair: return Latte plus a lookup by `DarkFlavour`), `granit-app/src/themes.json`, `granit-app/src/settings/appearance.rs`
- Map the palette onto the Kit keys exactly as Latte/Frappé do today (module docs of `theme.rs`): `base` → background, `mantle` → sidebar/secondary/muted, `crust` → accent (hover) surface, `surface0` → border, `subtext0` → muted foreground, `mauve` → primary/ring/link
- Palette values: https://catppuccin.com/palette (do not guess hex values)

## Edge Cases
- A Tauri-era `theme: catppuccin-mocha` still reads as Dark and is not rewritten; the flavour comes only from `dark_flavour`
- `dark_flavour` set while the mode is Light: saved, nothing visible changes
