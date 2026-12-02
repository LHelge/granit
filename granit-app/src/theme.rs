//! The four Catppuccin flavours: Latte (light) and Frappé, Macchiato or Mocha
//! (dark), following the OS appearance.
//!
//! Each flavour in `themes.json` maps the official Catppuccin palette
//! (<https://catppuccin.com/palette>) onto GPUI Kit's theme keys the same
//! way: `base` is the window background, `mantle` the sidebar, secondary,
//! muted and popover surfaces, `crust` the accent (hover) surface, `surface0` the
//! borders, `subtext0` the muted text, `text` the foreground and caret, and
//! `mauve` the primary colour, ring, links and selected-row tint. Code-block
//! token colors follow the Catppuccin syntax palette of each flavour
//! (`highlight`); Latte's use darker shades of the hues that do not reach
//! 3:1 on its mantle, where code is drawn.
//!
//! **The accent** (`AppConfig::accent`, one of Catppuccin's 14, default
//! Mauve) replaces mauve: [`with_accent`] patches the parsed theme config
//! with the accent's colour in that flavour ([`accent_rgb`], from the palette
//! tables here) and a text colour on it that keeps [`MIN_CONTRAST`]
//! ([`accent_foreground_rgb`]). Syntax colours and the semantic info /
//! success / warning / danger colours never follow the accent.
//!
//! Views read colors with `cx.theme()` (`gpui_kit::component::ActiveTheme`),
//! e.g. `cx.theme().sidebar`. Which theme shows is the cave config's
//! [`ThemeChoice`] (`AppConfig::theme_choice`: light, dark, or the one
//! matching the window's appearance) and, for dark, its [`DarkFlavour`]
//! (`AppConfig::dark_flavour`), all settable in the settings view. The root
//! view calls [`sync`] when the appearance, the open cave or a theme setting
//! changes: it installs Latte and [`dark_theme`] of the configured flavour,
//! both with the accent, as the Kit's light and dark theme, then switches the
//! mode. Fonts from the config go through [`resolve_font`].

use std::rc::Rc;

use gpui::{px, App, Hsla, Pixels, SharedString, Window, WindowAppearance};
use gpui_kit::component::{ActiveTheme as _, Theme, ThemeConfig, ThemeMode, ThemeSet};
use granit_types::{Accent, DarkFlavour, FontConfig, ThemeChoice};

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
#[expect(
    clippy::expect_used,
    reason = "themes.json is compiled in and holds every theme named here; the theme tests load each"
)]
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

/// A Catppuccin flavour: Latte, the light one, or a dark one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavour {
    Latte,
    Dark(DarkFlavour),
}

impl Flavour {
    /// Every flavour, Latte first, then the dark ones lightest first.
    pub const ALL: [Self; 4] = [
        Self::Latte,
        Self::Dark(DarkFlavour::Frappe),
        Self::Dark(DarkFlavour::Macchiato),
        Self::Dark(DarkFlavour::Mocha),
    ];

    /// The flavour's 14 accents, in [`Accent::ALL`]'s order.
    fn accents(self) -> &'static [u32; 14] {
        match self {
            Self::Latte => &LATTE_ACCENTS,
            Self::Dark(DarkFlavour::Frappe) => &FRAPPE_ACCENTS,
            Self::Dark(DarkFlavour::Macchiato) => &MACCHIATO_ACCENTS,
            Self::Dark(DarkFlavour::Mocha) => &MOCHA_ACCENTS,
        }
    }

    /// The text on an accent as `themes.json` has it: `base` on Latte,
    /// `crust` on the dark flavours.
    fn on_accent(self) -> u32 {
        match self {
            Self::Latte => 0xeff1f5,
            Self::Dark(DarkFlavour::Frappe) => 0x232634,
            Self::Dark(DarkFlavour::Macchiato) => 0x181926,
            Self::Dark(DarkFlavour::Mocha) => 0x11111b,
        }
    }

    /// The flavour's `text`.
    fn text(self) -> u32 {
        match self {
            Self::Latte => 0x4c4f69,
            Self::Dark(DarkFlavour::Frappe) => 0xc6d0f5,
            Self::Dark(DarkFlavour::Macchiato) => 0xcad3f5,
            Self::Dark(DarkFlavour::Mocha) => 0xcdd6f4,
        }
    }
}

