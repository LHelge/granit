//! The chat's delete confirmation: the agent's `delete_note` and
//! `delete_folder` wait for the user (the core's
//! `granit_core::agent::approval`), and while one waits a card is pinned
//! between the status row ("Waiting for you…") and the review card or the
//! composer with the question the core words ("Delete the folder
//! Projects/Old with 3 notes, 40 other files and 2 folders?") and two
//! buttons, Deny and Delete (in the danger colour); Escape on the card
//! denies too. A note's name in the question is a link that opens the note
//! (`delete-confirm-note`), the request still waiting; a folder's question
//! has none. A request shows a hidden chat panel
//! ([`super::ChatEvent::ShowPanel`]). Deny takes the focus only when the
//! focus is in the chat panel or nowhere, so typing in a note never answers
//! the card; after the answer the focus goes back where it was (the
//! composer, if that was in the chat).
//!
//! The answer goes to the running stream's `Approver`. Whatever ends the
//! reply (the stop button, New conversation, a provider, model or mode
//! change, a cave switch, a restore, closing the panel) denies the request
//! and everything the reply would still ask ([`ChatPanel::drop_stream`]),
//! so nothing is deleted after the reply was stopped.

use gpui::{
    div, AnyElement, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    h_flex, v_flex, ActiveTheme as _, Sizable as _,
};
use granit_core::agent::ApprovalRequest;

use super::{ChatEvent, ChatPanel};
use crate::ui;

/// The key context of the chat panel's root, by which the card tells
/// whether the focus is inside the panel.
pub(super) const CHAT_CONTEXT: &str = "ChatPanel";

/// Where the focus goes back to once the request is answered.
enum Restore {
    /// It was in the chat panel, or nowhere: the composer.
    Composer,
    /// It was elsewhere (the note editor, the sidebar): there.
    Handle(FocusHandle),
}

/// The request the card shows.
pub(super) struct DeleteCard {
    request: Option<ApprovalRequest>,
    /// The Deny button's focus, which a new request takes when the focus is
    /// in the chat panel or nowhere.
    deny_focus: FocusHandle,
    /// A request arrived and the panel has not drawn since: the next draw
    /// decides about the focus.
    wants_focus: bool,
    /// Where the focus was when the request arrived.
    restore: Option<Restore>,
}

impl DeleteCard {
    pub(super) fn new(cx: &mut gpui::App) -> Self {
        Self {
            request: None,
            deny_focus: cx.focus_handle(),
            wants_focus: false,
            restore: None,
        }
    }

    /// Show `request` (tool calls run one at a time, so it is the only one).
    pub(super) fn ask(&mut self, request: ApprovalRequest) {
        self.request = Some(request);
        self.wants_focus = true;
    }

    /// Take the request shown, to answer it, with where the focus goes
    /// back to.
    fn take(&mut self) -> (Option<ApprovalRequest>, Option<Restore>) {
        self.wants_focus = false;
        (self.request.take(), self.restore.take())
    }

    /// Forget the request (the reply ended). The focus is left where it is.
    pub(super) fn clear(&mut self) {
        self.take();
    }
}

impl ChatPanel {
    /// The question the card asks, while a delete waits, for tests.
    #[cfg(test)]
    pub fn delete_question(&self) -> Option<String> {
        self.delete_card
            .request
            .as_ref()
            .map(|request| request.subject.question())
    }

    /// Whether the card's Deny button has the focus, for tests.
    #[cfg(test)]
    pub fn deny_focused(&self, window: &Window) -> bool {
        self.delete_card.deny_focus.is_focused(window)
    }

    /// Answer the delete that waits: `allow` runs it, else the model is
    /// told the user declined. The reply goes on either way, and the focus
    /// goes back to where it was when the request arrived (the composer if
    /// that was in the chat).
    pub fn answer_delete(&mut self, allow: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(request), restore) = self.delete_card.take() else {
            return;
        };
        if let Some(approver) = &self.approver {
            approver.answer(request.id, allow);
        }
        if let Some(running) = &mut self.running {
            running.activity.approval_answered();
        }
        match restore {
            Some(Restore::Composer) => self.input.update(cx, |input, cx| input.focus(window, cx)),
            Some(Restore::Handle(handle)) => window.focus(&handle, cx),
            None => {}
        }
        cx.notify();
    }

    /// When a request has just arrived: remember where the focus is, and
    /// give it to Deny if it is in the chat panel or nowhere. Focus
    /// elsewhere (typing in a note) stays, so a key meant for the note never
    /// answers the card.
    pub(super) fn sync_delete_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.delete_card.wants_focus) || self.delete_card.request.is_none()
        {
            return;
        }
        let in_chat = window
            .context_stack()
            .iter()
            .any(|context| context.contains(CHAT_CONTEXT));
        match window.focused(cx) {
            Some(handle) if !in_chat => self.delete_card.restore = Some(Restore::Handle(handle)),
            _ => {
                self.delete_card.restore = Some(Restore::Composer);
                window.focus(&self.delete_card.deny_focus, cx);
            }
        }
    }

    /// The card, while a delete waits for the user.
    pub(super) fn render_delete_card(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let request = self.delete_card.request.as_ref()?;
        let theme = cx.theme();
        Some(
            v_flex()
                .id("delete-confirm")
                .debug_selector(|| "delete-confirm".into())
                .flex_none()
                .mx_3()
                .mb_2()
                .p_3()
                .gap_2()
                .rounded(ui::RADIUS_CARD)
                .border_1()
                .border_color(theme.border)
                .bg(ui::surface_page(theme))
                .text_color(theme.foreground)
                .font_family(theme.font_family.clone())
                .text_size(ui::TEXT_UI)
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.answer_delete(false, window, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(self.render_delete_question(request, cx))
                .child(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .child(
                            div().debug_selector(|| "delete-confirm-deny".into()).child(
                                Button::new("delete-confirm-deny")
                                    .outline()
                                    .small()
                                    .label("Deny")
                                    .track_focus(&self.delete_card.deny_focus)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.answer_delete(false, window, cx)
                                    })),
                            ),
                        )
                        .child(
                            div()
                                .debug_selector(|| "delete-confirm-allow".into())
                                .child(
                                    Button::new("delete-confirm-allow")
                                        .danger()
                                        .small()
                                        .label("Delete")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.answer_delete(true, window, cx)
                                        })),
                                ),
                        ),
                ),
        )
    }

    /// The card's question. A note's name is a link like the chat's that
    /// opens the note ([`ChatEvent::OpenNote`]), so it can be looked at
    /// before answering; opening it leaves the request waiting. A folder's
    /// question is plain text.
    fn render_delete_question(
        &self,
        request: &ApprovalRequest,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((before, slug, after)) = request.subject.note_question() else {
            return div()
                .child(SharedString::from(request.subject.question()))
                .into_any_element();
        };
        let link = cx.theme().link;
        let target = slug.to_string();
        h_flex()
            .flex_wrap()
            .child(SharedString::from(before))
            .child(
                div()
                    .id("delete-confirm-note")
                    .debug_selector(|| "delete-confirm-note".into())
                    .cursor_pointer()
                    .text_color(link)
                    .hover(|style| style.underline())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ChatEvent::OpenNote {
                            slug: target.clone(),
                            anchor: None,
                        })
                    }))
                    .child(SharedString::from(slug.to_string())),
            )
            .child(SharedString::from(after))
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "delete_card_tests.rs"]
mod tests;
