//! The cave's configuration ([`AppConfig`], stored in `.granit/config.yml`)
//! and the look settings in it: the theme mode, the dark flavour, the
//! accent, the font and size settings, the sidebar and panel state.
//!
//! The file format is a contract with existing caves: every field has a
//! serde default so an older file loads, fields only the Tauri app used are
//! kept, and the enum settings read an unknown stored value as their default
//! (through their `From<&str>`) rather than failing the load.

use crate::AgentConfig;
use serde::{Deserialize, Serialize};

fn default_theme() -> String {
    ThemeChoice::System.config_value().to_string()
}

/// The theme mode the GPUI app shows: Catppuccin Latte (light), the
/// configured dark flavour ([`AppConfig::dark_flavour`]), or whichever matches
/// the system appearance.
///
/// It is read from [`AppConfig::theme`], which keeps the free-form name the
/// Tauri app writes (a DaisyUI or community theme id). Reading never fails
/// and never changes the stored name: known dark themes read as
/// [`ThemeChoice::Dark`], known light ones as [`ThemeChoice::Light`], and a
/// name that says neither as [`ThemeChoice::System`]. Choosing a theme writes
/// [`ThemeChoice::config_value`], which the Tauri app also accepts: DaisyUI's
/// built-in `light` and `dark`, and `system`, which no theme is named after,
/// so the web view falls back to DaisyUI's `prefers-color-scheme` themes and
/// follows the system too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeChoice {
    /// Follow the system appearance.
    #[default]
    System,
    Light,
    Dark,
}

/// DaisyUI and community theme ids the Tauri app offers with a dark palette.
const DARK_THEMES: &[&str] = &[
    "dark",
    "synthwave",
    "halloween",
    "forest",
    "black",
    "luxury",
    "dracula",
    "business",
    "night",
    "coffee",
    "dim",
    "sunset",
    "abyss",
    "catppuccin-frappe",
    "catppuccin-macchiato",
    "catppuccin-mocha",
    "frappe",
    "macchiato",
    "mocha",
    "gruvbox-dark",
    "tokyo-night",
    "rose-pine-moon",
    "one-dark",
];

/// DaisyUI and community theme ids the Tauri app offers with a light palette.
const LIGHT_THEMES: &[&str] = &[
    "light",
    "cupcake",
    "bumblebee",
    "emerald",
    "corporate",
    "retro",
    "cyberpunk",
    "valentine",
    "garden",
    "aqua",
    "lofi",
    "pastel",
    "fantasy",
    "wireframe",
    "cmyk",
    "autumn",
    "acid",
    "lemonade",
    "winter",
    "nord",
    "caramellatte",
    "silk",
    "catppuccin-latte",
    "latte",
    "gruvbox-light",
    "rose-pine-dawn",
];

impl ThemeChoice {
    /// Every choice, in the order the settings offer them.
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    /// The name stored for this choice, one the Tauri app also accepts.
    pub fn config_value(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// What the settings call this choice.
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

impl From<&str> for ThemeChoice {
    /// Read a stored theme name. Never fails: an unknown name follows the
    /// system unless it says "dark" or "light".
    fn from(theme: &str) -> Self {
        let theme = theme.trim().to_ascii_lowercase();
        if DARK_THEMES.contains(&theme.as_str()) {
            Self::Dark
        } else if LIGHT_THEMES.contains(&theme.as_str()) {
            Self::Light
        } else if theme.contains("dark") {
            Self::Dark
        } else if theme.contains("light") {
            Self::Light
        } else {
            Self::System
        }
    }
}

/// The Catppuccin flavour that [`ThemeChoice::Dark`] (and
/// [`ThemeChoice::System`] in a dark appearance) shows, stored in
/// [`AppConfig::dark_flavour`]. Latte is the only light flavour.
///
/// It is stored as [`DarkFlavour::config_value`]; a stored value that is not
/// one of those (or not a string) reads as the default, Frappé, the one dark
/// theme before flavours could be chosen, so loading a config never fails on
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DarkFlavour {
    #[default]
    Frappe,
    Macchiato,
    Mocha,
}

impl DarkFlavour {
    /// Every flavour, lightest first, in the order the settings offer them.
    pub const ALL: [Self; 3] = [Self::Frappe, Self::Macchiato, Self::Mocha];

    /// The value stored in the config.
    pub fn config_value(self) -> &'static str {
        match self {
            Self::Frappe => "frappe",
            Self::Macchiato => "macchiato",
            Self::Mocha => "mocha",
        }
    }

    /// What the settings call this flavour.
    pub fn label(self) -> &'static str {
        match self {
            Self::Frappe => "Frappé",
            Self::Macchiato => "Macchiato",
            Self::Mocha => "Mocha",
        }
    }
}

