//! The calendar of daily notes, at the bottom of the sidebar between the
//! selected panel and the note count: one month of ISO weeks, Monday first,
//! with week numbers. Days that have a daily note are bold, today is
//! outlined in the accent and the open note's day is filled with it. A
//! click on a day opens that day's note, creating it from the daily-note
//! template when it does not exist yet ([`crate::cave_ops::open_daily_note`]);
//! the sidebar header's daily-note button does the same for today
//! ([`CalendarPanel::open_today`]).
//!
//! The calendar folds to its header row (the month, previous/next and the
//! fold chevron), saved in the cave's `sidebar.calendar_visible`. Folded, or
//! while the sidebar is hidden, it does not re-read the daily notes; a cave
//! change marks it stale and it rereads when it shows its grid again, as
//! the list panels do ([`CalendarPanel::set_visible`]). When the window is
//! too short for the grid and a usable panel above it, the grid hides
//! without changing the saved setting.
//!
//! The month grid is the core's ([`granit_core::calendar::Month`]); the
//! marked days are the core's [`granit_core::cave::Cave::daily_note_slugs`].

use std::collections::HashSet;

use gpui::{
    div, prelude::FluentBuilder as _, px, Context, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Window,
};
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    h_flex, v_flex, ActiveTheme, IconName, Sizable,
};
use granit_core::calendar::{today_slug, Month, Week, WEEKDAYS};
use granit_core::cave::CaveError;
use log::warn;

use super::{error_line, Freshness, PanelEvent};
use crate::cave_ops;
use crate::config_ops;
use crate::events::{CaveEvent, CaveEvents};
use crate::host::Host;
use crate::ui;
use crate::workspace::{sidebar_chrome_height, MIN_PANEL_HEIGHT};

/// The height of a day cell.
const CELL_HEIGHT: Pixels = px(22.);
/// The gap between the cells.
const CELL_GAP: Pixels = px(1.);
/// The vertical padding of the grid.
const GRID_PADDING: Pixels = px(4.);
/// The height of the header row and the side of its buttons.
const HEADER_ROW: Pixels = px(24.);
/// What the folded calendar adds to its [`HEADER_ROW`]: the padding above
/// the row (8) and below the block (4), and the top border.
const FOLDED_CHROME: Pixels = px(8. + 4. + 1.);

