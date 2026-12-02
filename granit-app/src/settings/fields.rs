//! Setting fields GPUI Kit's `SettingField` does not offer: a text input
//! bound to a config value that can be masked (API keys), with a
//! placeholder, and a number input. Both commit a typed edit on Enter and
//! blur, which the Kit's own fields cannot. And a font picker
//! ([`font_field`]): a searchable list of fonts, each drawn in itself, with
//! a preview line. And the picker of an optional folder setting
//! ([`folder_field`], the brain and images folders).

use std::rc::Rc;

use super::SettingsCtx;
use crate::config_ops;
use crate::theme::{self, MONO_FONT, SANS_FONT};
use crate::ui;
use gpui::{
    div, prelude::FluentBuilder as _, px, Anchor, AnyElement, App, AppContext as _, Axis, Entity,
    FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, Subscription, Window,
};
use gpui_kit::component::{
    button::Button,
    h_flex,
    input::{Input, InputEvent, InputState, NumberInput},
    menu::{DropdownMenu as _, PopupMenuItem},
    searchable_list::{SearchableListItem, SearchableVec},
    select::{Select, SelectEvent, SelectState},
    setting::{NumberFieldOptions, SettingField},
    slider::{Slider, SliderEvent, SliderState},
    tooltip::Tooltip,
    v_flex, ActiveTheme as _, Disableable as _, IndexPath, Sizable as _, Theme,
};
use granit_core::cave::same_folder;
use granit_types::{Accent, AppConfig, DarkFlavour, FontConfig, SizeRange, ThemeChoice};

/// The inputs [`text_field`] created on this thread, by key, for tests.
#[cfg(test)]
pub mod probe {
    use std::cell::RefCell;

    use gpui::{Entity, SharedString};
    use gpui_kit::component::input::InputState;

