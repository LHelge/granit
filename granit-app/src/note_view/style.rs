//! The editor's look: live-preview styling from the active theme, shared
//! code-block highlighting, and keeping the caret in view.

use std::{cell::RefCell, collections::HashMap, ops::Range, rc::Rc, sync::Arc};

use gpui::{
    font, point, px, HighlightStyle, Hsla, Pixels, ScrollHandle, SharedString, UnderlineStyle,
};
use gpui_kit::component::{
    highlighter::{HighlightTheme, LanguageRegistry, SyntaxHighlighter},
    input::Rope,
    IconNamed as _, Theme,
};
use granit_core::markdown::MermaidTheme;
use granit_types::FontConfig;
use zorite_editor::{AlertIcons, DiagnosticStyle, LinkHoverStyle, SyntaxStyle};

use crate::assets::AppIcon;
use crate::ui;

/// Highlighted code blocks kept per highlighter; cleared when full, so a
/// block being typed into cannot grow it without bound.
const HIGHLIGHT_CACHE_LIMIT: usize = 64;

type Highlights = Vec<(Range<usize>, HighlightStyle)>;

/// Space kept between the caret and the viewport edge when scrolling it
/// into view.
const CARET_MARGIN: Pixels = px(24.);

fn with_alpha(mut color: Hsla, alpha: f32) -> Hsla {
    color.a = alpha;
    color
}

/// The editor's font family and size: the cave config's `reading_font`
/// (the Tauri app's reader font, as the live preview is also the reading
/// view), resolved against the theme. Code stays in the theme's monospace
/// font (`markdown_style`). The editor
/// takes them from the ambient text style, which the note view sets from
/// this.
pub fn editor_font(font: &FontConfig, theme: &Theme) -> (SharedString, Pixels) {
    crate::theme::resolve_font(font, theme)
}

/// Live-preview styling built from the active theme, so the editor follows
/// the flavour and the accent. Rebuilt on every theme change.
///
/// zorite-editor takes colours, the alert icons and the monospace font from
/// the host; its line height, heading sizes, block radii and paddings and
/// the link underline are fixed in the crate. What is set here:
///
/// - `code_bg` is the panel surface. Inline code and fenced blocks share
///   this one key, so they cannot have different backgrounds.
/// - `link` is the accent. It is also the editor's own accent: checked task
///   boxes, the selection tint, table handles and the drop bar derive from
///   it.
/// - Markers are the muted text at half strength, rules the border colour,
///   and `==highlight==` a 35 % tint of the warning yellow.
/// - Each alert type has its semantic colour (important: the accent) and
///   its icon ([`alert_icons`]).
/// - The editor's own menus sit on the popover surface and highlight a row
///   with the accent tint, like the app's lists.
pub fn markdown_style(theme: &Theme) -> SyntaxStyle {
    SyntaxStyle {
        marker: with_alpha(theme.muted_foreground, 0.5),
        code: theme.foreground,
        code_bg: ui::surface_panel(theme),
        link: theme.link,
        tag: ui::tag_color(theme),
        quote: theme.muted_foreground,
        alert_note: theme.info,
        alert_tip: theme.success,
        alert_important: theme.primary,
        alert_warning: theme.warning,
        alert_caution: theme.danger,
        alert_icons: Some(alert_icons()),
        rule: theme.border,
        mark_bg: with_alpha(theme.warning, 0.35),
        block_label: None,
        block_label_gen: 0,
        block_ref_count: None,
        popover_bg: theme.popover,
        popover_border: theme.border,
        popover_fg: theme.popover_foreground,
        popover_hover: ui::accent_tint(theme),
        popover_divider: theme.border,
        popover_danger: theme.danger,
        mono: font(theme.mono_font_family.clone()),
        property_icon: None,
    }
}

