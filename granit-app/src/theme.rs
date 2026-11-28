//! The four Catppuccin flavours: Latte (light) and Frappé, Macchiato or Mocha
//! (dark), following the OS appearance.
//!
//! Each flavour in `themes.json` maps the official Catppuccin palette
//! (<https://catppuccin.com/palette>) onto GPUI Kit's theme keys the same
//! way: `base` is the window background, `mantle` the sidebar, secondary and
//! muted surfaces, `crust` the accent (hover) surface, `surface0` the
//! borders, `subtext0` the muted text, `text` the foreground and caret, and
//! `mauve` the primary colour, ring and links. Code-block token colors follow
//! the Catppuccin syntax palette of each flavour (`highlight`).
//!
//! Views read colors with `cx.theme()` (`gpui_kit::component::ActiveTheme`),
//! e.g. `cx.theme().sidebar`. Which theme shows is the cave config's
//! [`ThemeChoice`] (`AppConfig::theme_choice`: light, dark, or the one
//! matching the window's appearance) and, for dark, its [`DarkFlavour`]
//! (`AppConfig::dark_flavour`), both settable in the settings view. The root
//! view calls [`sync`] when the appearance, the open cave or a theme setting
//! changes: it installs [`dark_theme`] of the configured flavour as the Kit's
//! dark theme, then switches the mode. Fonts from the config go through
//! [`resolve_font`].

use std::rc::Rc;

use gpui::{px, App, Pixels, SharedString, Window, WindowAppearance};
use gpui_kit::component::{Theme, ThemeConfig, ThemeMode, ThemeSet};
use granit_types::{DarkFlavour, FontConfig, ThemeChoice};

use crate::host::Host;

const THEMES: &str = include_str!("themes.json");

/// The name of the light theme in `themes.json`.
const LIGHT_THEME: &str = "Catppuccin Latte";

/// The name of `flavour`'s theme in `themes.json`.
pub fn dark_theme_name(flavour: DarkFlavour) -> &'static str {
    match flavour {
        DarkFlavour::Frappe => "Catppuccin Frappé",
        DarkFlavour::Macchiato => "Catppuccin Macchiato",
        DarkFlavour::Mocha => "Catppuccin Mocha",
    }
}

/// The embedded theme named `name`.
fn embedded_theme(name: &str) -> ThemeConfig {
    let set: ThemeSet = serde_json::from_str(THEMES).expect("embedded themes.json is valid");
    set.themes
        .into_iter()
        .find(|theme| theme.name.as_ref() == name)
        .unwrap_or_else(|| panic!("themes.json has {name}"))
}

/// The light theme, Catppuccin Latte.
pub fn light_theme() -> ThemeConfig {
    embedded_theme(LIGHT_THEME)
}

/// The dark theme of `flavour`.
pub fn dark_theme(flavour: DarkFlavour) -> ThemeConfig {
    embedded_theme(dark_theme_name(flavour))
}

/// Install the themes and apply the one the config and the window's
/// appearance ask for.
///
/// Call after `gpui_kit::init`.
pub fn install(window: &mut Window, cx: &mut App) {
    let light = light_theme();
    Theme::update(cx, |theme| theme.light_theme = Rc::new(light));
    sync(window, cx);
}

/// Re-apply the theme the config asks for, the window's appearance deciding
/// when it follows the system: the configured dark flavour becomes the Kit's
/// dark theme, then [`Theme::change`] loads the theme of the mode (also when
/// the mode is unchanged, so a new flavour shows at once).
pub fn sync(window: &mut Window, cx: &mut App) {
    let (choice, flavour) = configured(cx);
    let dark = dark_theme(flavour);
    Theme::update(cx, |theme| theme.dark_theme = Rc::new(dark));
    Theme::change(mode_for(choice, window.appearance()), None, cx);
}

/// The open cave's theme choice and dark flavour (following the system with
/// the default flavour before the host is set up).
fn configured(cx: &App) -> (ThemeChoice, DarkFlavour) {
    if cx.has_global::<Host>() {
        let core = Host::core(cx);
        let config = core.lock_config();
        (config.theme_choice(), config.dark_flavour)
    } else {
        (ThemeChoice::System, DarkFlavour::default())
    }
}

