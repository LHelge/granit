//! The chat's review card: the notes whose agent edits wait for review,
//! pinned between the conversation and the composer while there are any.
//!
//! It shows the staging area as it is now ([`review_ops::pending_summary`],
//! re-read on every cave event), not what one reply did, so it is not part
//! of the transcript: starting a new conversation, changing the provider,
//! model or mode, or stopping a reply leaves it (the staged changes belong
//! to the cave). A row opens its note, which shows the review; Reject all
//! and Keep all act on everything staged.

use gpui::{
    div, px, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _,
};
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    h_flex, v_flex, ActiveTheme as _, Sizable as _,
};
use granit_core::cave::PendingSummary;

use super::{ChatEvent, ChatPanel};
use crate::{review_ops, ui};

/// How many note rows show before the list scrolls.
const VISIBLE_ROWS: f32 = 5.;

/// What the card lists.
#[derive(Default)]
pub(super) struct ReviewCard {
    /// The notes with staged changes, by slug.
    notes: Vec<PendingSummary>,
    /// Why a note's changes could not be kept, by slug.
    errors: Vec<(String, SharedString)>,
}

impl ReviewCard {
    /// Re-read what is staged. A note's error goes with its entry.
    pub(super) fn refresh(&mut self, cx: &gpui::App) {
        self.notes = review_ops::pending_summary(cx);
        self.errors
            .retain(|(slug, _)| self.notes.iter().any(|note| note.slug == *slug));
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    fn error(&self, slug: &str) -> Option<&SharedString> {
        self.errors
            .iter()
            .find(|(failed, _)| failed == slug)
            .map(|(_, error)| error)
    }
}

impl ChatPanel {
    /// The slugs the review card lists, with their errors, for tests.
    #[cfg(test)]
    pub fn review_card(&self) -> Vec<(String, Option<String>)> {
        let card = &self.review_card;
        card.notes
            .iter()
            .map(|note| {
                let error = card.error(&note.slug).map(ToString::to_string);
                (note.slug.clone(), error)
            })
            .collect()
    }

    /// Keep everything staged. A note that cannot be kept (it changed on
    /// disk) stays listed with its error; the others are written.
    pub(super) fn keep_all_staged(&mut self, cx: &mut Context<Self>) {
        self.review_card.errors = review_ops::keep_everything(cx)
            .into_iter()
            .map(|(slug, error)| (slug, error.to_string().into()))
            .collect();
        self.review_card.refresh(cx);
        cx.notify();
    }

    /// Reject everything staged.
    fn reject_all_staged(&mut self, cx: &mut Context<Self>) {
        review_ops::reject_everything(cx);
        self.review_card.refresh(cx);
        cx.notify();
    }

    /// The card, while anything is staged.
    pub(super) fn render_review_card(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let card = &self.review_card;
        if card.notes.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let title = match card.notes.len() {
            1 => "1 note to review".to_string(),
            count => format!("{count} notes to review"),
        };
        let open = self.active_note.as_ref().map(|note| note.slug.as_str());
        let rows = card.notes.iter().map(|note| {
            let slug = note.slug.clone();
            let selector = format!("chat-review-note-{slug}");
            let row = ui::list_row(
                SharedString::from(selector.clone()),
                open == Some(&slug),
                cx,
            )
            .debug_selector(move || selector)
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(slug.clone())),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(theme.success)
                    .child(format!("+{}", note.added)),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(theme.danger)
                    .child(format!("\u{2212}{}", note.removed)),
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(ChatEvent::OpenNote {
                    slug: slug.clone(),
                    anchor: None,
                })
            }));
            let error = card.error(&note.slug).map(|error| {
                div()
                    .px_2()
                    .pb_1()
                    .text_size(ui::TEXT_META)
                    .text_color(theme.danger)
                    .child(error.clone())
            });
            v_flex().flex_none().child(row).children(error)
        });
        Some(
            v_flex()
                .debug_selector(|| "chat-review-card".into())
                .flex_none()
                .mx_3()
                .mb_2()
                .rounded(ui::RADIUS_CARD)
                .border_1()
                .border_color(theme.border)
                .bg(ui::surface_page(theme))
                .text_color(theme.foreground)
                .font_family(theme.font_family.clone())
                .text_size(ui::TEXT_UI)
                .child(
                    h_flex()
                        .h(px(34.))
                        .px_3()
                        .gap_2()
                        .border_b_1()
                        .border_color(theme.border)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(div().size(px(6.)).rounded_full().bg(theme.warning))
                        .child(title),
                )
                .child(
                    v_flex()
                        .id("chat-review-notes")
                        .p_1()
                        .gap(px(1.))
                        // About five rows, then the list scrolls.
                        .max_h(ui::row_height() * VISIBLE_ROWS + px(12.))
                        .overflow_y_scroll()
                        .children(rows),
                )
                .child(
                    h_flex()
                        .p_2()
                        .gap_2()
                        .justify_end()
                        .border_t_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .debug_selector(|| "chat-review-reject-all".into())
                                .child(
                                    Button::new("chat-review-reject-all")
                                        .outline()
                                        .small()
                                        .label("Reject all")
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.reject_all_staged(cx)
                                            }),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .debug_selector(|| "chat-review-keep-all".into())
                                .child(
                                    Button::new("chat-review-keep-all")
                                        .primary()
                                        .small()
                                        .label("Keep all")
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.keep_all_staged(cx)),
                                        ),
                                ),
                        ),
                ),
        )
    }
}
