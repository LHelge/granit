//! The composer's model picker: the model button opens a popover above it
//! with a search field and the selected provider's models in a GPUI Kit
//! `List`.
//!
//! The list holds the models once, when they are listed
//! ([`ModelPicker::set_models`]), and draws only its visible rows, so a
//! provider with hundreds of models (OpenRouter) costs the chat panel's
//! render nothing. Typing filters by name and id
//! ([`granit_core::agent::model_matches`]); Up/Down move the highlight,
//! Enter or a click picks the model, Escape or a click outside closes the
//! popover. On opening, the search field has the focus and the model in use
//! is highlighted and scrolled into view.

use gpui::{
    div, prelude::FluentBuilder as _, px, relative, Anchor, AnyWindowHandle, App, AppContext as _,
    Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, StyleRefinement,
    Styled as _, Subscription, Task, Window,
};
use gpui_kit::component::{
    button::Button,
    h_flex,
    list::{List, ListDelegate, ListEvent, ListItem, ListState},
    popover::Popover,
    ActiveTheme as _, Icon, IconName, IndexPath, Sizable as _,
};
use granit_core::agent::model_matches;
use granit_types::ModelInfo;

use super::ChatPanel;
use crate::ui;

/// How wide the popover is, whatever the panel's width.
const POPOVER_WIDTH: f32 = 280.;
/// How high the rows under the search field get before they scroll: with
/// the field, the popover stays at about 320 px.
const ROWS_MAX_HEIGHT: f32 = 280.;
/// What the list says when the search finds no model.
pub const NO_MATCH: &str = "No models match";

/// The list delegate: the provider's models and the search over them.
struct ModelRows {
    models: Vec<ModelInfo>,
    /// The indices into `models` of the models the query finds, in order.
    matched: Vec<usize>,
    query: String,
    /// The model in use, marked with a check.
    chosen: Option<String>,
}

impl ModelRows {
    fn new() -> Self {
        Self {
            models: Vec::new(),
            matched: Vec::new(),
            query: String::new(),
            chosen: None,
        }
    }

    fn refilter(&mut self) {
        self.matched = self
            .models
            .iter()
            .enumerate()
            .filter(|(_, model)| model_matches(model, &self.query))
            .map(|(index, _)| index)
            .collect();
    }

    /// The model shown at `row`.
    fn model(&self, row: usize) -> Option<&ModelInfo> {
        self.models.get(*self.matched.get(row)?)
    }

    /// The row of the model in use, if the query finds it.
    fn chosen_row(&self) -> Option<usize> {
        let chosen = self.chosen.as_deref()?;
        (0..self.matched.len()).find(|&row| self.model(row).is_some_and(|m| m.id == chosen))
    }
}

impl ListDelegate for ModelRows {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        query: &str,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.query = query.to_string();
        self.refilter();
        cx.notify();
        Task::ready(())
    }

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.matched.len()
    }

    /// The model's name (accent text and a check on the right for the model
    /// in use) and, when it differs, its id muted at the right.
    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let model = self.model(ix.row)?;
        let theme = cx.theme();
        let (primary, muted) = (theme.primary, theme.muted_foreground);
        let chosen = self.chosen.as_deref() == Some(model.id.as_str());
        let id = model
            .name
            .as_deref()
            .is_some_and(|name| name != model.id)
            .then(|| model.id.clone());
        let row = ix.row;
        Some(
            ui::kit_row(("chat-model-row", row)).child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .debug_selector(move || format!("chat-model-row-{row}"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(chosen, |name| name.text_color(primary))
                            .child(model.display_name().to_string()),
                    )
                    .when_some(id, |row, id| {
                        row.child(
                            div()
                                .min_w_0()
                                .max_w(relative(0.5))
                                .truncate()
                                .text_size(ui::TEXT_META)
                                .text_color(muted)
                                .child(id),
                        )
                    })
                    .when(chosen, |row| {
                        row.child(
                            Icon::new(IconName::Check)
                                .with_size(ui::row_mark_size())
                                .text_color(primary)
                                .flex_none(),
                        )
                    }),
            ),
        )
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div()
            .w_full()
            .px_2()
            .py_1p5()
            .text_size(ui::TEXT_META)
            .text_color(cx.theme().muted_foreground)
            .debug_selector(|| "chat-model-empty".into())
            .child(NO_MATCH)
    }

    fn set_selected_index(
        &mut self,
        _: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
    }
}

/// The picker's state, owned by the chat panel: the Kit list of models and
/// whether its popover is open. The picker subscribes to the list's
/// `ListEvent`s itself and hands a pick or Escape to the panel's handler,
/// which closes the popover; the panel opens and closes it.
pub struct ModelPicker {
    list: Entity<ListState<ModelRows>>,
    open: bool,
    /// The panel's window, for clearing the query of a popover that
    /// [`Self::set_models`] closed, which has no window at hand.
    window: AnyWindowHandle,
    /// The subscription to the list's events.
    _events: Subscription,
}