/// The theme mode for `choice` in a window of `appearance`.
pub fn mode_for(choice: ThemeChoice, appearance: WindowAppearance) -> ThemeMode {
    match choice {
        ThemeChoice::System => appearance.into(),
        ThemeChoice::Light => ThemeMode::Light,
        ThemeChoice::Dark => ThemeMode::Dark,
    }
}

/// The stored family for the theme's UI font (the default).
pub const SANS_FONT: &str = "sans-serif";
/// The stored family for the theme's monospace font.
pub const MONO_FONT: &str = "monospace";

/// The family and size to draw `font` with. The CSS generics the Tauri app
/// stores (`sans-serif`, `serif`, `system-ui`, or none) mean the theme's UI
/// font, `monospace` its monospace font; a size of 0 the theme's size.
pub fn resolve_font(font: &FontConfig, theme: &Theme) -> (SharedString, Pixels) {
    let family = match font.font_family.trim() {
        MONO_FONT | "ui-monospace" => theme.mono_font_family.clone(),
        "" | SANS_FONT | "serif" | "system-ui" | "ui-sans-serif" => theme.font_family.clone(),
        name => SharedString::from(name.to_string()),
    };
    let size = if font.font_size > 0 {
        px(f32::from(font.font_size))
    } else {
        theme.font_size
    };
    (family, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_overrides_the_appearance_unless_it_follows_the_system() {
        assert_eq!(
            mode_for(ThemeChoice::System, WindowAppearance::Dark),
            ThemeMode::Dark
        );
        assert_eq!(
            mode_for(ThemeChoice::System, WindowAppearance::Light),
            ThemeMode::Light
        );
        assert_eq!(
            mode_for(ThemeChoice::Light, WindowAppearance::Dark),
            ThemeMode::Light
        );
        assert_eq!(
            mode_for(ThemeChoice::Dark, WindowAppearance::Light),
            ThemeMode::Dark
        );
    }

    #[test]
    fn css_generic_fonts_resolve_to_the_theme_fonts() {
        let theme = Theme::default();
        let font = |family: &str, size| FontConfig {
            font_family: family.into(),
            font_size: size,
        };
        assert_eq!(
            resolve_font(&font("monospace", 14), &theme),
            (theme.mono_font_family.clone(), px(14.))
        );
        assert_eq!(
            resolve_font(&font("sans-serif", 0), &theme),
            (theme.font_family.clone(), theme.font_size)
        );
        assert_eq!(
            resolve_font(&font("Iosevka", 18), &theme),
            (SharedString::from("Iosevka"), px(18.))
        );
    }

    #[test]
    fn embedded_themes_parse_into_latte_and_the_dark_flavours() {
        // Base and mauve of each flavour, from the official palette.
        let expected = [
            (
                light_theme(),
                "Catppuccin Latte",
                false,
                "#eff1f5",
                0x8839ef,
            ),
            (
                dark_theme(DarkFlavour::Frappe),
                "Catppuccin Frappé",
                true,
                "#303446",
                0xca9ee6,
            ),
            (
                dark_theme(DarkFlavour::Macchiato),
                "Catppuccin Macchiato",
                true,
                "#24273a",
                0xc6a0f6,
            ),
            (
                dark_theme(DarkFlavour::Mocha),
                "Catppuccin Mocha",
                true,
                "#1e1e2e",
                0xcba6f7,
            ),
        ];
        for (config, name, dark, background, mauve) in expected {
            assert_eq!(config.name.as_ref(), name);
            assert_eq!(config.mode.is_dark(), dark, "{name}");
            assert_eq!(config.colors.background.as_deref(), Some(background));
            let keyword = config
                .highlight
                .as_ref()
                .and_then(|style| style.syntax.style("keyword"))
                .and_then(|style| style.color);
            assert_eq!(keyword, Some(gpui::rgb(mauve).into()), "{name}");
        }
    }

    #[test]
    fn every_embedded_theme_is_a_flavour() {
        let set: ThemeSet = serde_json::from_str(THEMES).unwrap();
        let mut names: Vec<String> = set.themes.iter().map(|t| t.name.to_string()).collect();
        let mut flavours: Vec<String> = std::iter::once(LIGHT_THEME)
            .chain(DarkFlavour::ALL.into_iter().map(dark_theme_name))
            .map(str::to_string)
            .collect();
        names.sort();
        flavours.sort();
        assert_eq!(names, flavours);
    }
}