// The accents of the official palette (<https://catppuccin.com/palette>),
// in `Accent::ALL`'s order: rosewater, flamingo, pink, mauve, red, maroon,
// peach, yellow, green, teal, sky, sapphire, blue, lavender.
const LATTE_ACCENTS: [u32; 14] = [
    0xdc8a78, 0xdd7878, 0xea76cb, 0x8839ef, 0xd20f39, 0xe64553, 0xfe640b, 0xdf8e1d, 0x40a02b,
    0x179299, 0x04a5e5, 0x209fb5, 0x1e66f5, 0x7287fd,
];
const FRAPPE_ACCENTS: [u32; 14] = [
    0xf2d5cf, 0xeebebe, 0xf4b8e4, 0xca9ee6, 0xe78284, 0xea999c, 0xef9f76, 0xe5c890, 0xa6d189,
    0x81c8be, 0x99d1db, 0x85c1dc, 0x8caaee, 0xbabbf1,
];
const MACCHIATO_ACCENTS: [u32; 14] = [
    0xf4dbd6, 0xf0c6c6, 0xf5bde6, 0xc6a0f6, 0xed8796, 0xee99a0, 0xf5a97f, 0xeed49f, 0xa6da95,
    0x8bd5ca, 0x91d7e3, 0x7dc4e4, 0x8aadf4, 0xb7bdf8,
];
const MOCHA_ACCENTS: [u32; 14] = [
    0xf5e0dc, 0xf2cdcd, 0xf5c2e7, 0xcba6f7, 0xf38ba8, 0xeba0ac, 0xfab387, 0xf9e2af, 0xa6e3a1,
    0x94e2d5, 0x89dceb, 0x74c7ec, 0x89b4fa, 0xb4befe,
];

/// The contrast the text on the accent keeps (WCAG AA for normal text).
pub const MIN_CONTRAST: f32 = 4.5;

/// The selected row's tint of the accent in `themes.json`: `29` is 16 % (of
/// 255), [`crate::ui::accent_tint`]'s alpha.
const TINT_ALPHA_HEX: &str = "29";

/// `accent`'s colour in `flavour`, as `0xrrggbb`.
pub fn accent_rgb(accent: Accent, flavour: Flavour) -> u32 {
    // `Accent` declares its variants in `Accent::ALL`'s order, so the
    // discriminant is the index (a test checks).
    flavour.accents()[accent as usize]
}

/// The colours a miniature of a flavour is drawn with, from `themes.json`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlavourColors {
    /// The page surface.
    pub base: Hsla,
    /// The panel surface.
    pub mantle: Hsla,
    /// The border colour (`surface0`), for placeholder lines.
    pub line: Hsla,
    pub text: Hsla,
}

/// `flavour`'s own colours, whichever theme is active.
pub fn flavour_colors(flavour: Flavour) -> FlavourColors {
    let config = match flavour {
        Flavour::Latte => light_theme(),
        Flavour::Dark(dark) => dark_theme(dark),
    };
    let color = |value: &Option<SharedString>| -> Hsla {
        let hex = value.as_deref().unwrap_or("#000000");
        let rgb = u32::from_str_radix(&hex.trim_start_matches('#')[..6], 16).unwrap_or(0);
        gpui::rgb(rgb).into()
    };
    let colors = &config.colors;
    FlavourColors {
        base: color(&colors.background),
        mantle: color(&colors.sidebar),
        line: color(&colors.border),
        text: color(&colors.foreground),
    }
}

impl Flavour {
    /// The flavour's name.
    pub fn label(self) -> &'static str {
        match self {
            Flavour::Latte => "Latte",
            Flavour::Dark(dark) => dark.label(),
        }
    }

    /// The flavour the window shows now.
    pub fn current(cx: &App) -> Self {
        use gpui_kit::component::ActiveTheme as _;
        if cx.theme().is_dark() {
            Flavour::Dark(configured(cx).1)
        } else {
            Flavour::Latte
        }
    }
}

