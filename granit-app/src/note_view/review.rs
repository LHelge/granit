//! The review of the agent's staged changes to the open note, shown instead
//! of the editor while the note has any: a bar ("N changes to review", the
//! line counts, previous/next, Reject all, Keep all) and one card per
//! change, with its context lines, the removed lines struck through on a
//! red tint and the added lines on a green tint, and Keep / Reject.
//!
//! The lines are the note's markdown source as plain text in the note font
//! (code-block and table lines in the monospace font), not a live preview:
//! zorite-editor can neither tint lines nor be made read-only. The `+` / `−`
//! gutter signs and the strikethrough carry the meaning besides the colours.
//!
//! What is staged lives in granit-core (`PendingEdits`); the view reads and
//! changes it only through [`crate::review_ops`], and re-reads it on every
//! cave event ([`NoteView::refresh_review`], from `load` and `reload`).
//! The rows are drawn by a GPUI `list`, one item per line, so a change of
//! thousands of lines still scrolls; a card is its head row, its line rows
//! (which carry the side borders) and an end row.

use std::ops::Range;

use gpui::{
    div, list, prelude::FluentBuilder as _, px, AnyElement, Context, FontWeight, HighlightStyle,
    InteractiveElement as _, IntoElement, ListAlignment, ListState, MouseButton,
    ParentElement as _, SharedString, Styled as _, StyledText, Window,
};
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    h_flex, v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
};
use granit_core::cave::Change;

use super::{
    style, KeepChange, NextChange, Note, NoteView, PreviousChange, RejectChange, PAGE_PADDING,
    PAGE_WIDTH,
};
use crate::assets::AppIcon;
use crate::host::Host;
use crate::{review_ops, ui};

/// The key context of the review; its bindings apply while it has focus.
pub const REVIEW_KEY_CONTEXT: &str = "NoteReview";

/// Why find and copy are off while the review shows.
pub(super) const REVIEWING_TOOLTIP: &str = "Not available while reviewing the agent's changes";

/// Shown when the note changed on disk under the staged edit.
const BASE_CHANGED: &str = "This note changed on disk after the agent edited it, so its changes \
                            no longer fit. Reject all to discard them.";

/// How much of the success / danger colour tints an added / removed line,
/// and a changed word in it.
const LINE_TINT: f32 = 0.15;
const WORD_TINT: f32 = 0.30;

/// The width of the `+` / `−` gutter.
const GUTTER: gpui::Pixels = px(28.);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LineKind {
    Context,
    Removed,
    Added,
}

/// One item of the review list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Row {
    /// The note's header (icon, title, tags, dates).
    Header,
    /// A card's head: "Change N", Reject and Keep.
    ChangeHead(usize),
    /// One line of a card.
    Line {
        change: usize,
        kind: LineKind,
        text: SharedString,
        /// The changed words of a one-line replacement.
        marks: Vec<Range<usize>>,
        /// A code-block or table line, drawn in the monospace font.
        mono: bool,
    },
    /// A card's rounded bottom edge.
    ChangeEnd(usize),
    /// Space below the last card.
    Tail,
}

/// The review of one note's staged changes.
pub(super) struct Review {
    slug: String,
    changes: Vec<Change>,
    rows: Vec<Row>,
    list: ListState,
    /// The highlighted change, an index into `changes`.
    current: usize,
    /// Why the last keep failed.
    error: Option<SharedString>,
    /// The note changed on disk under the staged edit: nothing can be kept.
    base_changed: bool,
}

impl Review {
    fn new(slug: String) -> Self {
        Self {
            slug,
            changes: Vec::new(),
            rows: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            current: 0,
            error: None,
            base_changed: false,
        }
    }

    /// Show `changes`. The current change stays current if it is still
    /// there; otherwise the one now at its place is.
    fn set(&mut self, changes: Vec<Change>, mono: (Vec<bool>, Vec<bool>), base_changed: bool) {
        let same = |a: &Change, b: &Change| {
            a.line == b.line && a.removed == b.removed && a.added == b.added
        };
        let current = self
            .changes
            .get(self.current)
            .and_then(|current| changes.iter().position(|change| same(change, current)))
            .unwrap_or(self.current)
            .min(changes.len().saturating_sub(1));
        let rows = build_rows(&changes, &mono.0, &mono.1);
        if rows != self.rows {
            // Replacing the items resets the list to its top: stay where
            // the reader was.
            let top = self.list.logical_scroll_top();
            self.list.splice(0..self.rows.len(), rows.len());
            self.list.scroll_to(top);
            self.rows = rows;
        }
        self.changes = changes;
        self.current = current;
        self.base_changed = base_changed;
    }

