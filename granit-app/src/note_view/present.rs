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

    /// The editor was (re)installed with the note's body from disk (opened,
    /// or reloaded after a change on disk: a ticked todo, a kept agent
    /// change, a rewritten link): loading a body emits no `Changed`, so a
    /// presented note's slides get it here.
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

    /// Hand the editor's text of `slug` to its slides, if `slug` is still
    /// the open note.
    fn push_to_presentation(&mut self, slug: &str, cx: &mut Context<Self>) {
        if self.presentable_slug().as_deref() != Some(slug) {
            return;
        }
        let Some(text) = self.text(cx) else {
            return;
        };
        let text = text.to_string();
        present_ops::update(slug, text, cx);
    }
}