    thread_local! {
        static INPUTS: RefCell<Vec<(SharedString, Entity<InputState>)>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn record(key: SharedString, input: Entity<InputState>) {
        INPUTS.with(|inputs| inputs.borrow_mut().push((key, input)));
    }

    /// The last input created for `key`.
    pub fn input(key: &str) -> Option<Entity<InputState>> {
        INPUTS.with(|inputs| {
            inputs
                .borrow()
                .iter()
                .rev()
                .find(|(k, _)| k.as_ref() == key)
                .map(|(_, input)| input.clone())
        })
    }

    type Slider = Entity<gpui_kit::component::slider::SliderState>;

    thread_local! {
        static SLIDERS: RefCell<Vec<(&'static str, Slider)>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn record_slider(key: &'static str, slider: Slider) {
        SLIDERS.with(|sliders| sliders.borrow_mut().push((key, slider)));
    }

    /// The last size slider created for `key`.
    pub fn slider(key: &str) -> Option<Slider> {
        SLIDERS.with(|sliders| {
            sliders
                .borrow()
                .iter()
                .rev()
                .find(|(k, _)| *k == key)
                .map(|(_, slider)| slider.clone())
        })
    }

    thread_local! {
        static FONTS: RefCell<Vec<(SharedString, Entity<super::FontSelect>)>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn record_font(key: SharedString, select: Entity<super::FontSelect>) {
        FONTS.with(|fonts| fonts.borrow_mut().push((key, select)));
    }

    /// The last font picker created for `key`.
    pub fn font(key: &str) -> Option<Entity<super::FontSelect>> {
        FONTS.with(|fonts| {
            fonts
                .borrow()
                .iter()
                .rev()
                .find(|(k, _)| k.as_ref() == key)
                .map(|(_, select)| select.clone())
        })
    }
}

/// The input of a [`text_field`], kept across renders by its key.
struct BoundInput {
    input: Entity<InputState>,
    _subscription: Subscription,
}

/// How a [`text_field`] looks.
#[derive(Clone, Copy, Default)]
pub struct TextFieldOptions {
    /// Draw the text as dots, with a button that shows it (API keys).
    pub masked: bool,
    pub placeholder: &'static str,
}

/// A text input showing `get` and calling `set` on every edit (pass a
/// [`super::SettingsCtx::typed_setter`], which defers the save); Enter and
/// leaving the field commit at once. `key` names
/// its state, so it must be unique in the view (e.g. include a provider's
/// index). The input follows the value when it changes elsewhere.
pub fn text_field(
    key: impl Into<SharedString>,
    options: TextFieldOptions,
    get: impl Fn(&App) -> String + 'static,
    set: impl Fn(String, &mut App) + 'static,
) -> SettingField<SharedString> {
    let key: SharedString = key.into();
    let get = Rc::new(get);
    let set = Rc::new(set);
    SettingField::render(move |render, window, cx| {
        let value = SharedString::from(get(cx));
        let state = window.use_keyed_state(key.clone(), cx, {
            let value = value.clone();
            let set = set.clone();
            #[cfg(test)]
            let key = key.clone();
            move |window, cx| {
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .masked(options.masked)
                        .placeholder(options.placeholder)
                        .default_value(value)
                });
                #[cfg(test)]
                probe::record(key.clone(), input.clone());
                let _subscription = cx.subscribe(
                    &input,
                    move |_, input, event: &InputEvent, cx| match event {
                        InputEvent::Change => {
                            let text = input.read(cx).value().to_string();
                            set(text, cx);
                        }
                        // Leaving the field or Enter commits a typed edit now.
                        InputEvent::Blur | InputEvent::PressEnter { .. } => {
                            config_ops::commit_edits(cx)
                        }
                        InputEvent::Focus => {}
                    },
                );
                BoundInput {
                    input,
                    _subscription,
                }
            }
        });
        let input = state.read(cx).input.clone();
        if input.read(cx).value() != value {
            input.update(cx, |input, cx| input.set_value(value.clone(), window, cx));
        }
        Input::new(&input)
            .when(options.masked, |input| input.mask_toggle())
            .disabled(render.is_disabled())
            .with_size(render.size())
            .map(|this| {
                if render.layout() == Axis::Horizontal {
                    this.w_64()
                } else {
                    this.w_full()
                }
            })
    })
}

/// The input of a [`number_field`], kept across renders by its key.
struct BoundNumber {
    input: Entity<InputState>,
    /// The value last read from or given to the config: the input follows
    /// the config only when this changes, so typing an intermediate like
    /// `1.` is never overwritten.
    value: f64,
    _subscription: Subscription,
}

/// A number input (with steppers) showing `get` and calling `set` with
/// every edit that parses, clamped to `options`' range (pass a
/// [`super::SettingsCtx::typed_setter`], which defers the save). Enter and
/// leaving the field commit at once, as in [`text_field`]. The Kit's
/// `SettingField::number_input` offers no hook for either. `key` names its
/// state, so it must be unique in the view; `label` is the input's
/// accessible name (the setting's title, as the Kit's field uses).
///
/// Styles set on the returned field are not applied: the Kit's `render`
/// fields drop them (none of ours sets any).
pub fn number_field(
    key: impl Into<SharedString>,
    label: impl Into<SharedString>,
    options: NumberFieldOptions,
    get: impl Fn(&App) -> f64 + 'static,
    set: impl Fn(f64, &mut App) + 'static,
) -> SettingField<SharedString> {
    bound_number_field(key.into(), label.into(), options, None, get, set)
}

/// A [`number_field`] for a fraction: it shows `decimals` decimals, and an
/// edit is rounded to them before it is clamped and set.
pub fn decimal_field(
    key: impl Into<SharedString>,
    label: impl Into<SharedString>,
    options: NumberFieldOptions,
    decimals: usize,
    get: impl Fn(&App) -> f64 + 'static,
    set: impl Fn(f64, &mut App) + 'static,
) -> SettingField<SharedString> {
    bound_number_field(key.into(), label.into(), options, Some(decimals), get, set)
}

/// `value` as a number field shows it: with `decimals` decimals, else as
/// Rust prints it (`5`, `0.5`).
fn format_number(value: f64, decimals: Option<usize>) -> String {
    match decimals {
        Some(decimals) => format!("{value:.decimals$}"),
        None => value.to_string(),
    }
}

/// `value` rounded to `decimals` decimals (unchanged for `None`).
fn round_number(value: f64, decimals: Option<usize>) -> f64 {
    match decimals {
        Some(decimals) => {
            let factor = 10f64.powi(decimals as i32);
            (value * factor).round() / factor
        }
        None => value,
    }
}

fn bound_number_field(
    key: SharedString,
    label: SharedString,
    options: NumberFieldOptions,
    decimals: Option<usize>,
    get: impl Fn(&App) -> f64 + 'static,
    set: impl Fn(f64, &mut App) + 'static,
) -> SettingField<SharedString> {
    let get = Rc::new(get);
    let set = Rc::new(set);
    SettingField::render(move |render, window, cx| {
        let value = get(cx);
        let state = window.use_keyed_state(key.clone(), cx, {
            let set = set.clone();
            let options = options.clone();
            #[cfg(test)]
            let key = key.clone();
            move |window, cx| {
                // Stepping and bounds belong to the input itself: `+`/`-`
                // and Up/Down step, and out-of-range text is clamped on blur.
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(format_number(value, decimals))
                        .step(options.step)
                        .min(options.min)
                        .max(options.max)
                });
                #[cfg(test)]
                probe::record(key.clone(), input.clone());
                let _subscription = cx.subscribe(
                    &input,
                    move |state: &mut BoundNumber, input, event: &InputEvent, cx| match event {
                        InputEvent::Change => {
                            let text = input.read(cx).value().to_string();
                            // Unparsable intermediates ("-", "") wait for the
                            // next keystroke.
                            let Ok(parsed) = text.parse::<f64>() else {
                                return;
                            };
                            let clamped =
                                round_number(parsed, decimals).clamp(options.min, options.max);
                            if clamped != state.value {
                                state.value = clamped;
                                set(clamped, cx);
                            }
                        }
                        InputEvent::Blur | InputEvent::PressEnter { .. } => {
                            config_ops::commit_edits(cx)
                        }
                        InputEvent::Focus => {}
                    },
                );
                BoundNumber {
                    input,
                    value,
                    _subscription,
                }
            }
        });
        // The config changed elsewhere (or a commit rounded the value).
        if state.read(cx).value != value {
            state.update(cx, |state, cx| {
                state.value = value;
                state.input.update(cx, |input, cx| {
                    input.set_value(
                        SharedString::from(format_number(value, decimals)),
                        window,
                        cx,
                    )
                });
            });
        }
        let input = state.read(cx).input.clone();
        NumberInput::new(&input)
            .accessibility_label(label.clone())
            .disabled(render.is_disabled())
            .with_size(render.size())
            .map(|this| {
                if render.layout() == Axis::Horizontal {
                    this.w_32()
                } else {
                    this.w_full()
                }
            })
    })
}

