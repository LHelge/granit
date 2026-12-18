//! The look of the app chrome: one type, spacing and surface scale, and the
//! few element builders the views share. Sizes and surfaces of the chrome
//! (sidebar, panels, headers, dialogs) come from here, not from per-view
//! literals.
//!
//! **Surfaces.** Depth comes from three surfaces, not from shadows: the
//! editor's page ([`surface_page`], Catppuccin `base`), the side panels
//! ([`surface_panel`], `mantle`) and the icon rail, hovered rows and inset
//! controls ([`surface_inset`], `crust`); borders are `surface0`
//! (`cx.theme().border`). `themes.json` maps the palette onto GPUI Kit's keys
//! (see `theme.rs`), so the helpers read the Kit's theme: `background`,
//! `sidebar` and `accent`. The Kit's "accent" is its hover surface; the
//! colour this app calls the accent is the Kit's `primary`.
//!
//! **The selected row** is [`accent_tint`], the accent at 16 %, with the
//! accent as its text colour. The Kit's own lists and tree draw their
//! selected and hovered rows with the same two colours, through the
//! `list.active.background` / `list.hover.background` keys of `themes.json`.
//!
//! **Text sizes** are for the chrome only: the note and the chat keep the
//! configured `reading_font` / `agent_font`.

use gpui::{
    div, px, App, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _,
};
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    list::ListItem,
    tooltip::Tooltip,
    ActiveTheme as _, Icon, Sizable as _, Theme,
};

/// UI text: rows, buttons, inputs.
pub const TEXT_UI: Pixels = px(13.);
/// Secondary text: counts, dates, match lines, descriptions.
pub const TEXT_META: Pixels = px(12.);
/// Uppercase section labels.
pub const TEXT_LABEL: Pixels = px(11.);

/// The default height of a list or tree row, and the height of the chrome's
/// fixed rows (panel headers, the find bar); a list or tree row is
/// [`row_height`].
pub const ROW_HEIGHT: Pixels = px(28.);

/// The sizes the cave's appearance settings choose, in px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    /// The rail's icons (`rail_icon_size`).
    pub rail_icon: f32,
    /// The icons of the icon buttons (`icon_size`).
    pub icon: f32,
    /// The text of the sidebar's rows (`sidebar_item_size`); a row's icon
    /// and height follow it.
    pub row_text: f32,
}

impl Sizes {
    const DEFAULT: Sizes = Sizes {
        rail_icon: 16.,
        icon: 16.,
        row_text: 13.,
    };
}

thread_local! {
    /// The sizes of this (the UI) thread. Thread-local rather than a GPUI
    /// global so builders without a context can read them, and tests,
    /// which run one app per thread, do not share them.
    static SIZES: std::cell::Cell<Sizes> = const { std::cell::Cell::new(Sizes::DEFAULT) };
}

/// The sizes drawn now.
pub fn sizes() -> Sizes {
    SIZES.get()
}

/// Draw with `sizes` from now on, redrawing the windows when that changes
/// them. Called with the config's values when a cave opens or the config
/// changes, and by the settings' sliders while one is dragged.
pub fn set_sizes(sizes: Sizes, cx: &mut App) {
    if SIZES.replace(sizes) != sizes {
        cx.refresh_windows();
    }
}

/// [`set_sizes`] with the open cave's settings.
pub fn sync_sizes(cx: &mut App) {
    let sizes = {
        let core = crate::host::Host::core(cx);
        let config = core.lock_config();
        Sizes {
            rail_icon: f32::from(config.rail_icon_size()),
            icon: f32::from(config.icon_size()),
            row_text: f32::from(config.sidebar_item_size()),
        }
    };
    set_sizes(sizes, cx);
}

/// The side of the icon of an icon button (16 px by default).
pub fn icon_size() -> Pixels {
    px(sizes().icon)
}

/// The side of an icon of the rail (16 px by default); its button is
/// 16 px larger.
pub fn rail_icon_size() -> Pixels {
    px(sizes().rail_icon)
}

/// The side of an icon button: the icon and 6 px around it (28 px by
/// default).
pub fn icon_button_size() -> Pixels {
    icon_size() + px(12.)
}

/// The text size of a list or tree row (13 px by default).
pub fn row_text_size() -> Pixels {
    px(sizes().row_text)
}

/// The side of a row's icon: 3 px more than its text (16 px by default),
/// so the two grow together.
pub fn row_icon_size() -> Pixels {
    row_text_size() + px(3.)
}