impl From<&str> for DarkFlavour {
    /// Read a stored value: one of the [`DarkFlavour::config_value`]s
    /// (ignoring case and surrounding space), else the default.
    fn from(value: &str) -> Self {
        let value = value.trim();
        Self::ALL
            .into_iter()
            .find(|flavour| flavour.config_value().eq_ignore_ascii_case(value))
            .unwrap_or_default()
    }
}

impl Serialize for DarkFlavour {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.config_value())
    }
}

impl<'de> Deserialize<'de> for DarkFlavour {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        /// A string, or anything else (which reads as the default).
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Stored {
            Name(String),
            Other(serde::de::IgnoredAny),
        }
        Ok(match Stored::deserialize(deserializer)? {
            Stored::Name(name) => Self::from(name.as_str()),
            Stored::Other(_) => Self::default(),
        })
    }
}

/// The Catppuccin accent colour the app uses for links, the selected row,
/// primary buttons and focus rings, stored in [`AppConfig::accent`]. Each
/// flavour has its own shade of every accent (the GPUI app's `theme.rs` holds
/// the palette).
///
/// It is stored as [`Accent::config_value`]; a stored value that is not one
/// of those (or not a string) reads as the default, Mauve, the accent before
/// one could be chosen, so loading a config never fails on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Accent {
    Rosewater,
    Flamingo,
    Pink,
    #[default]
    Mauve,
    Red,
    Maroon,
    Peach,
    Yellow,
    Green,
    Teal,
    Sky,
    Sapphire,
    Blue,
    Lavender,
}

impl Accent {
    /// Every accent, in the palette's order, as the settings offer them.
    pub const ALL: [Self; 14] = [
        Self::Rosewater,
        Self::Flamingo,
        Self::Pink,
        Self::Mauve,
        Self::Red,
        Self::Maroon,
        Self::Peach,
        Self::Yellow,
        Self::Green,
        Self::Teal,
        Self::Sky,
        Self::Sapphire,
        Self::Blue,
        Self::Lavender,
    ];

    /// The value stored in the config: the palette's lowercase name.
    pub fn config_value(self) -> &'static str {
        match self {
            Self::Rosewater => "rosewater",
            Self::Flamingo => "flamingo",
            Self::Pink => "pink",
            Self::Mauve => "mauve",
            Self::Red => "red",
            Self::Maroon => "maroon",
            Self::Peach => "peach",
            Self::Yellow => "yellow",
            Self::Green => "green",
            Self::Teal => "teal",
            Self::Sky => "sky",
            Self::Sapphire => "sapphire",
            Self::Blue => "blue",
            Self::Lavender => "lavender",
        }
    }

    /// What the settings call this accent.
    pub fn label(self) -> &'static str {
        match self {
            Self::Rosewater => "Rosewater",
            Self::Flamingo => "Flamingo",
            Self::Pink => "Pink",
            Self::Mauve => "Mauve",
            Self::Red => "Red",
            Self::Maroon => "Maroon",
            Self::Peach => "Peach",
            Self::Yellow => "Yellow",
            Self::Green => "Green",
            Self::Teal => "Teal",
            Self::Sky => "Sky",
            Self::Sapphire => "Sapphire",
            Self::Blue => "Blue",
            Self::Lavender => "Lavender",
        }
    }
}

impl From<&str> for Accent {
    /// Read a stored value: one of the [`Accent::config_value`]s (ignoring
    /// case and surrounding space), else the default.
    fn from(value: &str) -> Self {
        let value = value.trim();
        Self::ALL
            .into_iter()
            .find(|accent| accent.config_value().eq_ignore_ascii_case(value))
            .unwrap_or_default()
    }
}

impl Serialize for Accent {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.config_value())
    }
}