/// `accent`'s colour in `flavour`.
pub fn accent_color(accent: Accent, flavour: Flavour) -> Hsla {
    gpui::rgb(accent_rgb(accent, flavour)).into()
}

/// The text colour drawn on `accent` in `flavour` (`0xrrggbb`): the
/// flavour's `base` (Latte) or `crust` (dark) as `themes.json` has it, else
/// its `text`, else black or white, the first that keeps [`MIN_CONTRAST`]
/// against the accent. Latte's lighter accents and its blue reach it with
/// none of Latte's own colours.
pub fn accent_foreground_rgb(accent: Accent, flavour: Flavour) -> u32 {
    let background = accent_rgb(accent, flavour);
    let candidates = [flavour.on_accent(), flavour.text(), 0x000000, 0xffffff];
    candidates
        .into_iter()
        .find(|fg| contrast(*fg, background) >= MIN_CONTRAST)
        .unwrap_or_else(|| {
            // Unreachable for the palette (a test checks); pick the best.
            if contrast(0x000000, background) >= contrast(0xffffff, background) {
                0x000000
            } else {
                0xffffff
            }
        })
}

/// The WCAG contrast ratio of two `0xrrggbb` colours, from 1 to 21.
pub fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The WCAG relative luminance of a `0xrrggbb` colour.
fn luminance(rgb: u32) -> f32 {
    let channel = |shift: u32| {
        let c = ((rgb >> shift) & 0xff) as f32 / 255.;
        if c <= 0.039_28 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

/// `config` (the theme of `flavour`) with `accent` as its primary colour,
/// focus ring, links, sidebar primary and selected-row tint, and the text on
/// the primary colour from [`accent_foreground_rgb`]; the caret of text
/// fields takes the accent too. The text selection (`lavender`) is not the
/// accent and stays.
pub fn with_accent(mut config: ThemeConfig, flavour: Flavour, accent: Accent) -> ThemeConfig {
    let hex = |rgb: u32| SharedString::from(format!("#{rgb:06x}"));
    let color = hex(accent_rgb(accent, flavour));
    let foreground = hex(accent_foreground_rgb(accent, flavour));
    let colors = &mut config.colors;
    colors.primary = Some(color.clone());
    colors.ring = Some(color.clone());
    colors.link = Some(color.clone());
    colors.sidebar_primary = Some(color.clone());
    colors.caret = Some(color.clone());
    colors.list_active = Some(format!("{color}{TINT_ALPHA_HEX}").into());
    colors.primary_foreground = Some(foreground.clone());
    colors.sidebar_primary_foreground = Some(foreground);
    config
}

/// Install the themes and apply the one the config and the window's
/// appearance ask for.
///
/// Call after `gpui_kit::init`.
pub fn install(window: &mut Window, cx: &mut App) {
    sync(window, cx);
}

/// Re-apply the theme the config asks for, the window's appearance deciding
/// when it follows the system: Latte and the configured dark flavour, each
/// with the configured accent, become the Kit's light and dark theme, then
/// [`Theme::change`] loads the theme of the mode (also when the mode is
/// unchanged, so a new flavour or accent shows at once).
pub fn sync(window: &mut Window, cx: &mut App) {
    let (choice, flavour, accent) = configured(cx);
    let light = with_accent(light_theme(), Flavour::Latte, accent);
    let dark = with_accent(dark_theme(flavour), Flavour::Dark(flavour), accent);
    Theme::update(cx, |theme| {
        theme.light_theme = Rc::new(light);
        theme.dark_theme = Rc::new(dark);
    });
    Theme::change(mode_for(choice, window.appearance()), None, cx);
    apply_code_font(cx);
}

/// The monospace font the Kit's theme came with, kept so the code font
/// setting can go back to it.
struct ThemeMonoFont(SharedString);

impl gpui::Global for ThemeMonoFont {}

/// Make the cave's `code_font_family` the theme's monospace font, which
/// the editor's code, the chat's code blocks and every other monospaced
/// text draw with; `monospace` (or nothing) is the theme's own.
fn apply_code_font(cx: &mut App) {
    if !cx.has_global::<ThemeMonoFont>() {
        let own = cx.theme().mono_font_family.clone();
        cx.set_global(ThemeMonoFont(own));
    }
    let configured = if cx.has_global::<Host>() {
        Host::core(cx).lock_config().code_font_family.clone()
    } else {
        String::new()
    };
    let family = match configured.trim() {
        "" | MONO_FONT | "ui-monospace" => cx.global::<ThemeMonoFont>().0.clone(),
        family => SharedString::from(family.to_string()),
    };
    if cx.theme().mono_font_family != family {
        Theme::global_mut(cx).mono_font_family = family;
    }
}

/// The open cave's theme choice, dark flavour and accent (following the
/// system with the defaults before the host is set up).
fn configured(cx: &App) -> (ThemeChoice, DarkFlavour, Accent) {
    if cx.has_global::<Host>() {
        let core = Host::core(cx);
        let config = core.lock_config();
        (config.theme_choice(), config.dark_flavour, config.accent)
    } else {
        (
            ThemeChoice::System,
            DarkFlavour::default(),
            Accent::default(),
        )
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

    /// The flavour's theme config as parsed from `themes.json`.
    fn embedded(flavour: Flavour) -> ThemeConfig {
        match flavour {
            Flavour::Latte => light_theme(),
            Flavour::Dark(dark) => dark_theme(dark),
        }
    }

    #[test]
    fn mauve_and_blue_are_the_official_palettes() {
        // From https://catppuccin.com/palette.
        let expected = [
            (Flavour::Latte, 0x8839ef, 0x1e66f5),
            (Flavour::Dark(DarkFlavour::Frappe), 0xca9ee6, 0x8caaee),
            (Flavour::Dark(DarkFlavour::Macchiato), 0xc6a0f6, 0x8aadf4),
            (Flavour::Dark(DarkFlavour::Mocha), 0xcba6f7, 0x89b4fa),
        ];
        for (flavour, mauve, blue) in expected {
            assert_eq!(accent_rgb(Accent::Mauve, flavour), mauve, "{flavour:?}");
            assert_eq!(accent_rgb(Accent::Blue, flavour), blue, "{flavour:?}");
        }
        assert_eq!(
            accent_color(Accent::Blue, Flavour::Latte),
            gpui::rgb(0x1e66f5).into()
        );
        // A few more, one per flavour.
        assert_eq!(accent_rgb(Accent::Yellow, Flavour::Latte), 0xdf8e1d);
        assert_eq!(
            accent_rgb(Accent::Rosewater, Flavour::Dark(DarkFlavour::Frappe)),
            0xf2d5cf
        );
        assert_eq!(
            accent_rgb(Accent::Teal, Flavour::Dark(DarkFlavour::Macchiato)),
            0x8bd5ca
        );
        assert_eq!(
            accent_rgb(Accent::Lavender, Flavour::Dark(DarkFlavour::Mocha)),
            0xb4befe
        );
    }

    #[test]
    fn an_accent_indexes_the_palette_in_its_listed_order() {
        for (index, accent) in Accent::ALL.into_iter().enumerate() {
            assert_eq!(accent as usize, index, "{accent:?}");
        }
    }

    #[test]
    fn the_accents_of_a_flavour_are_distinct() {
        for flavour in Flavour::ALL {
            let mut colours = flavour.accents().to_vec();
            colours.sort();
            colours.dedup();
            assert_eq!(colours.len(), 14, "{flavour:?}");
        }
    }

    #[test]
    fn mauve_leaves_the_embedded_themes_unchanged() {
        for flavour in Flavour::ALL {
            let plain = embedded(flavour).colors;
            let accented = with_accent(embedded(flavour), flavour, Accent::Mauve).colors;
            assert_eq!(accented.primary, plain.primary, "{flavour:?}");
            assert_eq!(accented.ring, plain.ring, "{flavour:?}");
            assert_eq!(accented.link, plain.link, "{flavour:?}");
            assert_eq!(accented.sidebar_primary, plain.sidebar_primary);
            assert_eq!(accented.list_active, plain.list_active, "{flavour:?}");
            assert_eq!(accented.primary_foreground, plain.primary_foreground);
            assert_eq!(
                accented.sidebar_primary_foreground,
                plain.sidebar_primary_foreground
            );
        }
    }

    #[test]
    fn an_accent_patches_the_accent_keys_only() {
        let flavour = Flavour::Dark(DarkFlavour::Mocha);
        let plain = embedded(flavour).colors;
        let blue = with_accent(embedded(flavour), flavour, Accent::Blue).colors;
        let hex = Some(SharedString::from("#89b4fa"));
        assert_eq!(blue.primary, hex);
        assert_eq!(blue.ring, hex);
        assert_eq!(blue.link, hex);
        assert_eq!(blue.sidebar_primary, hex);
        assert_eq!(blue.list_active.as_deref(), Some("#89b4fa29"));
        assert_eq!(blue.primary_foreground.as_deref(), Some("#11111b"));
        assert_eq!(blue.caret, hex);
        assert_eq!(blue.selection, plain.selection);
        assert_eq!(blue.danger, plain.danger);
        assert_eq!(blue.background, plain.background);
    }

    #[test]
    fn the_text_on_every_accent_keeps_its_contrast() {
        for flavour in Flavour::ALL {
            for accent in Accent::ALL {
                let background = accent_rgb(accent, flavour);
                let foreground = accent_foreground_rgb(accent, flavour);
                let ratio = contrast(foreground, background);
                assert!(
                    ratio >= MIN_CONTRAST,
                    "{accent:?} in {flavour:?}: {foreground:06x} on {background:06x} is {ratio:.2}"
                );
            }
            // The dark flavours keep `crust` on every accent, as today.
            if flavour != Flavour::Latte {
                for accent in Accent::ALL {
                    assert_eq!(accent_foreground_rgb(accent, flavour), flavour.on_accent());
                }
            }
        }
        // Latte keeps `base` where it reads, as on mauve today.
        assert_eq!(
            accent_foreground_rgb(Accent::Mauve, Flavour::Latte),
            0xeff1f5
        );
    }

    /// Code sits on the panel surface (mantle): every token colour of every
    /// flavour must read on it. Latte's official yellow, peach, sky, pink
    /// and green do not reach 3:1 on a light surface, so `themes.json`
    /// holds darker shades of the same hues for Latte's tokens.
    #[test]
    fn code_token_colours_read_on_the_code_surface_in_every_flavour() {
        let rgb = |hex: &str| u32::from_str_radix(&hex.trim_start_matches('#')[..6], 16).unwrap();
        let set: serde_json::Value = serde_json::from_str(THEMES).unwrap();
        for theme in set["themes"].as_array().unwrap() {
            let name = theme["name"].as_str().unwrap();
            // The key `ui::surface_panel` reads, which is where code is drawn.
            let mantle = rgb(theme["colors"]["sidebar.background"].as_str().unwrap());
            let syntax = theme["highlight"]["syntax"].as_object().unwrap();
            assert!(syntax.len() >= 20, "{name} has its syntax palette");
            for (token, style) in syntax {
                let color = rgb(style["color"].as_str().unwrap());
                let ratio = contrast(color, mantle);
                assert!(
                    ratio >= 3.,
                    "{name}: {token} is {ratio:.2}:1 on the code surface"
                );
            }
        }
    }

    #[test]
    fn contrast_matches_wcag() {
        assert!((contrast(0x000000, 0xffffff) - 21.).abs() < 0.01);
        assert!((contrast(0x777777, 0x777777) - 1.).abs() < 0.001);
        // #767676 on white is the well-known 4.54:1.
        assert!((contrast(0x767676, 0xffffff) - 4.54).abs() < 0.01);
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