/// The side of the small marks of a row, 4 px less than its icon (12 px by
/// default): the favorite star and a folder's chevron, which grow with
/// the row like its icon.
pub fn row_mark_size() -> Pixels {
    row_icon_size() - px(4.)
}

/// The height of a list or tree row: its text and 15 px ([`ROW_HEIGHT`] by
/// default).
pub fn row_height() -> Pixels {
    row_text_size() + px(15.)
}

/// The side of a row's own action button (rename, delete): the button
/// icon and 4 px around it (24 px by default), never taller than the row.
pub fn row_action_size() -> Pixels {
    (icon_size() + px(8.)).min(row_height())
}

/// Corner radius of rows and buttons.
pub const RADIUS_ROW: Pixels = px(6.);
/// Corner radius of inputs, tabs and segmented controls.
pub const RADIUS_CONTROL: Pixels = px(8.);
/// Corner radius of cards.
pub const RADIUS_CARD: Pixels = px(10.);

/// How much of the accent the selected row's background is.
const TINT_ALPHA: f32 = 0.16;

/// The page surface the note is written on (Catppuccin `base`).
pub fn surface_page(theme: &Theme) -> Hsla {
    theme.background
}

/// The surface of the side panels (Catppuccin `mantle`).
pub fn surface_panel(theme: &Theme) -> Hsla {
    theme.sidebar
}

/// The surface of the icon rail, hovered rows and inset controls
/// (Catppuccin `crust`).
pub fn surface_inset(theme: &Theme) -> Hsla {
    theme.accent
}

/// The background of the selected row: the accent at 16 %.
pub fn accent_tint(theme: &Theme) -> Hsla {
    theme.primary.opacity(TINT_ALPHA)
}

/// The opacity of a note icon's accent on a row that is not the open note.
const NOTE_ICON_ALPHA: f32 = 0.55;

/// The colour of a folder's or a tag's icon in a list or tree: the full
/// accent, so what groups notes stands out from the notes in it.
pub fn group_icon_color(theme: &Theme) -> Hsla {
    theme.primary
}

/// The colour of a note's icon in a list or tree (and of the other files the
/// panels list: templates, skills, tasks): a faded accent, quieter than a
/// folder's, and the full accent when `open`.
pub fn note_icon_color(theme: &Theme, open: bool) -> Hsla {
    if open {
        theme.primary
    } else {
        theme.primary.opacity(NOTE_ICON_ALPHA)
    }
}

/// The colour of tags: the editor's inline `#tags` and the note header's
/// tag pills (the theme's `info`).
pub fn tag_color(theme: &Theme) -> Hsla {
    theme.info
}

/// The background of a tag pill: [`tag_color`] at 16 %, like the selected
/// row's tint.
pub fn tag_tint(theme: &Theme) -> Hsla {
    tag_color(theme).opacity(TINT_ALPHA)
}

/// A ghost icon button of [`icon_button_size`] with an [`icon_size`] icon. Every icon
/// button says what it does in its tooltip.
pub fn icon_button(
    id: impl Into<ElementId>,
    icon: impl Into<Icon>,
    tooltip: impl Into<SharedString>,
) -> Button {
    // The Kit draws the icon of a button of a custom size at 3/4 of that
    // size; the box is set after its own sizing, so it is the icon and
    // 6 px around it.
    Button::new(id)
        .ghost()
        .icon(icon.into())
        .with_size(gpui_kit::component::Size::Size(icon_size() / 0.75))
        .size(icon_button_size())
        .rounded(RADIUS_ROW)
        .tooltip(tooltip)
}

/// The label over a section of a panel: small, uppercase and muted.
pub fn section_label(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let text: SharedString = text.into();
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_size(TEXT_LABEL)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(SharedString::from(text.to_uppercase()))
}

/// A row of one of the Kit's lists or of its tree: [`row_height`] high with
/// the row radius and the row text size. The Kit draws its hover and selection with
/// the same surface and tint as [`list_row`] (`themes.json`); the caller
/// gives the selected row its accent text.
pub fn kit_row(id: impl Into<ElementId>) -> ListItem {
    ListItem::new(id)
        .h(row_height())
        .px_2()
        .py_0()
        .rounded(RADIUS_ROW)
        .text_size(row_text_size())
}