impl ModelPicker {
    /// The picker of the chat panel. `on_close` runs on the panel when the
    /// list closes the popover: with the id of the model picked (Enter or a
    /// click on a row), or `None` for Escape.
    pub fn new(
        window: &mut Window,
        cx: &mut Context<ChatPanel>,
        on_close: impl Fn(&mut ChatPanel, Option<String>, &mut Window, &mut Context<ChatPanel>)
            + 'static,
    ) -> Self {
        let list = cx.new(|cx| ListState::new(ModelRows::new(), window, cx).searchable(true));
        let events = cx.subscribe_in(
            &list,
            window,
            move |panel, list, event: &ListEvent, window, cx| {
                let picked = match event {
                    ListEvent::Confirm(ix) => list
                        .read(cx)
                        .delegate()
                        .model(ix.row)
                        .map(|model| model.id.clone()),
                    ListEvent::Cancel => None,
                    ListEvent::Select(_) => return,
                };
                on_close(panel, picked, window, cx);
            },
        );
        Self {
            list,
            open: false,
            window: window.window_handle(),
            _events: events,
        }
    }

    /// The provider's models, as listed.
    pub fn models<'a>(&self, cx: &'a App) -> &'a [ModelInfo] {
        &self.list.read(cx).delegate().models
    }

    /// Hold `models` (the provider's listing; empty while none is), filtered
    /// by the query typed. Without models there is nothing to pick: an open
    /// popover closes (the button that opens it is not drawn then), and its
    /// query is cleared once the window is free, before the next paint.
    pub fn set_models(&mut self, models: Vec<ModelInfo>, cx: &mut App) {
        if models.is_empty() && std::mem::replace(&mut self.open, false) {
            let (window, list) = (self.window, self.list.clone());
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| clear_query(&list, window, cx))
                    .ok();
            });
        }
        self.list.update(cx, |list, cx| {
            let rows = list.delegate_mut();
            rows.models = models;
            rows.refilter();
            cx.notify();
        });
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Open the popover with the model `chosen` (the one in use) marked,
    /// highlighted and scrolled into view (else the first model
    /// highlighted), and the focus in the search field.
    pub fn open(&mut self, chosen: Option<String>, window: &mut Window, cx: &mut App) {
        self.open = true;
        self.list.update(cx, |list, cx| {
            let rows = list.delegate_mut();
            rows.chosen = chosen;
            let row = rows
                .chosen_row()
                .or((!rows.matched.is_empty()).then_some(0))
                .map(|row| IndexPath::default().row(row));
            list.set_selected_index(row, window, cx);
            list.scroll_to_selected_item(window, cx);
            list.focus(window, cx);
        });
    }

    /// Close the popover; the next one opens without a query.
    pub fn close(&mut self, window: &mut Window, cx: &mut App) {
        if !std::mem::replace(&mut self.open, false) {
            return;
        }
        clear_query(&self.list, window, cx);
    }

    /// The popover around the model button `trigger`, opening above it;
    /// `on_open_change` hears the Kit's open and close (a click on the
    /// button, outside the popover, Escape).
    pub fn render(
        &self,
        trigger: Button,
        on_open_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Popover {
        let list = self.list.clone();
        Popover::new("chat-model-picker")
            .anchor(Anchor::BottomLeft)
            .trigger(trigger)
            // The button truncates inside the footer: its container must
            // be allowed to shrink.
            .trigger_style(StyleRefinement::default().min_w_0().max_w_full())
            .open(self.open)
            .on_open_change(on_open_change)
            .w(px(POPOVER_WIDTH))
            .p_1()
            .content(move |_, _, _| {
                List::new(&list)
                    .small()
                    .search_placeholder("Search models")
                    .max_h(px(ROWS_MAX_HEIGHT))
            })
    }

    /// The ids of the rows shown, for tests.
    #[cfg(test)]
    pub fn shown_ids(&self, cx: &App) -> Vec<String> {
        let rows = self.list.read(cx).delegate();
        (0..rows.matched.len())
            .filter_map(|row| rows.model(row).map(|model| model.id.clone()))
            .collect()
    }

    /// The highlighted row, for tests.
    #[cfg(test)]
    pub fn highlighted(&self, cx: &App) -> Option<usize> {
        self.list.read(cx).selected_index().map(|ix| ix.row)
    }

    /// Whether the search field has the focus, for tests.
    #[cfg(test)]
    pub fn search_focused(&self, window: &Window, cx: &App) -> bool {
        use gpui::Focusable as _;
        self.list.read(cx).focus_handle(cx).is_focused(window)
    }
}

/// Empty the search field of `list`, which shows every model again.
fn clear_query(list: &Entity<ListState<ModelRows>>, window: &mut Window, cx: &mut App) {
    list.update(cx, |list, cx| {
        if !list.delegate().query.is_empty() {
            list.set_query("", window, cx);
        }
    });
}

#[cfg(test)]
#[path = "model_picker_tests.rs"]
mod tests;