/// The text of a [`font_field`]'s preview line.
pub const FONT_PREVIEW: &str = "The quick brown fox jumps over the lazy dog";

/// A font family offered by a [`font_field`]: the value stored in the
/// config, its label and the family it is drawn in (the theme's fonts for
/// the CSS generics).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontChoice {
    value: SharedString,
    label: SharedString,
    family: SharedString,
}

impl FontChoice {
    /// The label, drawn in the font itself.
    fn sample(&self) -> impl IntoElement {
        div()
            .font_family(self.family.clone())
            .child(self.label.clone())
    }
}

impl SearchableListItem for FontChoice {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(self.sample().into_any_element())
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.sample()
    }

    fn value(&self) -> &SharedString {
        &self.value
    }

    /// The label or the stored name contains the query, ignoring case.
    fn matches(&self, query: &str) -> bool {
        let query = query.to_lowercase();
        self.label.to_lowercase().contains(&query) || self.value.to_lowercase().contains(&query)
    }
}

/// The families a [`font_field`] offers: the theme's UI and monospace
/// fonts (stored as the CSS generics `sans-serif` and `monospace`, which
/// the Tauri app reads too), the stored family when it is neither of
/// those nor installed (another generic such as `serif`, or a font since
/// removed), then the installed `fonts`.
pub fn font_choices(fonts: &[SharedString], current: &str, theme: &Theme) -> Vec<FontChoice> {
    let resolve = |value: &str| {
        let font = FontConfig {
            font_family: value.to_string(),
            font_size: 0,
        };
        theme::resolve_font(&font, theme).0
    };
    let choice = |value: &str, label: &str| FontChoice {
        value: value.to_string().into(),
        label: label.to_string().into(),
        family: resolve(value),
    };
    let mut choices = vec![
        choice(SANS_FONT, "Theme font"),
        choice(MONO_FONT, "Theme monospace font"),
    ];
    let current = current.trim();
    let known = current.is_empty()
        || choices.iter().any(|c| c.value.as_ref() == current)
        || fonts.iter().any(|font| font.as_ref() == current);
    if !known {
        choices.push(choice(current, current));
    }
    choices.extend(fonts.iter().map(|font| choice(font, font)));
    choices
}