/// The header row of a panel or of a section in it: its [`section_label`];
/// the caller adds a count or [`icon_button`]s on the right.
pub fn panel_header(label: impl Into<SharedString>, cx: &App) -> gpui::Div {
    h_flex()
        .flex_none()
        .h(ROW_HEIGHT)
        .pl_3()
        .pr_2()
        .gap_1()
        .child(section_label(label, cx))
}

/// A count at the right end of a header or a row: meta text, muted.
pub fn count(count: usize, cx: &App) -> impl IntoElement {
    div()
        .flex_none()
        .text_size(TEXT_META)
        .text_color(cx.theme().muted_foreground)
        .child(count.to_string())
}

/// What the [`review_dot`] says on hover.
pub const REVIEW_TOOLTIP: &str = "Agent changes to review";

/// The marker of a note whose agent changes wait for review (or of a
/// collapsed folder holding one): a small dot in the warning colour, at the
/// right end of its row, left of the favorite star.
pub fn review_dot(id: impl Into<ElementId>, cx: &App) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .size(px(6.))
        .rounded_full()
        .bg(cx.theme().warning)
        .tooltip(|window, cx| Tooltip::new(REVIEW_TOOLTIP).build(window, cx))
}

/// The actions at the right end of a row of `group`: hidden until the row
/// is hovered, or always there while `shown` (the row is the open one).
pub fn row_actions(group: impl Into<SharedString>, shown: bool) -> gpui::Div {
    let actions = h_flex().flex_none();
    if shown {
        actions
    } else {
        actions
            .invisible()
            .group_hover(group, |actions| actions.visible())
    }
}

/// The track of a segmented control, on the inset surface; its children are
/// [`segment`]s.
pub fn segmented(cx: &App) -> gpui::Div {
    h_flex()
        .flex_none()
        .p(px(2.))
        .rounded(RADIUS_CONTROL)
        .bg(surface_inset(cx.theme()))
}

/// One choice of a [`segmented`] control: the selected one is raised on the
/// border colour. The caller adds the click handler.
pub fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    cx: &App,
) -> Stateful<gpui::Div> {
    let theme = cx.theme();
    let foreground = theme.foreground;
    let segment = h_flex()
        .id(id)
        .h(px(24.))
        .px(px(10.))
        .rounded(RADIUS_ROW)
        .text_size(TEXT_META)
        .cursor_pointer()
        .child(label.into());
    if selected {
        segment.bg(theme.border).text_color(foreground)
    } else {
        segment
            .text_color(theme.muted_foreground)
            .hover(move |segment| segment.text_color(foreground))
    }
}

/// A clickable row of a list: [`row_height`] high, hovered on the inset
/// surface, and when `selected` on the accent tint with accent text. The
/// caller adds its children and click handler.
pub fn list_row(id: impl Into<ElementId>, selected: bool, cx: &App) -> Stateful<gpui::Div> {
    let theme = cx.theme();
    let hover = surface_inset(theme);
    let row = h_flex()
        .id(id)
        .h(row_height())
        .px_2()
        .gap_1p5()
        .rounded(RADIUS_ROW)
        .text_size(row_text_size())
        .cursor_pointer();
    if selected {
        row.bg(accent_tint(theme)).text_color(theme.primary)
    } else {
        row.hover(move |row| row.bg(hover))
    }
}