impl<'de> Deserialize<'de> for Accent {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        /// A string, or anything else (which reads as the default).
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Stored {
            Name(String),
            Other(serde::de::IgnoredAny),
        }
        Ok(match Stored::deserialize(deserializer)? {
            Stored::Name(name) => Self::from(name.as_str()),
            Stored::Other(_) => Self::default(),
        })
    }
}

fn default_daily_note_folder() -> String {
    "Daily".to_string()
}

/// The sidebar's state: visibility, width and whether its calendar is
/// unfolded.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SidebarConfig {
    pub visible: bool,
    pub width: u16,
    /// Whether the calendar shows its month grid (`false`: folded to its
    /// header row). Missing in caves written before it existed.
    #[serde(default = "default_true")]
    pub calendar_visible: bool,
}

/// Shown, 320 px wide, with the calendar unfolded.
impl Default for SidebarConfig {
    fn default() -> Self {
        Self {
            visible: true,
            width: 320,
            calendar_visible: true,
        }
    }
}

fn default_true() -> bool {
    true
}

/// A side panel's state (visibility + width): the chat panel's.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PanelConfig {
    pub visible: bool,
    pub width: u16,
}

/// The chat panel's default: hidden, 320 px wide.
impl Default for PanelConfig {
    fn default() -> Self {
        Self {
            visible: false,
            width: 320,
        }
    }
}

/// Font configuration for a UI area.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FontConfig {
    pub font_family: String,
    pub font_size: u8,
}

impl FontConfig {
    pub fn markdown_default() -> Self {
        Self {
            font_family: "monospace".to_string(),
            font_size: 14,
        }
    }

    pub fn reading_default() -> Self {
        Self {
            font_family: "sans-serif".to_string(),
            font_size: 16,
        }
    }

    pub fn agent_default() -> Self {
        Self {
            font_family: "sans-serif".to_string(),
            font_size: 14,
        }
    }
}

/// The cave's configuration, stored in `.granit/config.yml`. Fields only the
/// former Tauri app used (`markdown_font`, free-form theme names) are kept so
/// existing caves load and save unchanged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub agent: AgentConfig,
    #[serde(default = "FontConfig::markdown_default")]
    pub markdown_font: FontConfig,
    #[serde(default = "FontConfig::reading_default")]
    pub reading_font: FontConfig,
    #[serde(default = "FontConfig::agent_default")]
    pub agent_font: FontConfig,
    #[serde(default)]
    pub sidebar: SidebarConfig,
    #[serde(default)]
    pub agent_panel: PanelConfig,
    /// Active theme id: a DaisyUI or community theme id from the Tauri app
    /// (e.g. "dracula", "catppuccin-mocha"), or "system". The GPUI app reads
    /// it through [`AppConfig::theme_choice`].
    #[serde(default = "default_theme")]
    pub theme: String,
    /// The dark flavour the dark mode shows (default Frappé).
    #[serde(default)]
    pub dark_flavour: DarkFlavour,
    /// The accent colour of every flavour (default Mauve).
    #[serde(default)]
    pub accent: Accent,
    /// The size in px of the icons of the icon buttons (the sidebar's and
    /// the note's headers, the panels' own buttons), within [`ICON_SIZE`];
    /// read it through [`AppConfig::icon_size`].
    #[serde(default = "default_icon_size")]
    pub icon_size: u8,
    /// The size in px of the icons of the rail at the window's edge, within
    /// [`RAIL_ICON_SIZE`]; read it through [`AppConfig::rail_icon_size`].
    #[serde(default = "default_rail_icon_size")]
    pub rail_icon_size: u8,
    /// The text size in px of the sidebar's rows (the note tree, templates,
    /// favorites, …), within [`SIDEBAR_ITEM_SIZE`]; a row's icon and height
    /// follow it. Read it through [`AppConfig::sidebar_item_size`].
    #[serde(default = "default_sidebar_item_size")]
    pub sidebar_item_size: u8,
    /// The font family of code (inline code, code blocks, and everything
    /// else the app draws monospaced): an installed family, or `monospace`
    /// (the default) for the theme's own.
    #[serde(default = "default_code_font_family")]
    pub code_font_family: String,
    /// Folder name/path (relative to cave root) where daily notes are stored.
    #[serde(default = "default_daily_note_folder")]
    pub daily_note_folder: String,
    /// Optional template slug used when creating a new daily note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_note_template_slug: Option<String>,
    /// The folder (relative to the cave root) pasted and dropped images are
    /// saved in; unset, an image goes beside its note. Stored as typed;
    /// read it through [`AppConfig::images_folder`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images_folder: Option<String>,
    /// Cloud backup settings (backend URL and API key).
    #[serde(default)]
    pub backup: crate::BackupConfig,
    /// The currently open cave path, if any. Runtime-only in backend persistence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_cave: Option<String>,
}

