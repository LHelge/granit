//! The app's asset source: GPUI Kit's bundled assets plus the note icons.
//!
//! Note icons come from the curated catalog in `granit_types::NOTE_ICONS`
//! (Lucide and Material Design SVG data). They are served as SVG files at
//! `note-icons/<Id>.svg`, built from the catalog's path data on request, so
//! GPUI caches each rendered icon by its path like any other asset. Draw one
//! with `Icon::default().path(note_icon_path(meta.icon.as_deref()))`.
//!
//! The few app icons GPUI Kit's default bundle lacks are served the same way
//! from `app-icons/<name>.svg` ([`AppIcon`]): Lucide icons (ISC licence)
//! from `icondata_lu`, and the agent providers' logos ([`provider_icon`]).
//!
//! The provider logos are the SVG files of `granit-app/icons/providers/`,
//! unchanged from [Simple Icons](https://simpleicons.org) (CC0-1.0):
//! `ollama`, `anthropic`, `mistralai` (as `mistral.svg`), `googlegemini`
//! (as `gemini.svg`) and `openrouter` from simple-icons 16.38.1, and
//! `openai` from simple-icons 15.0.0 (later releases no longer carry it).
//! Each is one filled path in a 24×24 view box; like every icon here it is
//! drawn as a mask in the text colour, never in the brand's colours. The
//! logos are trademarks of their owners, used only to name the provider.
//! Replacing one is replacing its file. The generic OpenAI-compatible type
//! gets Lucide's plug.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};
use gpui_kit::component::IconNamed;
use granit_types::NOTE_ICONS;
use icondata_core::IconData;

const NOTE_ICON_DIR: &str = "note-icons/";
const APP_ICON_DIR: &str = "app-icons/";

/// App icons beyond GPUI Kit's default bundle; use them like Kit icons,
/// `Icon::new(AppIcon::FilePlus)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppIcon {
    FilePlus,
    FolderPlus,
    PanelRight,
    Send,
    SquarePen,
    Wrench,
    CircleAlert,
    Settings,
    Palette,
    NotebookPen,
    Bot,
    Trash,
    FolderTree,
    ListTodo,
    Tag,
    NotepadTextDashed,
    Calendar,
    Pencil,
    CloudUpload,
    Brain,
    Image,
    Zap,
    Keyboard,
    Info,
    Lightbulb,
    MessageSquareWarning,
    TriangleAlert,
    OctagonAlert,
    ArrowUp,
    Square,
    Play,
    Presentation,
    Plug,
    Ollama,
    Anthropic,
    OpenAi,
    Gemini,
    Mistral,
    OpenRouter,
}