/// An icon before a label, as a picker shows its choice (the chat's
/// provider picker) and the rows of its menu: a [`row_icon_size`] icon,
/// muted, and when `selected` the icon and the label in the accent, as on
/// the open row of a list. The label truncates; the icon never shrinks.
pub fn icon_label(
    icon: impl Into<Icon>,
    label: impl Into<SharedString>,
    selected: bool,
    cx: &App,
) -> gpui::Div {
    let theme = cx.theme();
    let icon_color = if selected {
        theme.primary
    } else {
        theme.muted_foreground
    };
    let label = div().min_w_0().truncate().child(label.into());
    h_flex()
        .min_w_0()
        .gap_1p5()
        .child(
            icon.into()
                .with_size(row_icon_size())
                .text_color(icon_color)
                .flex_none(),
        )
        .child(if selected {
            label.text_color(theme.primary)
        } else {
            label
        })
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;
    use gpui_kit::component::{Theme, ThemeMode};
    use granit_types::Accent;

    use super::*;
    use crate::theme::{with_accent, Flavour};

    /// The three surfaces are three different colours in every flavour, and
    /// the Kit's lists select and hover with the same tint and surface as
    /// [`list_row`], whatever the accent.
    #[gpui::test]
    fn every_flavour_has_three_surfaces_and_the_row_colours(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::component::init(cx);
            let mut flavours = Vec::new();
            for flavour in Flavour::ALL {
                for accent in Accent::ALL {
                    let config = with_accent(flavour.theme_config(), flavour, accent);
                    flavours.push((config.mode, config));
                }
            }
            for (mode, config) in flavours {
                let name = config.name.clone();
                Theme::update(cx, |theme| match mode {
                    ThemeMode::Light => theme.light_theme = std::rc::Rc::new(config),
                    ThemeMode::Dark => theme.dark_theme = std::rc::Rc::new(config),
                });
                Theme::change(mode, None, cx);
                let theme = cx.theme();
                let (page, panel, inset) = (
                    surface_page(theme),
                    surface_panel(theme),
                    surface_inset(theme),
                );
                assert!(page != panel && panel != inset && page != inset, "{name}");
                assert_eq!(theme.list_hover, inset, "{name}");
                let tint = accent_tint(theme);
                assert!((theme.list_active.a - tint.a).abs() < 0.01, "{name}");
                assert!((theme.list_active.h - tint.h).abs() < 0.01, "{name}");
            }
        });
    }

    /// The dialogs, the find bar and the icon picker draw in every flavour.
    #[gpui::test]
    fn the_dialogs_and_bars_draw_in_every_flavour(cx: &mut TestAppContext) {
        use gpui_kit::component::WindowExt as _;
        use granit_core::updater::PendingUpdate;
        use granit_types::ThemeChoice;

        use gpui::AppContext as _;
        use granit_types::DarkFlavour;

        use crate::tests::{fixture_cave, App as TestApp};

        let dir = fixture_cave();
        let app = TestApp::with_cave(dir.path(), cx);
        app.update_workspace(cx, |workspace, cx| {
            workspace.open_note(Some("a".into()), cx)
        });
        let note = cx.read_entity(&app.workspace, |workspace, _| workspace.note_view().clone());
        let set = |cx: &mut TestAppContext, choice: ThemeChoice, flavour: DarkFlavour| {
            cx.update(|cx| {
                crate::config_ops::update_config(cx, |config| {
                    config.set_theme_choice(choice);
                    config.dark_flavour = flavour;
                })
            })
            .unwrap();
            cx.run_until_parked();
        };
        let mut flavours = vec![(ThemeChoice::Light, DarkFlavour::default())];
        flavours.extend(DarkFlavour::ALL.map(|flavour| (ThemeChoice::Dark, flavour)));
        type Open = fn(&mut gpui::Window, &mut gpui::App);
        let dialogs: [Open; 3] = [
            |window, cx| crate::shortcuts::open(window, cx),
            |window, cx| crate::about::open(window, cx),
            |window, cx| {
                let pending = PendingUpdate {
                    version: "9.9.9".into(),
                    notes: Some(
                        "## New\n\n- A `code` item\n- [A link](https://example.com)".into(),
                    ),
                };
                crate::updates::open_release_notes(pending, window, cx)
            },
        ];
        for (choice, flavour) in flavours {
            set(cx, choice, flavour);
            for open in dialogs {
                cx.update_window(app.window, |_, window, cx| open(window, cx))
                    .unwrap();
                cx.run_until_parked();
                app.draw(cx);
                let shown = cx
                    .update_window(app.window, |_, window, cx| {
                        let shown = window.has_active_dialog(cx);
                        window.close_all_dialogs(cx);
                        shown
                    })
                    .unwrap();
                assert!(shown, "{flavour:?}");
                cx.run_until_parked();
            }
            // The find bar and the icon picker of the open note.
            cx.update_window(app.window, |_, window, cx| {
                note.update(cx, |note, cx| {
                    note.open_find(window, cx);
                    note.open_icon_picker(window, cx);
                })
            })
            .unwrap();
            cx.run_until_parked();
            app.draw(cx);
            cx.update_window(app.window, |_, window, cx| {
                note.update(cx, |note, cx| {
                    note.close_icon_picker(cx);
                    note.close_find(window, cx);
                })
            })
            .unwrap();
            // Popovers and menus are on the panel surface, and the Kit's
            // controls have the control radius.
            cx.update(|cx| {
                let theme = cx.theme();
                assert_eq!(theme.popover, surface_panel(theme), "{flavour:?}");
                assert_eq!(theme.radius, RADIUS_CONTROL, "{flavour:?}");
                assert_eq!(theme.radius_lg, RADIUS_CARD, "{flavour:?}");
            });
        }
    }
}