/// The Kit select a [`font_field`] draws.
pub type FontSelect = SelectState<SearchableVec<FontChoice>>;

/// The select of a [`font_field`], kept across renders by its key.
struct BoundFont {
    select: Entity<FontSelect>,
    /// The family last read from the config: the selection follows the
    /// config only when this changes, so it never clears a search query
    /// being typed.
    value: SharedString,
    _subscription: Subscription,
}

/// A font picker: a searchable list of `fonts` (and the theme's fonts, see
/// [`font_choices`]), each drawn in itself, with the chosen family shown in
/// itself and a preview line in the configured family and size below.
/// `get` reads the font setting, `set` stores a picked family (pass a
/// [`super::SettingsCtx::setter`]: a pick saves at once and the note or
/// chat redraws in it). `key` names its state, so it must be unique in the
/// view; `label` is the select's accessible name.
pub fn font_field(
    key: impl Into<SharedString>,
    label: impl Into<SharedString>,
    fonts: Vec<SharedString>,
    get: impl Fn(&App) -> FontConfig + 'static,
    set: impl Fn(SharedString, &mut App) + 'static,
) -> SettingField<SharedString> {
    let key: SharedString = key.into();
    let label: SharedString = label.into();
    let fonts = Rc::new(fonts);
    let set = Rc::new(set);
    SettingField::render(move |render, window, cx| {
        let font = get(cx);
        let value = SharedString::from(font.font_family.trim().to_string());
        let state = window.use_keyed_state(key.clone(), cx, {
            let fonts = fonts.clone();
            let set = set.clone();
            let value = value.clone();
            #[cfg(test)]
            let key = key.clone();
            move |window, cx| {
                let choices = font_choices(&fonts, &value, cx.theme());
                let selected = choices
                    .iter()
                    .position(|choice| choice.value == value)
                    .map(|row| IndexPath::default().row(row));
                let select = cx.new(|cx| {
                    SelectState::new(SearchableVec::new(choices), selected, window, cx)
                        .searchable(true)
                });
                #[cfg(test)]
                probe::record_font(key.clone(), select.clone());
                let _subscription = cx.subscribe(
                    &select,
                    move |_, _, event: &SelectEvent<SearchableVec<FontChoice>>, cx| {
                        let SelectEvent::Confirm(Some(family)) = event else {
                            return;
                        };
                        set(family.clone(), cx);
                    },
                );
                BoundFont {
                    select,
                    value,
                    _subscription,
                }
            }
        });
        // The config changed elsewhere: show its family as chosen, adding
        // it to the list when it is not there.
        if state.read(cx).value != value {
            let choices = font_choices(&fonts, &value, cx.theme());
            state.update(cx, |state, cx| {
                state.value = value.clone();
                state.select.update(cx, |select, cx| {
                    select.set_items(SearchableVec::new(choices), window, cx);
                    select.set_selected_value(&value, window, cx);
                });
            });
        }
        let select = state.read(cx).select.clone();
        let (family, size) = theme::resolve_font(&font, cx.theme());
        v_flex()
            .gap_1()
            .map(|this| {
                if render.layout() == Axis::Horizontal {
                    this.w_64()
                } else {
                    this.w_full()
                }
            })
            .child(
                Select::new(&select)
                    .accessibility_label(label.clone())
                    .search_placeholder("Search fonts…")
                    .menu_max_h(px(320.))
                    .disabled(render.is_disabled())
                    .with_size(render.size()),
            )
            .child(
                div()
                    .truncate()
                    .font_family(family)
                    .text_size(size)
                    .text_color(cx.theme().muted_foreground)
                    .child(FONT_PREVIEW),
            )
    })
}