/// The sizes a size setting can take, in px.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SizeRange {
    pub min: u8,
    pub default: u8,
    pub max: u8,
}

impl SizeRange {
    /// `size` within the range (a hand-edited value outside it reads as
    /// the nearest end).
    pub fn clamp(self, size: u8) -> u8 {
        size.clamp(self.min, self.max)
    }
}

/// The range of [`AppConfig::icon_size`].
pub const ICON_SIZE: SizeRange = SizeRange {
    min: 14,
    default: 16,
    max: 24,
};
/// The range of [`AppConfig::rail_icon_size`].
pub const RAIL_ICON_SIZE: SizeRange = SizeRange {
    min: 14,
    default: 16,
    max: 28,
};
/// The range of [`AppConfig::sidebar_item_size`].
pub const SIDEBAR_ITEM_SIZE: SizeRange = SizeRange {
    min: 11,
    default: 13,
    max: 18,
};

fn default_code_font_family() -> String {
    "monospace".to_string()
}

fn default_icon_size() -> u8 {
    ICON_SIZE.default
}

fn default_rail_icon_size() -> u8 {
    RAIL_ICON_SIZE.default
}

fn default_sidebar_item_size() -> u8 {
    SIDEBAR_ITEM_SIZE.default
}

impl AppConfig {
    /// The icon size of the icon buttons in px, within its range.
    pub fn icon_size(&self) -> u8 {
        ICON_SIZE.clamp(self.icon_size)
    }

    /// The icon size of the rail in px, within its range.
    pub fn rail_icon_size(&self) -> u8 {
        RAIL_ICON_SIZE.clamp(self.rail_icon_size)
    }

    /// The text size of the sidebar's rows in px, within its range.
    pub fn sidebar_item_size(&self) -> u8 {
        SIDEBAR_ITEM_SIZE.clamp(self.sidebar_item_size)
    }

    /// The images folder as a cave-relative path, normalized by
    /// [`folder_setting`] (`./Images/` is `Images`); `None` when unset or
    /// nothing is left, so never the cave root.
    pub fn images_folder(&self) -> Option<String> {
        folder_setting(self.images_folder.as_deref())
    }
}

/// A folder setting (the brain folder, the images folder) as a
/// cave-relative path: split on `/` or `\`, each part trimmed of
/// whitespace, empty and `.` parts dropped, joined with `/`; `None` when
/// unset or nothing is left, so a setting never names the cave root.
pub fn folder_setting(stored: Option<&str>) -> Option<String> {
    let parts: Vec<&str> = stored?
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            agent: AgentConfig::default(),
            markdown_font: FontConfig::markdown_default(),
            reading_font: FontConfig::reading_default(),
            agent_font: FontConfig::agent_default(),
            sidebar: SidebarConfig::default(),
            agent_panel: PanelConfig::default(),
            theme: default_theme(),
            dark_flavour: DarkFlavour::default(),
            accent: Accent::default(),
            icon_size: ICON_SIZE.default,
            rail_icon_size: RAIL_ICON_SIZE.default,
            sidebar_item_size: SIDEBAR_ITEM_SIZE.default,
            code_font_family: default_code_font_family(),
            daily_note_folder: "Daily".to_string(),
            daily_note_template_slug: None,
            images_folder: None,
            backup: crate::BackupConfig::default(),
            active_cave: None,
        }
    }
}

impl AppConfig {
    /// The theme to show, read from [`AppConfig::theme`].
    pub fn theme_choice(&self) -> ThemeChoice {
        ThemeChoice::from(self.theme.as_str())
    }