/// Where an [`AppIcon`]'s SVG comes from.
enum IconSource {
    /// A Lucide icon of `icondata_lu`.
    Lucide(&'static IconData),
    /// A whole SVG document bundled from `granit-app/icons/`.
    File(&'static str),
}

/// The icon of an agent provider, by its `ProviderConfig::provider_type`
/// tag: the provider's logo, or a plug for the generic OpenAI-compatible
/// type and any tag this app does not know.
pub fn provider_icon(provider_type: &str) -> AppIcon {
    match provider_type {
        "ollama" => AppIcon::Ollama,
        "anthropic" => AppIcon::Anthropic,
        "openai-api" => AppIcon::OpenAi,
        "gemini" => AppIcon::Gemini,
        "mistral" => AppIcon::Mistral,
        "openrouter" => AppIcon::OpenRouter,
        _ => AppIcon::Plug,
    }
}

impl AppIcon {
    const ALL: [AppIcon; 39] = [
        AppIcon::FilePlus,
        AppIcon::FolderPlus,
        AppIcon::PanelRight,
        AppIcon::Send,
        AppIcon::SquarePen,
        AppIcon::Wrench,
        AppIcon::CircleAlert,
        AppIcon::Settings,
        AppIcon::Palette,
        AppIcon::NotebookPen,
        AppIcon::Bot,
        AppIcon::Trash,
        AppIcon::FolderTree,
        AppIcon::ListTodo,
        AppIcon::Tag,
        AppIcon::NotepadTextDashed,
        AppIcon::Calendar,
        AppIcon::Pencil,
        AppIcon::CloudUpload,
        AppIcon::Brain,
        AppIcon::Image,
        AppIcon::Zap,
        AppIcon::Keyboard,
        AppIcon::Info,
        AppIcon::Lightbulb,
        AppIcon::MessageSquareWarning,
        AppIcon::TriangleAlert,
        AppIcon::OctagonAlert,
        AppIcon::ArrowUp,
        AppIcon::Square,
        AppIcon::Play,
        AppIcon::Presentation,
        AppIcon::Plug,
        AppIcon::Ollama,
        AppIcon::Anthropic,
        AppIcon::OpenAi,
        AppIcon::Gemini,
        AppIcon::Mistral,
        AppIcon::OpenRouter,
    ];

    fn name(self) -> &'static str {
        match self {
            AppIcon::FilePlus => "file-plus",
            AppIcon::FolderPlus => "folder-plus",
            AppIcon::PanelRight => "panel-right",
            AppIcon::Send => "send",
            AppIcon::SquarePen => "square-pen",
            AppIcon::Wrench => "wrench",
            AppIcon::CircleAlert => "circle-alert",
            AppIcon::Settings => "settings",
            AppIcon::Palette => "palette",
            AppIcon::NotebookPen => "notebook-pen",
            AppIcon::Bot => "bot",
            AppIcon::Trash => "trash-2",
            AppIcon::FolderTree => "folder-tree",
            AppIcon::ListTodo => "list-todo",
            AppIcon::Tag => "tag",
            AppIcon::NotepadTextDashed => "notepad-text-dashed",
            AppIcon::Calendar => "calendar",
            AppIcon::Pencil => "pencil",
            AppIcon::CloudUpload => "cloud-upload",
            AppIcon::Brain => "brain",
            AppIcon::Image => "image",
            AppIcon::Zap => "zap",
            AppIcon::Keyboard => "keyboard",
            AppIcon::Info => "info",
            AppIcon::Lightbulb => "lightbulb",
            AppIcon::MessageSquareWarning => "message-square-warning",
            AppIcon::TriangleAlert => "triangle-alert",
            AppIcon::OctagonAlert => "octagon-alert",
            AppIcon::ArrowUp => "arrow-up",
            AppIcon::Square => "square",
            AppIcon::Play => "play",
            AppIcon::Presentation => "presentation",
            AppIcon::Plug => "plug",
            AppIcon::Ollama => "provider-ollama",
            AppIcon::Anthropic => "provider-anthropic",
            AppIcon::OpenAi => "provider-openai",
            AppIcon::Gemini => "provider-gemini",
            AppIcon::Mistral => "provider-mistral",
            AppIcon::OpenRouter => "provider-openrouter",
        }
    }

    /// The icon's SVG document.
    fn svg(self) -> Cow<'static, [u8]> {
        match self.source() {
            IconSource::Lucide(data) => Cow::Owned(svg_document(data).into_bytes()),
            IconSource::File(svg) => Cow::Borrowed(svg.as_bytes()),
        }
    }