/// What a keyboard-reachable choice of a custom field does when it is
/// clicked, or activated with Enter or Space while it has the focus.
type Pick = Rc<dyn Fn(&mut App)>;

/// The focus handles of a custom field's choices, kept across renders so
/// Tab reaches each choice.
struct ChoiceFocus(Vec<FocusHandle>);

fn choice_focus(
    key: impl Into<gpui::ElementId>,
    count: usize,
    window: &mut Window,
    cx: &mut App,
) -> Vec<FocusHandle> {
    window
        .use_keyed_state(key, cx, move |_, cx| {
            ChoiceFocus(
                (0..count)
                    .map(|_| cx.focus_handle().tab_stop(true))
                    .collect(),
            )
        })
        .read(cx)
        .0
        .clone()
}

/// Make `element` a choice: clickable, a tab stop, and activated with Enter
/// or Space. `selector` lets tests find it.
fn choice(
    element: gpui::Div,
    selector: String,
    focus: &FocusHandle,
    pick: Pick,
) -> gpui::Stateful<gpui::Div> {
    let id = SharedString::from(selector.clone());
    let on_key = pick.clone();
    element
        .id(id)
        .debug_selector(move || selector.clone())
        .track_focus(focus)
        .cursor_pointer()
        .on_click(move |_, _, cx| pick(cx))
        .on_key_down(move |event: &KeyDownEvent, _, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                on_key(cx);
                cx.stop_propagation();
            }
        })
}

/// The slider of a [`size_field`] and the size it shows.
struct BoundSlider {
    slider: Entity<SliderState>,
    /// The size the thumb is at.
    value: u8,
    /// The config's size when last looked at.
    saved: u8,
    _subscription: Subscription,
}

/// A size setting as a slider over `range` px, with the size beside it.
/// What it sizes follows the thumb while it is dragged (`preview` puts the
/// size into the [`ui::Sizes`] drawn); `set` saves it once, when the thumb
/// is released (or a key moved it).
pub fn size_field(
    key: &'static str,
    label: &'static str,
    range: SizeRange,
    get: impl Fn(&App) -> u8 + 'static,
    preview: fn(&mut ui::Sizes, f32),
    set: impl Fn(u8, &mut App) + 'static,
) -> SettingField<SharedString> {
    let set = Rc::new(set);
    SettingField::render(move |render, window, cx| {
        let value = get(cx);
        let state = window.use_keyed_state(key, cx, {
            let set = set.clone();
            move |_, cx| {
                let slider = cx.new(|_| {
                    SliderState::new()
                        .min(f32::from(range.min))
                        .max(f32::from(range.max))
                        .step(1.)
                        .default_value(f32::from(value))
                });
                #[cfg(test)]
                probe::record_slider(key, slider.clone());
                let _subscription = cx.subscribe(
                    &slider,
                    move |bound: &mut BoundSlider, _, event: &SliderEvent, cx| match event {
                        SliderEvent::Change(size) => {
                            bound.value = size.start().round() as u8;
                            let mut sizes = ui::sizes();
                            preview(&mut sizes, f32::from(bound.value));
                            ui::set_sizes(sizes, cx);
                            cx.notify();
                        }
                        SliderEvent::Release(size) => set(size.start().round() as u8, cx),
                    },
                );
                BoundSlider {
                    slider,
                    value,
                    saved: value,
                    _subscription,
                }
            }
        });
        // The config changed (not by a drag, which saves only when it
        // ends): the thumb follows.
        if state.read(cx).saved != value {
            state.update(cx, |bound, cx| {
                bound.saved = value;
                bound.value = value;
                bound.slider.update(cx, |slider, cx| {
                    slider.set_value(f32::from(value), window, cx)
                });
            });
        }
        let bound = state.read(cx);
        h_flex()
            .gap_3()
            .map(|this| {
                if render.layout() == Axis::Horizontal {
                    this.w_64()
                } else {
                    this.w_full()
                }
            })
            .child(
                Slider::new(&bound.slider)
                    .accessibility_label(label)
                    .disabled(render.is_disabled())
                    .flex_1(),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(36.))
                    .text_size(ui::TEXT_META)
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{} px", bound.value)),
            )
    })
}