    /// Choose `choice`. A choice equal to what the stored name reads as
    /// keeps that name, so an unchanged pick never rewrites a Tauri theme.
    pub fn set_theme_choice(&mut self, choice: ThemeChoice) {
        if self.theme_choice() != choice {
            self.theme = choice.config_value().to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProviderConfig, Secret};

    #[test]
    fn the_size_settings_default_and_stay_in_range() {
        let config = AppConfig::default();
        assert_eq!(config.icon_size(), 16);
        assert_eq!(config.rail_icon_size(), 16);
        assert_eq!(config.sidebar_item_size(), 13);
        // A cave written before the settings existed.
        let config: AppConfig = serde_yml::from_str("theme: dark\n").unwrap();
        assert_eq!(
            (
                config.icon_size(),
                config.rail_icon_size(),
                config.sidebar_item_size()
            ),
            (16, 16, 13)
        );
        let config: AppConfig =
            serde_yml::from_str("icon_size: 20\nrail_icon_size: 24\nsidebar_item_size: 15\n")
                .unwrap();
        assert_eq!(
            (
                config.icon_size(),
                config.rail_icon_size(),
                config.sidebar_item_size()
            ),
            (20, 24, 15)
        );
        // A hand-edited size outside its range reads as the nearest end.
        let config: AppConfig =
            serde_yml::from_str("icon_size: 200\nrail_icon_size: 2\nsidebar_item_size: 99\n")
                .unwrap();
        assert_eq!(
            (
                config.icon_size(),
                config.rail_icon_size(),
                config.sidebar_item_size()
            ),
            (ICON_SIZE.max, RAIL_ICON_SIZE.min, SIDEBAR_ITEM_SIZE.max)
        );
    }

    #[test]
    fn the_default_config_has_one_ollama_provider_and_the_system_theme() {
        let config = AppConfig::default();
        assert_eq!(config.agent.providers.len(), 1);
        assert!(matches!(
            config.agent.providers[0].provider,
            ProviderConfig::Ollama { .. }
        ));
        assert_eq!(config.theme, "system");
        assert_eq!(config.theme_choice(), ThemeChoice::System);
        assert_eq!(config.daily_note_folder, "Daily");
        assert!(config.daily_note_template_slug.is_none());
    }

    #[test]
    fn an_empty_mapping_reads_as_the_default_config() {
        // serde_yml 0.0.13 rejects fully empty documents, so an empty mapping
        // is the minimal input; empty-file handling lives in Cave::load_config.
        let config: AppConfig = serde_yml::from_str("{}").unwrap();
        assert_eq!(config.theme, "system");
        assert_eq!(config.daily_note_folder, "Daily");
        assert_eq!(config.markdown_font, FontConfig::markdown_default());
        assert!(config.daily_note_template_slug.is_none());
        assert!(config.active_cave.is_none());
    }

    #[test]
    fn a_partial_config_overrides_only_the_fields_it_sets() {
        let yaml = "theme: catppuccin-mocha\n";
        let config: AppConfig = serde_yml::from_str(yaml).unwrap();
        assert_eq!(config.theme, "catppuccin-mocha");
        assert_eq!(config.daily_note_folder, "Daily");
        assert!(config.daily_note_template_slug.is_none());
        assert_eq!(config.agent.max_history, 100);
    }

    #[test]
    fn a_legacy_recent_caves_field_is_ignored() {
        let yaml = "recent_caves:\n  - /old/cave\ntheme: latte\n";
        let config: AppConfig = serde_yml::from_str(yaml).unwrap();
        assert_eq!(config.theme, "latte");
        assert_eq!(config.daily_note_folder, "Daily");
        assert!(config.daily_note_template_slug.is_none());
        assert!(config.active_cave.is_none());
    }

    #[test]
    fn a_configured_provider_is_read_with_defaults_beside_it() {
        let yaml = "agent:\n  providers:\n    - provider: anthropic\n      api_key: sk-test\n";
        let config: AppConfig = serde_yml::from_str(yaml).unwrap();
        assert!(matches!(
            config.agent.providers[0].provider,
            ProviderConfig::Anthropic { .. }
        ));
        assert_eq!(config.agent.max_history, 100);
    }

    #[test]
    fn missing_font_keys_read_as_the_default_fonts() {
        let yaml = "agent:\n  selected_provider: 0\n";
        let config: AppConfig = serde_yml::from_str(yaml).unwrap();
        assert_eq!(config.markdown_font, FontConfig::markdown_default());
        assert_eq!(config.reading_font, FontConfig::reading_default());
        assert_eq!(config.agent_font, FontConfig::agent_default());
    }

    #[test]
    fn an_unset_active_cave_is_not_written() {
        let yaml = serde_yml::to_string(&AppConfig::default()).unwrap();
        assert!(!yaml.contains("active_cave"));
    }

    #[test]
    fn daisyui_theme_names_map_to_the_nearest_catppuccin_flavour() {
        for dark in [
            "dark",
            "dracula",
            "catppuccin-mocha",
            "tokyo-night",
            "my-dark-theme",
        ] {
            assert_eq!(ThemeChoice::from(dark), ThemeChoice::Dark, "{dark}");
        }
        for light in ["light", "cupcake", "catppuccin-latte", "latte", "Nord"] {
            assert_eq!(ThemeChoice::from(light), ThemeChoice::Light, "{light}");
        }
        for system in ["system", "default", "", "no-such-theme"] {
            assert_eq!(ThemeChoice::from(system), ThemeChoice::System, "{system}");
        }
    }

    #[test]
    fn reading_a_daisyui_theme_keeps_its_name() {
        let config: AppConfig = serde_yml::from_str("theme: dracula\n").unwrap();
        assert_eq!(config.theme_choice(), ThemeChoice::Dark);
        let yaml = serde_yml::to_string(&config).unwrap();
        assert!(yaml.contains("theme: dracula"), "{yaml}");
    }

    #[test]
    fn choosing_a_theme_writes_a_name_the_tauri_app_accepts() {
        let mut config: AppConfig = serde_yml::from_str("theme: dracula\n").unwrap();
        // Re-picking what the name reads as keeps it.
        config.set_theme_choice(ThemeChoice::Dark);
        assert_eq!(config.theme, "dracula");

        for (choice, stored) in [
            (ThemeChoice::Light, "light"),
            (ThemeChoice::System, "system"),
            (ThemeChoice::Dark, "dark"),
        ] {
            config.set_theme_choice(choice);
            assert_eq!(config.theme, stored);
            let yaml = serde_yml::to_string(&config).unwrap();
            let back: AppConfig = serde_yml::from_str(&yaml).unwrap();
            assert_eq!(back.theme_choice(), choice);
            assert_eq!(back, config);
        }
    }

    #[test]
    fn a_full_config_round_trips_through_yaml() {
        let mut config = AppConfig {
            theme: "light".into(),
            daily_note_folder: "Journal".into(),
            daily_note_template_slug: Some("day".into()),
            markdown_font: FontConfig {
                font_family: "Iosevka".into(),
                font_size: 15,
            },
            ..AppConfig::default()
        };
        config.agent.max_turns = 3;
        config.agent.rag.embedding_model = Some("BGESmallENV15".into());
        config.agent.tool_config.web_search.api_key = Some(Secret::from("BSA-key".to_string()));
        config.agent.disabled_tools = vec!["web_fetch".into()];

        let yaml = serde_yml::to_string(&config).unwrap();
        let back: AppConfig = serde_yml::from_str(&yaml).unwrap();
        assert_eq!(back, config);
    }

    /// A config with every key set, as `.granit/config.yml` held it before
    /// the keys became [`crate::Secret`]s.
    const CONFIG_WITH_KEYS: &str = "\
agent:
  providers:
    - provider: anthropic
      api_key: sk-ant-old
    - name: Local
      provider: openai
      api_key: sk-local-old
      base_url: \"http://localhost:1234/v1\"
  tool_config:
    web_search:
      api_key: BSA-old
backup:
  backend_url: \"https://backup.example.com\"
  api_key: grnt_old
";

    #[test]
    fn debug_output_holds_no_key() {
        let config: AppConfig = serde_yml::from_str(CONFIG_WITH_KEYS).unwrap();
        let debug = format!("{config:?}");
        for key in ["sk-ant-old", "sk-local-old", "BSA-old", "grnt_old"] {
            assert!(!debug.contains(key), "{key} printed in {debug}");
        }
        assert!(debug.contains("[redacted]"), "{debug}");
    }

    #[test]
    fn keys_written_before_secrets_load_and_save_unchanged() {
        let config: AppConfig = serde_yml::from_str(CONFIG_WITH_KEYS).unwrap();
        assert_eq!(
            config.agent.providers[0]
                .provider
                .api_key()
                .map(Secret::expose),
            Some("sk-ant-old")
        );
        assert_eq!(config.backup.api_key.expose(), "grnt_old");

        let written = serde_yml::to_string(&config).unwrap();
        for fragment in [
            "  providers:\n    - provider: anthropic\n      api_key: sk-ant-old\n    - name: Local\n      provider: openai\n      api_key: sk-local-old\n      base_url: \"http://localhost:1234/v1\"\n",
            "    web_search:\n      api_key: BSA-old\n",
            "backup:\n  backend_url: \"https://backup.example.com\"\n  api_key: grnt_old",
        ] {
            assert!(written.contains(fragment), "{fragment:?} not in {written}");
        }
    }

    #[test]
    fn a_sidebar_without_calendar_visible_shows_the_calendar() {
        let config: AppConfig =
            serde_yml::from_str("sidebar:\n  visible: false\n  width: 400\n").unwrap();
        assert!(config.sidebar.calendar_visible);
        assert!(!config.sidebar.visible);
        assert!(AppConfig::default().sidebar.calendar_visible);

        let mut folded = AppConfig::default();
        folded.sidebar.calendar_visible = false;
        let yaml = serde_yml::to_string(&folded).unwrap();
        assert!(yaml.contains("calendar_visible: false"), "{yaml}");
        let back: AppConfig = serde_yml::from_str(&yaml).unwrap();
        assert_eq!(back, folded);
        // Only the sidebar has a calendar.
        assert_eq!(yaml.matches("calendar_visible").count(), 1, "{yaml}");
    }

    #[test]
    fn missing_sidebar_and_chat_panel_keys_read_as_their_defaults_and_save_unchanged() {
        let config: AppConfig = serde_yml::from_str("theme: dark\n").unwrap();
        assert_eq!(
            config.sidebar,
            SidebarConfig {
                visible: true,
                width: 320,
                calendar_visible: true,
            }
        );
        assert_eq!(
            config.agent_panel,
            PanelConfig {
                visible: false,
                width: 320,
            }
        );
        let yaml = serde_yml::to_string(&config).unwrap();
        for fragment in [
            "sidebar:\n  visible: true\n  width: 320\n  calendar_visible: true\n",
            "agent_panel:\n  visible: false\n  width: 320\n",
        ] {
            assert!(yaml.contains(fragment), "{fragment:?} not in {yaml}");
        }
        assert_eq!(serde_yml::from_str::<AppConfig>(&yaml).unwrap(), config);

        let stored: AppConfig =
            serde_yml::from_str("agent_panel:\n  visible: true\n  width: 480\n").unwrap();
        assert_eq!(
            stored.agent_panel,
            PanelConfig {
                visible: true,
                width: 480,
            }
        );
    }

    #[test]
    fn a_config_without_dark_flavour_reads_as_frappe() {
        let config: AppConfig = serde_yml::from_str("theme: dark\n").unwrap();
        assert_eq!(config.dark_flavour, DarkFlavour::Frappe);
        assert_eq!(AppConfig::default().dark_flavour, DarkFlavour::Frappe);
    }

    #[test]
    fn every_dark_flavour_round_trips_through_yaml() {
        for flavour in DarkFlavour::ALL {
            let config = AppConfig {
                dark_flavour: flavour,
                ..AppConfig::default()
            };
            let yaml = serde_yml::to_string(&config).unwrap();
            assert!(
                yaml.contains(&format!("dark_flavour: {}", flavour.config_value())),
                "{yaml}"
            );
            let back: AppConfig = serde_yml::from_str(&yaml).unwrap();
            assert_eq!(back, config);
        }
    }

    #[test]
    fn an_unknown_dark_flavour_reads_as_the_default() {
        for yaml in [
            "dark_flavour: espresso\n",
            "dark_flavour: 3\n",
            "dark_flavour: [mocha]\n",
            "dark_flavour:\n",
        ] {
            let config: AppConfig = serde_yml::from_str(yaml).unwrap();
            assert_eq!(config.dark_flavour, DarkFlavour::Frappe, "{yaml}");
        }
        let config: AppConfig = serde_yml::from_str("dark_flavour: \" Mocha \"\n").unwrap();
        assert_eq!(config.dark_flavour, DarkFlavour::Mocha);
    }

    #[test]
    fn a_config_without_accent_reads_as_mauve() {
        let config: AppConfig = serde_yml::from_str("theme: dark\n").unwrap();
        assert_eq!(config.accent, Accent::Mauve);
        assert_eq!(AppConfig::default().accent, Accent::Mauve);
    }

    #[test]
    fn every_accent_round_trips_through_yaml() {
        for accent in Accent::ALL {
            let config = AppConfig {
                accent,
                ..AppConfig::default()
            };
            let yaml = serde_yml::to_string(&config).unwrap();
            assert!(
                yaml.contains(&format!("accent: {}", accent.config_value())),
                "{yaml}"
            );
            let back: AppConfig = serde_yml::from_str(&yaml).unwrap();
            assert_eq!(back, config);
        }
    }

    #[test]
    fn an_unknown_accent_reads_as_the_default() {
        for yaml in [
            "accent: purple\n",
            "accent: 7\n",
            "accent: [blue]\n",
            "accent:\n",
        ] {
            let config: AppConfig = serde_yml::from_str(yaml).unwrap();
            assert_eq!(config.accent, Accent::Mauve, "{yaml}");
        }
        let config: AppConfig = serde_yml::from_str("accent: \" Blue \"\n").unwrap();
        assert_eq!(config.accent, Accent::Blue);
    }

    #[test]
    fn every_accent_has_its_own_value_and_label() {
        let mut values: Vec<_> = Accent::ALL.iter().map(|a| a.config_value()).collect();
        values.sort();
        values.dedup();
        assert_eq!(values.len(), 14);
        for accent in Accent::ALL {
            assert_eq!(Accent::from(accent.config_value()), accent);
            assert!(accent.label().eq_ignore_ascii_case(accent.config_value()));
        }
    }

    #[test]
    fn a_tauri_mocha_theme_does_not_choose_the_flavour() {
        let config: AppConfig = serde_yml::from_str("theme: catppuccin-mocha\n").unwrap();
        assert_eq!(config.theme_choice(), ThemeChoice::Dark);
        assert_eq!(config.dark_flavour, DarkFlavour::Frappe);
        assert_eq!(config.theme, "catppuccin-mocha");
    }

    #[test]
    fn the_images_folder_is_unset_by_default_and_not_written_while_unset() {
        assert_eq!(AppConfig::default().images_folder, None);
        // A cave written before the setting existed.
        let config: AppConfig = serde_yml::from_str("theme: dark\n").unwrap();
        assert_eq!(config.images_folder, None);
        assert_eq!(config.images_folder(), None);
        let yaml = serde_yml::to_string(&config).unwrap();
        assert!(!yaml.contains("images_folder"), "{yaml}");
        assert_eq!(serde_yml::from_str::<AppConfig>(&yaml).unwrap(), config);

        let set = AppConfig {
            images_folder: Some("Assets/Images".into()),
            ..AppConfig::default()
        };
        let yaml = serde_yml::to_string(&set).unwrap();
        assert!(yaml.contains("images_folder: Assets/Images"), "{yaml}");
        assert_eq!(serde_yml::from_str::<AppConfig>(&yaml).unwrap(), set);
    }

    #[test]
    fn the_images_folder_is_read_normalized_and_never_the_cave_root() {
        let read = |value: &str| {
            AppConfig {
                images_folder: Some(value.to_string()),
                ..AppConfig::default()
            }
            .images_folder()
        };
        assert_eq!(read("Images").as_deref(), Some("Images"));
        assert_eq!(read("  /Images/ ").as_deref(), Some("Images"));
        assert_eq!(read("./Images/").as_deref(), Some("Images"));
        assert_eq!(read("/ assets/img /").as_deref(), Some("assets/img"));
        assert_eq!(read("assets\\.\\img").as_deref(), Some("assets/img"));
        for blank in ["", "   ", "/", " // ", ".", "./", " . / . ", "\\"] {
            assert_eq!(read(blank), None, "{blank:?}");
        }
        assert_eq!(folder_setting(None), None);
    }

    #[test]
    fn the_daily_note_template_round_trips_through_yaml() {
        let yaml = "daily_note_template_slug: daily-template\n";
        let config: AppConfig = serde_yml::from_str(yaml).unwrap();
        assert_eq!(
            config.daily_note_template_slug.as_deref(),
            Some("daily-template")
        );

        let serialized = serde_yml::to_string(&config).unwrap();
        assert!(serialized.contains("daily_note_template_slug: daily-template"));
    }
}