    /// Lines added and removed over all changes.
    fn counts(&self) -> (usize, usize) {
        self.changes
            .iter()
            .fold((0, 0), |(added, removed), change| {
                (added + change.added.len(), removed + change.removed.len())
            })
    }

    /// Scroll the current change into view: its head, and its end when the
    /// card fits.
    fn reveal_current(&self) {
        let row_of = |wanted: Row| self.rows.iter().position(|row| *row == wanted);
        if let Some(end) = row_of(Row::ChangeEnd(self.current)) {
            self.list.scroll_to_reveal_item(end);
        }
        if let Some(head) = row_of(Row::ChangeHead(self.current)) {
            self.list.scroll_to_reveal_item(head);
        }
    }
}

/// The list items for `changes`. `base_mono` / `proposed_mono` say which
/// lines of the body on disk / the proposed body are code or table lines.
fn build_rows(changes: &[Change], base_mono: &[bool], proposed_mono: &[bool]) -> Vec<Row> {
    let mono = |lines: &[bool], line: usize| lines.get(line).copied().unwrap_or(false);
    let line = |change: usize, kind, text: &str, marks: Vec<Range<usize>>, mono| Row::Line {
        change,
        kind,
        text: SharedString::from(text.to_string()),
        marks,
        mono,
    };
    let mut rows = vec![Row::Header];
    // How far the proposed body's lines are from the base's at this change.
    let mut shift = 0isize;
    for (index, change) in changes.iter().enumerate() {
        rows.push(Row::ChangeHead(index));
        let before = change.line - change.context_before.len().min(change.line);
        for (at, text) in change.context_before.iter().enumerate() {
            let mono = mono(base_mono, before + at);
            rows.push(line(index, LineKind::Context, text, Vec::new(), mono));
        }
        let words = change.words.as_ref();
        for (at, text) in change.removed.iter().enumerate() {
            let marks = words.map(|words| words.removed.clone()).unwrap_or_default();
            let mono = mono(base_mono, change.line + at);
            rows.push(line(index, LineKind::Removed, text, marks, mono));
        }
        let proposed_line = change.line.saturating_add_signed(shift);
        for (at, text) in change.added.iter().enumerate() {
            let marks = words.map(|words| words.added.clone()).unwrap_or_default();
            let mono = mono(proposed_mono, proposed_line + at);
            rows.push(line(index, LineKind::Added, text, marks, mono));
        }
        let after = change.line + change.removed.len();
        for (at, text) in change.context_after.iter().enumerate() {
            let mono = mono(base_mono, after + at);
            rows.push(line(index, LineKind::Context, text, Vec::new(), mono));
        }
        shift += change.added.len() as isize - change.removed.len() as isize;
        rows.push(Row::ChangeEnd(index));
    }
    rows.push(Row::Tail);
    rows
}

impl NoteView {
    /// Whether the open note shows the review of the agent's changes
    /// instead of the editor.
    pub fn reviewing(&self) -> bool {
        self.review.is_some()
    }

    /// Re-read the open note's staged changes: start, update or end the
    /// review. Starting one writes the editor's pending edits first, since
    /// the editor is not shown (and cannot be typed in) while it lasts.
    pub(super) fn refresh_review(&mut self, cx: &mut Context<Self>) {
        let slug = match &self.note {
            Note::Loaded(_) => self.slug().map(str::to_string),
            _ => None,
        };
        let changes = slug
            .as_deref()
            .map(|slug| review_ops::changes(slug, cx))
            .unwrap_or_default();
        let Some(slug) = slug.filter(|_| !changes.is_empty()) else {
            if self.review.take().is_some() {
                cx.notify();
            }
            return;
        };
        if self
            .review
            .as_ref()
            .is_none_or(|review| review.slug != slug)
        {
            // Edits that cannot be written stay in the editor, with the
            // failure in the top bar; the review starts once they are.
            if let super::FlushOutcome::Failed(_) = self.flush(cx) {
                self.review = None;
                cx.notify();
                return;
            }
            self.completion = None;
            self.find = None;
            self.review = Some(Review::new(slug.clone()));
            self.review_wants_focus = true;
        }
        let mono = review_ops::preformatted_lines(&slug, cx);
        let base_changed = review_ops::base_changed(&slug, cx);
        if let Some(review) = &mut self.review {
            review.set(changes, mono, base_changed);
        }
        cx.notify();
    }