/// The theme mode as a three-segment control: System, Light, Dark.
pub fn theme_mode_field(
    get: impl Fn(&App) -> ThemeChoice + 'static,
    set: impl Fn(ThemeChoice, &mut App) + 'static,
) -> SettingField<SharedString> {
    segmented_field(
        "theme-mode",
        ThemeChoice::ALL
            .into_iter()
            .map(|mode| (mode, mode.label(), mode.config_value()))
            .collect(),
        get,
        set,
    )
}

/// A choice of `choices` (each its value, label and the name its debug
/// selector `<key>-<name>` ends in) as a segmented control, the one `get`
/// reads selected. Each segment is a tab stop, picked with a click, Enter
/// or Space, which calls `set`.
fn segmented_field<T: Copy + PartialEq + 'static>(
    key: &'static str,
    choices: Vec<(T, &'static str, &'static str)>,
    get: impl Fn(&App) -> T + 'static,
    set: impl Fn(T, &mut App) + 'static,
) -> SettingField<SharedString> {
    let set = Rc::new(set);
    SettingField::render(move |_, window, cx| {
        let chosen = get(cx);
        let focus = choice_focus(key, choices.len(), window, cx);
        let ring = cx.theme().foreground;
        ui::segmented(cx).children(choices.iter().zip(focus).map(
            |(&(value, label, name), focus)| {
                let set = set.clone();
                let id = format!("{key}-{name}");
                let segment = ui::segment(id.clone(), label, value == chosen, cx)
                    .debug_selector(move || id.clone())
                    .track_focus(&focus)
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .focus_visible(move |segment| segment.border_color(ring));
                let pick: Pick = Rc::new(move |cx| set(value, cx));
                let on_key = pick.clone();
                segment.on_click(move |_, _, cx| pick(cx)).on_key_down(
                    move |event: &KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            on_key(cx);
                            cx.stop_propagation();
                        }
                    },
                )
            },
        ))
    })
}

/// The width and height of a flavour card's miniature window.
const CARD_SIZE: (f32, f32) = (136., 88.);