/// How the editor draws broken wiki-links, the only diagnostics the note
/// view sets: the text at 40 % strength, as the Tauri app drew them, instead
/// of the editor's red spell-check squiggle. The link keeps its own
/// underline, in that muted colour.
pub fn diagnostic_style(theme: &Theme) -> DiagnosticStyle {
    DiagnosticStyle {
        color: Some(with_alpha(theme.foreground, BROKEN_LINK_ALPHA)),
        underline: None,
    }
}

/// The strength of a broken link's text.
const BROKEN_LINK_ALPHA: f32 = 0.4;

/// The strength of a hovered broken link's text, as the Tauri app drew it.
const HOVERED_BROKEN_LINK_ALPHA: f32 = 0.7;

/// How much of the text colour a hovered link's accent takes on.
const HOVERED_LINK_TINT: f32 = 0.3;

/// The thickness of a hovered link's accent underline.
const HOVERED_LINK_UNDERLINE: Pixels = px(2.);

/// What kind of link the pointer is over, which decides its hover style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoveredLink {
    /// A wiki-link that resolves, or a URL.
    Link,
    /// A wiki-link whose target does not resolve.
    Broken,
    /// Anything else the editor treats as a link (a `#tag`), or nothing:
    /// drawn as when not hovered.
    Other,
}

/// How the editor draws the link under the pointer: a link's accent moves
/// 30 % towards the text colour over a thicker underline in the accent (in
/// flavours like Mocha the accent and the text are about as light, so the
/// shade alone would hardly show), and a broken link's faded text grows
/// stronger (40 % to 70 %), keeping its own underline.
pub fn link_hover_style(theme: &Theme, link: HoveredLink) -> LinkHoverStyle {
    match link {
        HoveredLink::Link => LinkHoverStyle {
            color: Some(
                theme
                    .link
                    .blend(with_alpha(theme.foreground, HOVERED_LINK_TINT)),
            ),
            underline: Some(UnderlineStyle {
                color: Some(theme.link),
                thickness: HOVERED_LINK_UNDERLINE,
                wavy: false,
            }),
        },
        HoveredLink::Broken => LinkHoverStyle {
            color: Some(with_alpha(theme.foreground, HOVERED_BROKEN_LINK_ALPHA)),
            underline: None,
        },
        HoveredLink::Other => LinkHoverStyle::default(),
    }
}

/// The colours of mermaid diagrams, from the active theme: nodes on the
/// panel surface (like code blocks) with an accent border, clusters, notes
/// and sections on the inset surface, edges in the muted text colour, labels
/// in the text colour. The labels keep Mermaid's own font list, which its
/// label measurement is made for (`DIAGRAM_FONT`).
pub fn mermaid_theme(theme: &Theme) -> MermaidTheme {
    MermaidTheme {
        dark: theme.is_dark(),
        background: css_hex(ui::surface_page(theme)),
        surface: css_hex(ui::surface_panel(theme)),
        surface_alt: css_hex(ui::surface_inset(theme)),
        line: css_hex(theme.muted_foreground),
        text: css_hex(theme.foreground),
        accent: css_hex(theme.primary),
        font_family: DIAGRAM_FONT.into(),
    }
}

/// The font of diagram labels: Mermaid's default list. Mermaid sizes a
/// label's box by its own width tables for it, so another font could
/// overflow the boxes; resvg draws the first family installed, else the
/// system's sans-serif.
const DIAGRAM_FONT: &str = "\"trebuchet ms\", verdana, arial, sans-serif";

/// `color` as an opaque CSS `#rrggbb` (diagram colours are never
/// translucent).
fn css_hex(color: Hsla) -> String {
    let rgba = gpui::Rgba::from(color);
    let channel = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(rgba.r),
        channel(rgba.g),
        channel(rgba.b)
    )
}

/// The icons the editor draws beside an alert's title, from the app's
/// icon assets.
fn alert_icons() -> AlertIcons {
    AlertIcons {
        note: AppIcon::Info.path(),
        tip: AppIcon::Lightbulb.path(),
        important: AppIcon::MessageSquareWarning.path(),
        warning: AppIcon::TriangleAlert.path(),
        caution: AppIcon::OctagonAlert.path(),
    }
}