    /// Make the next (`delta` 1) or previous (-1) change current, wrapping
    /// around, and scroll it into view.
    pub fn step_change(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(review) = &mut self.review else {
            return;
        };
        let count = review.changes.len() as isize;
        if count == 0 {
            return;
        }
        review.current = (review.current as isize + delta).rem_euclid(count) as usize;
        review.reveal_current();
        cx.notify();
    }

    /// Run a review operation on the reviewed note and show its failure in
    /// the review bar.
    fn review_op(
        &mut self,
        cx: &mut Context<Self>,
        op: impl FnOnce(&str, &mut gpui::App) -> Result<(), granit_core::cave::CaveError>,
    ) {
        let Some(slug) = self.review.as_ref().map(|review| review.slug.clone()) else {
            return;
        };
        let result = op(&slug, cx);
        // The operation announced the change; show what is left now, so the
        // next key acts on the list the user sees.
        self.refresh_review(cx);
        if let Some(review) = &mut self.review {
            review.error = result.err().map(|err| err.to_string().into());
            review.reveal_current();
        }
        cx.notify();
    }

    /// Keep change `index`: it is written to the note.
    pub fn keep_change(&mut self, index: usize, cx: &mut Context<Self>) {
        self.review_op(cx, |slug, cx| review_ops::keep(slug, index, cx));
    }

    /// Reject change `index`: it is dropped from the agent's proposal.
    pub fn reject_change(&mut self, index: usize, cx: &mut Context<Self>) {
        self.review_op(cx, |slug, cx| review_ops::reject(slug, index, cx));
    }

    /// Keep every change of the note.
    pub fn keep_all_changes(&mut self, cx: &mut Context<Self>) {
        self.review_op(cx, review_ops::keep_all);
    }

    /// Reject every change of the note.
    pub fn reject_all_changes(&mut self, cx: &mut Context<Self>) {
        self.review_op(cx, |slug, cx| {
            review_ops::reject_all(slug, cx);
            Ok(())
        });
    }

    /// Whether the review's keys act now: only with the focus on the review
    /// itself. With it in the header (the title or a tag being typed) the
    /// key goes on to whoever else binds it.
    fn review_has_keys(&self, window: &Window, cx: &mut Context<Self>) -> bool {
        let has_keys = self.review_focus.is_focused(window);
        if !has_keys {
            cx.propagate();
        }
        has_keys
    }

    fn current_change(&self) -> Option<usize> {
        self.review.as_ref().map(|review| review.current)
    }

    pub(super) fn on_next_change(
        &mut self,
        _: &NextChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.review_has_keys(window, cx) {
            return;
        }
        self.step_change(1, cx);
    }

    pub(super) fn on_previous_change(
        &mut self,
        _: &PreviousChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.review_has_keys(window, cx) {
            return;
        }
        self.step_change(-1, cx);
    }

    pub(super) fn on_keep_change(
        &mut self,
        _: &KeepChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.review_has_keys(window, cx) {
            return;
        }
        if let Some(index) = self.current_change() {
            self.keep_change(index, cx);
        }
    }

    pub(super) fn on_reject_change(
        &mut self,
        _: &RejectChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.review_has_keys(window, cx) {
            return;
        }
        if let Some(index) = self.current_change() {
            self.reject_change(index, cx);
        }
    }