/// The four flavours as cards, each a miniature window in the flavour's own
/// colours ([`theme::flavour_colors`]) and the chosen accent. A click on a
/// dark card makes it the dark flavour; Latte is the light flavour and not a
/// choice. The light flavour and the chosen dark one are ringed. `get`
/// reads the dark flavour and the accent.
pub fn theme_cards(
    get: impl Fn(&App) -> (DarkFlavour, Accent) + 'static,
    set: impl Fn(DarkFlavour, &mut App) + 'static,
) -> SettingField<SharedString> {
    let set = Rc::new(set);
    SettingField::render(move |_, window, cx| {
        let (chosen, accent) = get(cx);
        let focus = choice_focus("theme-cards", DarkFlavour::ALL.len(), window, cx);
        let theme = cx.theme();
        let (ring, muted, keyboard) = (theme.primary, theme.muted_foreground, theme.foreground);
        let mut focus = focus.into_iter();
        let cards = theme::Flavour::ALL.into_iter().map(|flavour| {
            let colors = theme::flavour_colors(flavour);
            let accent = theme::accent_color(accent, flavour);
            let (ringed, role) = match flavour {
                theme::Flavour::Latte => (true, "Light"),
                theme::Flavour::Dark(dark) if dark == chosen => (true, "Dark"),
                theme::Flavour::Dark(_) => (false, ""),
            };
            let line = |width: f32, height: f32, color| {
                div()
                    .h(px(height))
                    .w(gpui::relative(width))
                    .rounded(px(3.))
                    .bg(color)
            };
            let miniature = div()
                .w(px(CARD_SIZE.0))
                .h(px(CARD_SIZE.1))
                .flex()
                .rounded(ui::RADIUS_CARD)
                .overflow_hidden()
                .bg(colors.base)
                .child(
                    v_flex()
                        .w(gpui::relative(0.34))
                        .h_full()
                        .gap(px(5.))
                        .px(px(7.))
                        .py(px(10.))
                        .bg(colors.mantle)
                        .child(line(0.7, 5., colors.line))
                        .child(line(0.9, 5., accent))
                        .child(line(0.6, 5., colors.line)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .gap(px(6.))
                        .px(px(10.))
                        .py(px(12.))
                        .child(line(0.6, 8., colors.text))
                        .child(line(0.95, 4., colors.line))
                        .child(line(0.8, 4., colors.line))
                        .child(line(0.4, 4., accent)),
                );
            // The ring is a border around the miniature, always there so a
            // pick does not move the cards.
            let card = v_flex()
                .gap_1p5()
                .child(
                    div()
                        .p(px(2.))
                        .rounded(ui::RADIUS_CARD + px(4.))
                        .border_2()
                        .border_color(if ringed {
                            ring
                        } else {
                            gpui::transparent_black()
                        })
                        .child(miniature),
                )
                .child(
                    h_flex()
                        .px_1()
                        .gap_1p5()
                        .items_baseline()
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(flavour.label()),
                        )
                        .child(div().text_size(ui::TEXT_META).text_color(muted).child(role)),
                );
            match flavour {
                theme::Flavour::Latte => card
                    .debug_selector(|| "flavour-card-latte".into())
                    .into_any_element(),
                theme::Flavour::Dark(dark) => {
                    // `choice_focus` made one handle per dark flavour, so
                    // there is always one; without it the card is not a
                    // choice.
                    let Some(focus) = focus.next() else {
                        return card.into_any_element();
                    };
                    let set = set.clone();
                    choice(
                        card.rounded(ui::RADIUS_CARD + px(4.))
                            .focus_visible(move |card| card.bg(keyboard.opacity(0.12))),
                        format!("flavour-card-{}", dark.config_value()),
                        &focus,
                        Rc::new(move |cx| set(dark, cx)),
                    )
                    .into_any_element()
                }
            }
        });
        h_flex()
            .w_full()
            .flex_wrap()
            .gap_3()
            .text_size(ui::TEXT_UI)
            .children(cards)
    })
}

/// The side of an accent swatch, and of the ring around it.
const SWATCH: f32 = 24.;
const SWATCH_RING: f32 = 32.;

/// The 14 accents as round swatches in the colours of the flavour the
/// window shows, the chosen one ringed, each named by its tooltip. They
/// wrap to two rows of seven.
pub fn accent_swatches(
    get: impl Fn(&App) -> Accent + 'static,
    set: impl Fn(Accent, &mut App) + 'static,
) -> SettingField<SharedString> {
    let set = Rc::new(set);
    SettingField::render(move |_, window, cx| {
        let chosen = get(cx);
        let flavour = theme::Flavour::current(cx);
        let focus = choice_focus("accent-swatches", Accent::ALL.len(), window, cx);
        let keyboard = cx.theme().foreground;
        let swatches = Accent::ALL.into_iter().zip(focus).map(|(accent, focus)| {
            let set = set.clone();
            let color = theme::accent_color(accent, flavour);
            let ring = div()
                .size(px(SWATCH_RING))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_2()
                .border_color(if accent == chosen {
                    color
                } else {
                    gpui::transparent_black()
                })
                .focus_visible(move |ring| ring.border_color(keyboard))
                .child(div().size(px(SWATCH)).rounded_full().bg(color));
            choice(
                ring,
                format!("accent-swatch-{}", accent.config_value()),
                &focus,
                Rc::new(move |cx| set(accent, cx)),
            )
            .tooltip(move |window, cx| Tooltip::new(accent.label()).build(window, cx))
        });
        h_flex()
            .flex_wrap()
            .w(px(SWATCH_RING * 7.))
            .children(swatches)
    })
}