pub struct CalendarPanel {
    month: Month,
    /// The daily notes that exist.
    notes: HashSet<String>,
    /// The open note, filled when it is a day of the month.
    active: Option<String>,
    error: Option<SharedString>,
    /// Whether the grid is unfolded (the cave's `sidebar.calendar_visible`).
    unfolded: bool,
    /// Whether the sidebar shows the calendar.
    visible: bool,
    /// Whether the grid is shown (unfolded, in a shown sidebar), and
    /// whether the cave changed while it was not.
    freshness: Freshness,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PanelEvent> for CalendarPanel {}

impl CalendarPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![cx.subscribe(&CaveEvents::entity(cx), |this, _, event, cx| {
            if *event == CaveEvent::Opened {
                this.month = Month::current();
                this.error = None;
                this.unfolded = Host::core(cx).lock_config().sidebar.calendar_visible;
                // The setting may have folded or unfolded the grid; the
                // cave change below decides whether to read.
                this.grid_shown();
            }
            if this.freshness.changed() {
                this.refresh(cx);
            } else {
                cx.notify();
            }
        })];
        Self {
            month: Month::current(),
            notes: HashSet::new(),
            active: None,
            error: None,
            unfolded: true,
            // The workspace tells it once a cave is open.
            visible: false,
            freshness: Freshness::unread(),
            _subscriptions: subscriptions,
        }
    }

    /// Tell the freshness whether the grid, and so the daily notes, is
    /// shown now: the grid is unfolded and the sidebar is shown. True when
    /// the daily notes must be read now ([`Freshness::show`]).
    fn grid_shown(&mut self) -> bool {
        self.freshness.show(self.visible && self.unfolded)
    }

    /// Whether the sidebar shows the calendar; shown again after a cave
    /// change, it rereads the daily notes.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        if self.grid_shown() {
            self.refresh(cx);
        }
    }

    /// Fold the calendar to its header row, or unfold it, and remember it in
    /// the cave's config (`sidebar.calendar_visible`).
    pub fn toggle_fold(&mut self, cx: &mut Context<Self>) {
        self.unfolded = !self.unfolded;
        let unfolded = self.unfolded;
        if let Err(err) =
            config_ops::update_config(cx, |config| config.sidebar.calendar_visible = unfolded)
        {
            warn!("Could not remember the calendar: {err}");
        }
        if self.grid_shown() {
            self.refresh(cx);
        }
        cx.notify();
    }

    /// Whether the grid is unfolded.
    #[cfg(test)]
    pub fn unfolded(&self) -> bool {
        self.unfolded
    }

    /// Re-read which days have a note.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.notes = match cave_ops::daily_note_slugs(cx) {
            Ok(notes) => {
                self.error = None;
                notes
            }
            Err(CaveError::NoCaveOpen) => HashSet::new(),
            Err(err) => {
                warn!("Could not list the daily notes: {err}");
                self.error = Some(format!("Could not list the daily notes: {err}").into());
                HashSet::new()
            }
        };
        cx.notify();
    }

    /// The note open in the main area changed.
    pub fn set_active(&mut self, slug: Option<String>, cx: &mut Context<Self>) {
        self.active = slug;
        cx.notify();
    }

    /// Show `month`.
    pub fn show_month(&mut self, month: Month, cx: &mut Context<Self>) {
        self.month = month;
        cx.notify();
    }

    /// The month shown.
    #[cfg(test)]
    pub fn month(&self) -> Month {
        self.month
    }

    /// The days of the shown month that have a note, for tests.
    #[cfg(test)]
    pub fn marked_days(&self) -> Vec<String> {
        let mut days: Vec<String> = self
            .month
            .weeks()
            .into_iter()
            .flat_map(|week| week.days)
            .filter(|day| day.in_month && self.notes.contains(&day.slug))
            .map(|day| day.slug)
            .collect();
        days.sort();
        days
    }

    #[cfg(test)]
    pub fn error(&self) -> Option<&SharedString> {
        self.error.as_ref()
    }

    /// Open (or create) the daily note of `slug` (`YYYY-MM-DD`).
    pub fn open_day(&mut self, slug: &str, cx: &mut Context<Self>) {
        match cave_ops::open_daily_note(Some(slug), cx) {
            Ok(meta) => {
                self.error = None;
                cx.emit(PanelEvent::OpenNote {
                    slug: meta.slug,
                    reveal: None,
                });
            }
            Err(err) => {
                warn!("Could not open the daily note of {slug}: {err}");
                self.error = Some(format!("Could not open the daily note: {err}").into());
            }
        }
        cx.notify();
    }

    /// Open today's daily note, creating it from the daily-note template
    /// when missing, and show this month (the sidebar header's daily-note
    /// button).
    pub fn open_today(&mut self, cx: &mut Context<Self>) {
        self.month = Month::current();
        self.open_day(&today_slug(), cx);
    }

    /// Whether the window leaves room for a grid of `weeks` weeks below a
    /// panel of at least [`MIN_PANEL_HEIGHT`].
    fn grid_fits(weeks: usize, window: &Window) -> bool {
        let rows = (weeks + 1) as f32;
        let grid = (CELL_HEIGHT + CELL_GAP) * rows + GRID_PADDING * 2.;
        let folded = HEADER_ROW + FOLDED_CHROME;
        window.viewport_size().height >= sidebar_chrome_height() + MIN_PANEL_HEIGHT + folded + grid
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (fold_icon, fold_tooltip) = if self.unfolded {
            (IconName::ChevronDown, "Fold calendar")
        } else {
            (IconName::ChevronUp, "Show calendar")
        };
        let button = |id: &'static str, icon: IconName, tooltip: &'static str| {
            ui::icon_button(id, icon, tooltip).size(HEADER_ROW)
        };
        h_flex()
            .h(HEADER_ROW)
            .child(
                Button::new("calendar-month")
                    .ghost()
                    .xsmall()
                    .tooltip("Go to this month")
                    .on_click(cx.listener(|this, _, _, cx| this.show_month(Month::current(), cx)))
                    .child(
                        div()
                            .text_size(ui::TEXT_META)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.month.title()),
                    ),
            )
            .child(div().flex_1())
            .child(
                button("calendar-prev", IconName::ChevronLeft, "Previous month").on_click(
                    cx.listener(|this, _, _, cx| {
                        let month = this.month.prev();
                        this.show_month(month, cx)
                    }),
                ),
            )
            .child(
                button("calendar-next", IconName::ChevronRight, "Next month").on_click(
                    cx.listener(|this, _, _, cx| {
                        let month = this.month.next();
                        this.show_month(month, cx)
                    }),
                ),
            )
            .child(
                button("calendar-fold", fold_icon, fold_tooltip)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_fold(cx))),
            )
    }

    fn render_grid(&self, weeks: Vec<Week>, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let today = today_slug();
        let hover = ui::surface_inset(&theme);
        let cell = || {
            div()
                .flex_1()
                .min_w_0()
                .h(CELL_HEIGHT)
                .flex()
                .items_center()
                .justify_center()
                .rounded(ui::RADIUS_ROW)
                .text_size(ui::TEXT_LABEL)
        };
        let row = || h_flex().gap(CELL_GAP);
        let heading = row()
            .text_color(theme.muted_foreground)
            .child(cell().child("Wk"))
            .children(WEEKDAYS.iter().map(|day| cell().child(*day)));
        let weeks = weeks.into_iter().map(|week| {
            row()
                .child(
                    cell()
                        .text_color(theme.muted_foreground)
                        .child(week.number.to_string()),
                )
                .children(week.days.into_iter().map(|day| {
                    let has_note = self.notes.contains(&day.slug);
                    let is_active = self.active.as_deref() == Some(day.slug.as_str());
                    let slug = day.slug.clone();
                    // The whole cell is the button.
                    cell()
                        .id(SharedString::from(format!("day-{}", day.slug)))
                        .cursor_pointer()
                        .text_color(theme.foreground)
                        .when(!day.in_month, |this| {
                            this.text_color(theme.muted_foreground)
                        })
                        .when(has_note, |this| this.font_weight(FontWeight::BOLD))
                        .when(day.slug == today, |this| {
                            this.border_1().border_color(theme.primary)
                        })
                        .when(is_active, |this| {
                            this.bg(theme.primary)
                                .text_color(theme.primary_foreground)
                                .font_weight(FontWeight::BOLD)
                        })
                        .when(!is_active, |this| this.hover(move |this| this.bg(hover)))
                        .on_click(cx.listener(move |this, _, _, cx| this.open_day(&slug, cx)))
                        .child(day.day.to_string())
                }))
        });
        v_flex()
            .debug_selector(|| "calendar-grid".into())
            .gap(CELL_GAP)
            .py(GRID_PADDING)
            .child(heading)
            .children(weeks)
    }
}

impl Render for CalendarPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weeks = self.month.weeks();
        let grid = (self.unfolded && Self::grid_fits(weeks.len(), window))
            .then(|| self.render_grid(weeks, cx));
        v_flex()
            .debug_selector(|| "calendar".into())
            .flex_none()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .pt_2()
                    .px_3()
                    .pb_1()
                    .child(self.render_header(cx))
                    .children(grid),
            )
            .children(error_line(self.error.clone(), cx))
    }
}