    fn source(self) -> IconSource {
        let data = match self {
            AppIcon::Ollama => {
                return IconSource::File(include_str!("../icons/providers/ollama.svg"))
            }
            AppIcon::Anthropic => {
                return IconSource::File(include_str!("../icons/providers/anthropic.svg"))
            }
            AppIcon::OpenAi => {
                return IconSource::File(include_str!("../icons/providers/openai.svg"))
            }
            AppIcon::Gemini => {
                return IconSource::File(include_str!("../icons/providers/gemini.svg"))
            }
            AppIcon::Mistral => {
                return IconSource::File(include_str!("../icons/providers/mistral.svg"))
            }
            AppIcon::OpenRouter => {
                return IconSource::File(include_str!("../icons/providers/openrouter.svg"))
            }
            AppIcon::Plug => icondata_lu::LuPlug,
            AppIcon::FilePlus => icondata_lu::LuFilePlus,
            AppIcon::FolderPlus => icondata_lu::LuFolderPlus,
            AppIcon::PanelRight => icondata_lu::LuPanelRight,
            AppIcon::Send => icondata_lu::LuSend,
            AppIcon::SquarePen => icondata_lu::LuSquarePen,
            AppIcon::Wrench => icondata_lu::LuWrench,
            AppIcon::CircleAlert => icondata_lu::LuCircleAlert,
            AppIcon::Settings => icondata_lu::LuSettings,
            AppIcon::Palette => icondata_lu::LuPalette,
            AppIcon::NotebookPen => icondata_lu::LuNotebookPen,
            AppIcon::Bot => icondata_lu::LuBot,
            AppIcon::Trash => icondata_lu::LuTrash2,
            AppIcon::FolderTree => icondata_lu::LuFolderTree,
            AppIcon::ListTodo => icondata_lu::LuListTodo,
            AppIcon::Tag => icondata_lu::LuTag,
            AppIcon::NotepadTextDashed => icondata_lu::LuNotepadTextDashed,
            AppIcon::Calendar => icondata_lu::LuCalendar,
            AppIcon::Pencil => icondata_lu::LuPencil,
            AppIcon::CloudUpload => icondata_lu::LuCloudUpload,
            AppIcon::Brain => icondata_lu::LuBrain,
            AppIcon::Image => icondata_lu::LuImage,
            AppIcon::Zap => icondata_lu::LuZap,
            AppIcon::Keyboard => icondata_lu::LuKeyboard,
            AppIcon::Info => icondata_lu::LuInfo,
            AppIcon::Lightbulb => icondata_lu::LuLightbulb,
            AppIcon::MessageSquareWarning => icondata_lu::LuMessageSquareWarning,
            AppIcon::TriangleAlert => icondata_lu::LuTriangleAlert,
            AppIcon::OctagonAlert => icondata_lu::LuOctagonAlert,
            AppIcon::ArrowUp => icondata_lu::LuArrowUp,
            AppIcon::Square => icondata_lu::LuSquare,
            AppIcon::Play => icondata_lu::LuPlay,
            AppIcon::Presentation => icondata_lu::LuPresentation,
        };
        IconSource::Lucide(data)
    }
}

impl IconNamed for AppIcon {
    fn path(self) -> SharedString {
        format!("{APP_ICON_DIR}{}.svg", self.name()).into()
    }
}

/// The icon id drawn for notes without an icon, or with an unknown one.
const DEFAULT_NOTE_ICON: &str = "FileText";

/// The asset path of a note's icon, from its frontmatter `icon` id. Unknown
/// and missing ids get the default note icon, as in the reader.
pub fn note_icon_path(icon: Option<&str>) -> SharedString {
    let id = icon
        .filter(|id| NOTE_ICONS.iter().any(|entry| entry.id == *id))
        .unwrap_or(DEFAULT_NOTE_ICON);
    format!("{NOTE_ICON_DIR}{id}.svg").into()
}

/// The asset path of the app's own icon, a PNG (draw it with `gpui::img`).
pub const APP_LOGO: &str = "app-icons/granit.png";

/// GPUI Kit's assets, with the note icons added.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(file) = path.strip_prefix(NOTE_ICON_DIR) {
            let icon = file
                .strip_suffix(".svg")
                .and_then(|id| NOTE_ICONS.iter().find(|entry| entry.id == id));
            return Ok(icon.map(|entry| Cow::Owned(svg_document(entry.icon).into_bytes())));
        }
        if path == APP_LOGO {
            let png: &'static [u8] = include_bytes!("../icons/128x128@2x.png");
            return Ok(Some(Cow::Borrowed(png)));
        }
        if path.starts_with(APP_ICON_DIR) {
            let icon = AppIcon::ALL.into_iter().find(|icon| icon.path() == path);
            return Ok(icon.map(AppIcon::svg));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        let ours = NOTE_ICONS
            .iter()
            .map(|entry| SharedString::from(format!("{NOTE_ICON_DIR}{}.svg", entry.id)))
            .chain(AppIcon::ALL.into_iter().map(IconNamed::path));
        paths.extend(ours.filter(|icon| icon.starts_with(path)));
        Ok(paths)
    }
}