/// A folder picker's choices, as (value, label), and the value of the one
/// that is checked.
pub struct FolderChoices {
    pub options: Vec<(SharedString, SharedString)>,
    pub selected: SharedString,
}

/// The choices of a folder setting whose normalized value is `configured`:
/// "None" (the empty value, which unsets it: never the cave root), then the
/// cave's `folders`. The configured folder is checked where a listed folder
/// is the same ([`same_folder`]: a stored `./Brain/` checks `Brain`); one
/// that does not exist stays selectable under "None", as normalized, as the
/// daily-note folder's picker keeps its folder.
pub fn folder_choices(folders: Vec<String>, configured: Option<String>) -> FolderChoices {
    let mut options: Vec<(SharedString, SharedString)> =
        vec![(SharedString::default(), "None".into())];
    let mut selected = SharedString::default();
    for folder in folders {
        if configured
            .as_deref()
            .is_some_and(|configured| same_folder(&folder, configured))
        {
            selected = folder.clone().into();
        }
        options.push((folder.clone().into(), folder.into()));
    }
    if let Some(configured) = configured.filter(|_| selected.is_empty()) {
        selected = configured.clone().into();
        options.insert(1, (configured.clone().into(), configured.into()));
    }
    FolderChoices { options, selected }
}

/// An optional folder setting's picker: the Kit's scrollable dropdown, as a
/// custom field so that tests find the button (`<id>`) and the menu's rows
/// (`<id>-none`, `<id>-<folder>`). `read` gives the normalized setting,
/// `write` stores a pick (`None` for "None"). A pick saves at once; the
/// folder already configured (in any spelling) leaves the config as it is.
pub fn folder_field(
    ctx: &SettingsCtx,
    id: &'static str,
    name: &'static str,
    choices: FolderChoices,
    read: fn(&AppConfig) -> Option<String>,
    write: fn(&mut AppConfig, Option<String>),
) -> SettingField<SharedString> {
    let set = Rc::new(ctx.setter(move |config, folder: SharedString| {
        if folder.is_empty() {
            write(config, None);
        } else if !read(config).is_some_and(|configured| same_folder(&folder, &configured)) {
            write(config, Some(folder.to_string()));
        }
    }));
    let FolderChoices { options, selected } = choices;
    SettingField::render(move |render, _, _| {
        let label = options
            .iter()
            .find(|(value, _)| *value == selected)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| selected.clone());
        let (options, selected, set) = (options.clone(), selected.clone(), set.clone());
        Button::new(id)
            .outline()
            .with_size(render.size())
            .when(render.layout() == Axis::Vertical, |button| button.w_full())
            .disabled(render.is_disabled())
            .accessibility_label(format!("{name}: {label}"))
            .dropdown_caret(true)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(label)
                    .debug_selector(move || id.into()),
            )
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let menu = options.iter().fold(menu, |menu, (value, label)| {
                    let selector = if value.is_empty() {
                        format!("{id}-none")
                    } else {
                        format!("{id}-{value}")
                    };
                    let (value, label, set) = (value.clone(), label.clone(), set.clone());
                    menu.item(
                        PopupMenuItem::element(move |_, _| {
                            let selector = selector.clone();
                            div()
                                .child(label.clone())
                                .debug_selector(move || selector.clone())
                        })
                        .checked(value == selected)
                        .on_click(move |_, _, cx| set(value.clone(), cx)),
                    )
                });
                menu.scrollable(true)
            })
    })
}