    /// Move the focus with the review: into it when it replaces a focused
    /// editor (so its keys work at once), and back to the editor when it
    /// ends. Focus elsewhere (the chat input) is left alone.
    pub(super) fn sync_review_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui::Focusable as _;
        let editor = self
            .editor
            .as_ref()
            .map(|editor| editor.read(cx).focus_handle(cx));
        if self.review.is_some() {
            if std::mem::take(&mut self.review_wants_focus)
                && editor.is_some_and(|editor| editor.contains_focused(window, cx))
            {
                window.focus(&self.review_focus, cx);
            }
        } else if self.review_focus.is_focused(window) {
            if let Some(editor) = editor {
                window.focus(&editor, cx);
            }
        }
    }

    /// The number of changes, the current one and the review bar's message,
    /// for tests.
    #[cfg(test)]
    pub(super) fn review_state(&self) -> Option<(usize, usize, Option<String>)> {
        self.review.as_ref().map(|review| {
            let message = match (&review.error, review.base_changed) {
                (Some(error), _) => Some(error.to_string()),
                (None, true) => Some(BASE_CHANGED.to_string()),
                (None, false) => None,
            };
            (review.changes.len(), review.current, message)
        })
    }

    /// The review's lines as `(sign, text, monospace)`, for tests.
    #[cfg(test)]
    pub(super) fn review_lines(&self) -> Vec<(char, String, bool)> {
        let rows = self.review.as_ref().map(|review| review.rows.as_slice());
        rows.unwrap_or_default()
            .iter()
            .filter_map(|row| match row {
                Row::Line {
                    kind, text, mono, ..
                } => Some((sign(*kind), text.to_string(), *mono)),
                _ => None,
            })
            .collect()
    }

    /// The review: its bar and the list of changes, in place of the find
    /// bar and the editor.
    pub(super) fn render_review(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let review = self.review.as_ref()?;
        let rows = list(
            review.list.clone(),
            cx.processor(|this, index: usize, _, cx| this.render_review_row(index, cx)),
        )
        .size_full();
        let focus = self.review_focus.clone();
        Some(
            v_flex()
                .debug_selector(|| "note-review".into())
                .key_context(REVIEW_KEY_CONTEXT)
                .track_focus(&self.review_focus)
                .on_action(cx.listener(Self::on_next_change))
                .on_action(cx.listener(Self::on_previous_change))
                .on_action(cx.listener(Self::on_keep_change))
                .on_action(cx.listener(Self::on_reject_change))
                // A press anywhere in the review gives it the keys.
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    if !focus.contains_focused(window, cx) {
                        window.focus(&focus, cx);
                    }
                })
                .flex_1()
                .min_h_0()
                .child(self.render_review_bar(review, cx))
                .child(div().flex_1().min_h_0().child(rows))
                .into_any_element(),
        )
    }

    /// The bar above the changes: how many there are, the line counts, the
    /// current one with previous/next, and Reject all / Keep all.
    fn render_review_bar(&self, review: &Review, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let count = review.changes.len();
        let (added, removed) = review.counts();
        let title = match count {
            1 => "1 change to review".to_string(),
            count => format!("{count} changes to review"),
        };
        let message = match (&review.error, review.base_changed) {
            (Some(error), _) => Some(error.clone()),
            (None, true) => Some(BASE_CHANGED.into()),
            (None, false) => None,
        };
        let bar = h_flex()
            .flex_wrap()
            .gap_2()
            .pl(px(14.))
            .pr_2()
            .py_2()
            .child(
                Icon::new(AppIcon::Bot)
                    .with_size(ui::icon_size())
                    .text_color(theme.primary),
            )
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(
                h_flex()
                    .gap_1()
                    .text_color(muted)
                    .child(div().text_color(theme.success).child(format!("+{added}")))
                    .child(
                        div()
                            .text_color(theme.danger)
                            .child(format!("\u{2212}{removed}")),
                    )
                    .child("lines · the note on disk is unchanged until you keep them"),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_size(ui::TEXT_META)
                    .text_color(muted)
                    .child(format!("{} of {count}", review.current + 1)),
            )
            .child(
                ui::icon_button("review-previous", IconName::ChevronUp, "Previous change")
                    .on_click(cx.listener(|this, _, _, cx| this.step_change(-1, cx))),
            )
            .child(
                ui::icon_button("review-next", IconName::ChevronDown, "Next change")
                    .on_click(cx.listener(|this, _, _, cx| this.step_change(1, cx))),
            )
            .child(
                Button::new("review-reject-all")
                    .outline()
                    .small()
                    .label("Reject all")
                    .on_click(cx.listener(|this, _, _, cx| this.reject_all_changes(cx))),
            )
            .child(
                Button::new("review-keep-all")
                    .primary()
                    .small()
                    .label("Keep all")
                    .disabled(review.base_changed)
                    .on_click(cx.listener(|this, _, _, cx| this.keep_all_changes(cx))),
            );
        div().flex_none().px_5().pb_2().child(
            v_flex()
                .rounded(ui::RADIUS_CARD)
                .bg(ui::surface_panel(theme))
                .border_1()
                .border_color(theme.border)
                .text_size(ui::TEXT_UI)
                .child(bar)
                .children(message.map(|message| {
                    div()
                        .debug_selector(|| "review-message".into())
                        .pl(px(14.))
                        .pr_2()
                        .pb_2()
                        .text_size(ui::TEXT_META)
                        .text_color(theme.danger)
                        .child(message)
                })),
        )
    }

    /// One item of the review list, in the page's centred column.
    fn render_review_row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let column = || {
            div()
                .w_full()
                .max_w(PAGE_WIDTH + PAGE_PADDING * 2.)
                .mx_auto()
                .px(PAGE_PADDING)
        };
        let (Some(review), Note::Loaded(loaded)) = (&self.review, &self.note) else {
            return div().into_any_element();
        };
        let Some(row) = review.rows.get(index) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        // The current change is bordered in the accent.
        let edge = |change: usize| {
            if change == review.current {
                theme.primary
            } else {
                theme.border
            }
        };
        match row {
            Row::Header => column()
                .pt_8()
                .child(self.render_header(&loaded.session, cx))
                .into_any_element(),
            Row::Tail => div().h(px(80.)).into_any_element(),
            Row::ChangeHead(change) => {
                let change = *change;
                let line = review.changes.get(change).map_or(0, |change| change.line);
                let head = h_flex()
                    .mt_3()
                    .h(px(34.))
                    .pl_3()
                    .pr_2()
                    .gap_2()
                    .rounded_t(ui::RADIUS_CARD)
                    .bg(ui::surface_panel(theme))
                    .border_1()
                    .border_color(edge(change))
                    .text_size(ui::TEXT_META)
                    .text_color(theme.muted_foreground)
                    .child(format!("Change {} · line {}", change + 1, line + 1))
                    .child(div().flex_1())
                    .child(
                        Button::new(("review-reject", change))
                            .outline()
                            .small()
                            .label("Reject")
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.reject_change(change, cx)),
                            ),
                    )
                    .child(
                        Button::new(("review-keep", change))
                            .primary()
                            .small()
                            .label("Keep")
                            .disabled(review.base_changed)
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.keep_change(change, cx)),
                            ),
                    );
                column().child(head).into_any_element()
            }
            Row::ChangeEnd(change) => column()
                .child(
                    div()
                        .h(px(8.))
                        .rounded_b(ui::RADIUS_CARD)
                        .border_1()
                        .border_t_0()
                        .border_color(edge(*change)),
                )
                .into_any_element(),
            Row::Line {
                change,
                kind,
                text,
                marks,
                mono,
            } => {
                let font = Host::core(cx).lock_config().reading_font.clone();
                let (family, size) = style::editor_font(&font, theme);
                let mono_family = theme.mono_font_family.clone();
                let (tint, sign_color, mark) = match kind {
                    LineKind::Context => (None, theme.muted_foreground, None),
                    LineKind::Removed => (
                        Some(theme.danger.opacity(LINE_TINT)),
                        theme.danger,
                        Some(theme.danger.opacity(WORD_TINT)),
                    ),
                    LineKind::Added => (
                        Some(theme.success.opacity(LINE_TINT)),
                        theme.success,
                        Some(theme.success.opacity(WORD_TINT)),
                    ),
                };
                let removed = *kind == LineKind::Removed;
                let highlights = marks
                    .iter()
                    .filter(|range| {
                        text.is_char_boundary(range.start) && text.is_char_boundary(range.end)
                    })
                    .map(|range| {
                        (
                            range.clone(),
                            HighlightStyle {
                                background_color: mark,
                                ..Default::default()
                            },
                        )
                    })
                    .collect::<Vec<_>>();
                // An empty line still takes a line's height.
                let shown: SharedString = if text.is_empty() {
                    " ".into()
                } else {
                    text.clone()
                };
                let body = div()
                    .flex_1()
                    .min_w_0()
                    .pr_4()
                    .py(px(1.))
                    .map(|body| {
                        if *mono {
                            body.font_family(mono_family.clone()).text_size(size * 0.85)
                        } else {
                            body.font_family(family).text_size(size)
                        }
                    })
                    .text_color(if removed {
                        theme.muted_foreground
                    } else {
                        theme.foreground
                    })
                    .when(removed, |body| body.line_through())
                    .child(StyledText::new(shown).with_highlights(highlights));
                let line = h_flex()
                    .items_start()
                    .border_x_1()
                    .border_color(edge(*change))
                    .when_some(tint, |line, tint| line.bg(tint))
                    .child(
                        div()
                            .flex_none()
                            .w(GUTTER)
                            .py(px(1.))
                            .text_center()
                            .font_family(mono_family)
                            .text_size(size * 0.85)
                            .text_color(sign_color)
                            .child(sign(*kind).to_string()),
                    )
                    .child(body);
                column().child(line).into_any_element()
            }
        }
    }
}

/// The gutter sign of a line.
fn sign(kind: LineKind) -> char {
    match kind {
        LineKind::Context => ' ',
        LineKind::Removed => '\u{2212}',
        LineKind::Added => '+',
    }
}