/// The languages a code block's language tag offers: the ones the Kit's
/// highlighter has a grammar for, by name. Without a list the editor draws
/// the tag's `▾` but a click on it does nothing.
pub fn code_languages() -> Vec<SharedString> {
    let mut languages = LanguageRegistry::singleton().languages();
    languages.sort();
    languages
}

/// Token colors for fenced code blocks, from GPUI Kit's tree-sitter
/// highlighter and the theme's syntax colors.
///
/// One instance is shared by every editor the note view creates. It keeps
/// one highlighter per language, re-used for every block, because creating
/// one compiles the language's tree-sitter queries, which is far too slow to
/// repeat per block, keystroke or opened note (it froze the spike on notes
/// with several code blocks). Results are cached by language and block text,
/// since the editor calls this while shaping.
pub struct CodeHighlighter {
    theme: RefCell<Arc<HighlightTheme>>,
    highlighters: RefCell<HashMap<String, SyntaxHighlighter>>,
    cache: RefCell<HashMap<(String, String), Highlights>>,
}

impl CodeHighlighter {
    pub fn new(theme: Arc<HighlightTheme>) -> Rc<Self> {
        Rc::new(Self {
            theme: RefCell::new(theme),
            highlighters: RefCell::default(),
            cache: RefCell::default(),
        })
    }

    /// Switch to `theme`'s colors. The parsed highlighters are kept; only
    /// the resolved styles are dropped.
    pub fn set_theme(&self, theme: Arc<HighlightTheme>) {
        if *self.theme.borrow() != theme {
            *self.theme.borrow_mut() = theme;
            self.cache.borrow_mut().clear();
        }
    }

    pub fn highlight(&self, language: &str, code: &str) -> Highlights {
        let key = (language.to_lowercase(), code.to_string());
        if let Some(hit) = self.cache.borrow().get(&key) {
            return hit.clone();
        }
        let mut highlighters = self.highlighters.borrow_mut();
        let highlighter = highlighters
            .entry(key.0.clone())
            .or_insert_with(|| SyntaxHighlighter::new(&key.0));
        highlighter.update(None, &Rope::from_str(code), None);
        let theme = self.theme.borrow();
        let styles: Highlights = highlighter
            .styles(&(0..code.len()), &**theme)
            .into_iter()
            .filter(|(range, style)| !range.is_empty() && *style != HighlightStyle::default())
            .collect();
        let mut cache = self.cache.borrow_mut();
        if cache.len() >= HIGHLIGHT_CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(key, styles.clone());
        styles
    }

    /// The hook for `EditorState::set_code_highlighter`.
    pub fn hook(self: &Rc<Self>) -> impl Fn(&str, &str) -> Highlights + 'static {
        let this = self.clone();
        move |language, code| this.highlight(language, code)
    }

    /// The name of the highlight theme in use.
    #[cfg(test)]
    pub fn theme_name(&self) -> SharedString {
        self.theme.borrow().name.clone().into()
    }

    /// How many languages have a parsed highlighter.
    #[cfg(test)]
    pub fn languages(&self) -> usize {
        self.highlighters.borrow().len()
    }
}

/// Scroll `scroll` so the caret's window-space row (`caret_top..caret_bottom`)
/// is inside the scroll container's viewport. The editor grows to its content
/// height and does not scroll itself, so the host does this after edits and
/// caret moves. Returns whether the offset changed.
pub fn scroll_caret_into_view(
    scroll: &ScrollHandle,
    caret_top: Pixels,
    caret_bottom: Pixels,
) -> bool {
    let viewport = scroll.bounds();
    let offset = scroll.offset();
    let mut y = offset.y;
    if caret_bottom + CARET_MARGIN > viewport.bottom() {
        y -= caret_bottom + CARET_MARGIN - viewport.bottom();
    } else if caret_top - CARET_MARGIN < viewport.top() {
        y += viewport.top() - (caret_top - CARET_MARGIN);
    }
    set_scroll_y(scroll, y)
}

