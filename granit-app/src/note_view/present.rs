//! Presenting the open note as slides in the browser, and keeping its
//! slides in step with the editor.
//!
//! [`NoteView::present`] (the top bar's Present button and the
//! `PresentNote` key, which the workspace routes here) presents the open
//! note through [`crate::present_ops`], which opens its slides in the
//! browser, then pushes the editor's text at once, so unsaved edits show
//! from the start. While the note is presented, every edit schedules a push
//! [`PRESENT_PUSH_DELAY`] later ([`NoteView::schedule_present_push`]); a
//! newer edit replaces the scheduled push, so a burst of typing is rendered
//! once. Leaving the note pushes a scheduled one at once
//! ([`NoteView::push_to_presentation_now`]). A note that is not presented
//! schedules nothing.
//!
//! Every push carries the editor's caret, and a caret move without an edit
//! sends the caret alone ([`NoteView::present_caret`]), so the pages that
//! follow the editor show the slide the caret is in. Both go through
//! [`present_ops`]' one queue, in order. On every `CaveEvent::NotesChanged`
//! the open presented note's text is pushed again, so a template changed
//! on disk by anything but the picker reaches its deck.

use std::time::Duration;

use gpui::Context;

use super::{DocKind, Note, NoteView};
use crate::present_ops;

/// How long typing must pause before the editor's text goes to the slides.
pub const PRESENT_PUSH_DELAY: Duration = Duration::from_millis(150);

impl NoteView {
    /// The slug of the open note when it can be presented: a loaded note
    /// (not a template, skill or task), not under review, the view not
    /// locked.
    pub(super) fn presentable_slug(&self) -> Option<String> {
        if self.locked.is_some() || self.reviewing() {
            return None;
        }
        match &self.note {
            Note::Loaded(loaded) if loaded.session.kind() == DocKind::Note => {
                Some(loaded.session.slug().to_string())
            }
            _ => None,
        }
    }

    /// Present the open note in the browser (see the module docs). Does
    /// nothing while no note can be presented; a failure shows in the
    /// header.
    pub fn present(&mut self, cx: &mut Context<Self>) {
        let Some(slug) = self.presentable_slug() else {
            return;
        };
        match present_ops::present(&slug, cx) {
            Ok(_) => {
                // The deck was rendered from disk (or kept as last pushed):
                // it gets the editor's text, pending edits included.
                self.present_push = None;
                self.push_to_presentation(&slug, cx);
            }
            Err(err) => {
                log::warn!("Could not present {slug}: {err}");
                self.show_header_error(format!("Could not present {slug}: {err}").into(), cx);
            }
        }
    }

    /// After an edit: push the editor's text to the note's slides once
    /// typing pauses, if the note is presented.
    pub(super) fn schedule_present_push(&mut self, cx: &mut Context<Self>) {
        let Some(slug) = self.presentable_slug() else {
            return;
        };
        if !present_ops::is_presented(&slug, cx) {
            return;
        }
        // Replacing the task drops (cancels) the previously scheduled push.
        self.present_push = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PRESENT_PUSH_DELAY).await;
            this.update(cx, |this, cx| {
                this.present_push = None;
                this.push_to_presentation(&slug, cx);
            })
            .ok();
        }));
    }

    /// Push the editor's text now, if the note is presented: the editor
    /// was (re)installed with the note's body from disk (opened, or
    /// reloaded after a change on disk: a ticked todo, a kept agent change,
    /// a rewritten link), which emits no `Changed`; or the note's
    /// frontmatter may have changed (a template picked, or any
    /// `CaveEvent::NotesChanged`, such as an agent tool's `presentation`
    /// argument), which the server reads from disk only when it renders.
    /// An unchanged rendering sends the pages nothing.
    pub(super) fn push_loaded_to_presentation(&mut self, cx: &mut Context<Self>) {
        let Some(slug) = self.presentable_slug() else {
            return;
        };
        if present_ops::is_presented(&slug, cx) {
            self.present_push = None;
            self.push_to_presentation(&slug, cx);
        }
    }

    /// Push a scheduled update now (the note is being left).
    pub(super) fn push_to_presentation_now(&mut self, cx: &mut Context<Self>) {
        if self.present_push.take().is_none() {
            return;
        }
        if let Some(slug) = self.presentable_slug() {
            self.push_to_presentation(&slug, cx);
        }
    }

    /// The caret moved without an edit: the presented note's slides show
    /// the slide it is in. With a push scheduled (an edit not yet sent), that
    /// push carries the caret, since this offset is in text the slides do
    /// not have yet.
    pub(super) fn present_caret(&mut self, cx: &mut Context<Self>) {
        if self.present_push.is_some() {
            return;
        }
        let Some(slug) = self.presentable_slug() else {
            return;
        };
        if !present_ops::is_presented(&slug, cx) {
            return;
        }
        if let Some(caret) = self.caret(cx) {
            present_ops::follow(&slug, caret, cx);
        }
    }

    /// The editor's caret, a byte offset in its text; `None` before the
    /// editor is installed.
    fn caret(&self, cx: &Context<Self>) -> Option<usize> {
        self.editor.as_ref().map(|editor| editor.read(cx).cursor())
    }

    /// Hand the editor's text of `slug` and its caret to its slides, if
    /// `slug` is still the open note.
    fn push_to_presentation(&mut self, slug: &str, cx: &mut Context<Self>) {
        if self.presentable_slug().as_deref() != Some(slug) {
            return;
        }
        let Some(text) = self.text(cx) else {
            return;
        };
        let text = text.to_string();
        let caret = self.caret(cx);
        present_ops::update(slug, text, caret, cx);
    }
}