/// A standalone SVG document for an icon of the catalog.
fn svg_document(icon: &IconData) -> String {
    let attributes = [
        ("viewBox", icon.view_box),
        ("fill", icon.fill),
        ("stroke", icon.stroke),
        ("stroke-width", icon.stroke_width),
        ("stroke-linecap", icon.stroke_linecap),
        ("stroke-linejoin", icon.stroke_linejoin),
        ("style", icon.style),
    ];
    let mut svg = String::from(r#"<svg xmlns="http://www.w3.org/2000/svg""#);
    for (name, value) in attributes {
        if let Some(value) = value {
            svg.push_str(&format!(r#" {name}="{value}""#));
        }
    }
    svg.push('>');
    svg.push_str(icon.data);
    svg.push_str("</svg>");
    svg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_icons_resolve_and_others_fall_back_to_the_note_icon() {
        assert_eq!(note_icon_path(Some("Star")).as_ref(), "note-icons/Star.svg");
        assert_eq!(
            note_icon_path(Some("NoSuchIcon")).as_ref(),
            "note-icons/FileText.svg"
        );
        assert_eq!(note_icon_path(None).as_ref(), "note-icons/FileText.svg");
    }

    #[test]
    fn every_catalog_icon_is_served_as_an_svg() {
        for entry in NOTE_ICONS {
            let path = format!("note-icons/{}.svg", entry.id);
            let svg = Assets.load(&path).unwrap().expect(&path);
            let svg = std::str::from_utf8(&svg).unwrap();
            assert!(svg.starts_with("<svg xmlns="), "{path}: {svg}");
            assert!(svg.contains("viewBox="), "{path}: {svg}");
            assert!(svg.ends_with("</svg>"), "{path}");
        }
    }

    #[test]
    fn app_icons_are_served() {
        for icon in AppIcon::ALL {
            let path = icon.path();
            let svg = Assets.load(&path).unwrap().expect(&path);
            let svg = std::str::from_utf8(&svg).unwrap();
            assert!(svg.starts_with("<svg "), "{path}");
            assert!(
                svg.contains(r#"xmlns="http://www.w3.org/2000/svg""#),
                "{path}"
            );
            assert!(svg.contains(r#"viewBox="0 0 24 24""#), "{path}");
            assert!(svg.trim_end().ends_with("</svg>"), "{path}");
        }
        assert!(Assets.load("app-icons/nope.svg").unwrap().is_none());
    }

    #[test]
    fn every_provider_type_has_its_own_icon() {
        let icons: Vec<AppIcon> = granit_types::ProviderConfig::TYPES
            .iter()
            .map(|(tag, _)| provider_icon(tag))
            .collect();
        for (index, icon) in icons.iter().enumerate() {
            assert!(AppIcon::ALL.contains(icon), "{icon:?} is served");
            assert!(
                !icons[..index].contains(icon),
                "{icon:?} names two provider types"
            );
        }
        // Only the generic type, and tags this app does not know, get the plug.
        assert_eq!(provider_icon("openai"), AppIcon::Plug);
        assert_eq!(provider_icon("no-such-provider"), AppIcon::Plug);
    }

    #[test]
    fn provider_logos_are_single_path_masks() {
        for icon in [
            AppIcon::Ollama,
            AppIcon::Anthropic,
            AppIcon::OpenAi,
            AppIcon::Gemini,
            AppIcon::Mistral,
            AppIcon::OpenRouter,
        ] {
            let svg = icon.svg();
            let svg = std::str::from_utf8(&svg).unwrap();
            assert_eq!(svg.matches("<path ").count(), 1, "{icon:?}");
            // No colour of its own, so it tints with the text like the others.
            assert!(!svg.contains("fill=\"#"), "{icon:?}");
            assert!(!svg.contains("style="), "{icon:?}");
        }
    }

    #[test]
    fn unknown_note_icons_are_missing_and_kit_assets_still_load() {
        assert!(Assets.load("note-icons/NoSuchIcon.svg").unwrap().is_none());
        assert!(Assets.load("icons/folder.svg").unwrap().is_some());
    }

    #[test]
    fn listing_includes_our_icons() {
        let listed = Assets.list("app-icons/").unwrap();
        assert_eq!(listed.len(), AppIcon::ALL.len());
        assert!(Assets
            .list("note-icons/")
            .unwrap()
            .iter()
            .any(|path| path.as_ref() == "note-icons/Star.svg"));
    }
}