/// Scroll so the window-space `top` of a row sits `margin` below the top of
/// the viewport. Returns whether the offset changed.
pub fn scroll_row_to_top(scroll: &ScrollHandle, top: Pixels, margin: Pixels) -> bool {
    let viewport = scroll.bounds();
    let y = scroll.offset().y - (top - margin - viewport.top());
    set_scroll_y(scroll, y)
}

fn set_scroll_y(scroll: &ScrollHandle, y: Pixels) -> bool {
    let offset = scroll.offset();
    // Offsets run from 0 (top) to -max (bottom).
    let y = y.min(px(0.)).max(-scroll.max_offset().y);
    if y == offset.y {
        return false;
    }
    scroll.set_offset(point(offset.x, y));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_links_are_muted_text_not_a_squiggle() {
        let theme = Theme::default();
        let style = diagnostic_style(&theme);
        assert_eq!(style.underline, None);
        let color = style.color.expect("a text color");
        assert_eq!((color.h, color.s, color.l), {
            let f = theme.foreground;
            (f.h, f.s, f.l)
        });
        assert_eq!(color.a, BROKEN_LINK_ALPHA);
    }

    #[test]
    fn a_hovered_link_shifts_towards_the_text_and_a_hovered_broken_link_grows_stronger() {
        let mut theme = Theme::default();
        theme.link = gpui::hsla(0.75, 0.6, 0.7, 1.);
        theme.foreground = gpui::hsla(0.6, 0.2, 0.85, 1.);
        let link = link_hover_style(&theme, HoveredLink::Link);
        assert!(link
            .color
            .is_some_and(|color| color != theme.link && color != theme.foreground));
        let underline = link.underline.expect("an accent underline");
        assert_eq!(underline.color, Some(theme.link));
        assert_eq!(underline.thickness, HOVERED_LINK_UNDERLINE);
        let broken = link_hover_style(&theme, HoveredLink::Broken);
        assert_eq!(
            broken.color.map(|color| color.a),
            Some(HOVERED_BROKEN_LINK_ALPHA)
        );
        assert_eq!(
            link_hover_style(&theme, HoveredLink::Other),
            LinkHoverStyle::default(),
            "a tag keeps its look"
        );
    }

    #[test]
    fn the_language_tag_offers_the_highlighters_languages() {
        let languages = code_languages();
        assert!(languages.iter().any(|language| language.as_ref() == "rust"));
        assert!(
            languages.windows(2).all(|pair| pair[0] <= pair[1]),
            "sorted"
        );
    }

    #[test]
    fn code_blocks_get_token_colors_from_one_highlighter_per_language() {
        let shared = CodeHighlighter::new(HighlightTheme::default_light());
        let highlight = shared.hook();
        let code = "fn main() {\n    let x = \"s\";\n}";
        let styles = highlight("rust", code);
        assert!(
            styles.iter().any(|(range, _)| &code[range.clone()] == "fn"),
            "{styles:?}"
        );
        assert!(styles.windows(2).all(|w| w[0].0.end <= w[1].0.start));
        // A second block of the language re-uses its highlighter.
        let other = "struct S;";
        let other_styles = highlight("rust", other);
        assert!(other_styles
            .iter()
            .any(|(range, _)| &other[range.clone()] == "struct"));
        assert_eq!(shared.languages(), 1);
        // Unknown languages stay plain.
        assert!(highlight("nosuchlang", code).is_empty());

        // A theme switch recolors without re-creating highlighters.
        let parsed = shared.languages();
        shared.set_theme(HighlightTheme::default_dark());
        assert_eq!(shared.languages(), parsed);
        let dark = shared.highlight("rust", code);
        assert_eq!(
            dark.iter().map(|(r, _)| r.clone()).collect::<Vec<_>>(),
            styles.iter().map(|(r, _)| r.clone()).collect::<Vec<_>>()
        );
        assert_ne!(dark, styles);
    }
}
