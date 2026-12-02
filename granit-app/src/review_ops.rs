//! The UI's operations on the agent's staged edits (the core's
//! `PendingEdits`): what waits for review, and keeping or rejecting it.
//! Nothing else in the app touches the staging area.
//!
//! A keep writes through [`cave_ops::save_note`] (frontmatter kept,
//! `modified_at` stamped, RAG index updated, `NotesChanged` emitted) and
//! then moves the entry's base on; a reject only changes the staging area.
//! Every operation announces [`CaveEvent::PendingEditsChanged`], and so does
//! the chat after each tool result ([`announce`]), since the agent's tools
//! stage on the tokio runtime.

use std::collections::HashSet;

use gpui::App;
use granit_core::cave::{CaveError, Change, PendingSummary};
use granit_core::markdown::Markdown;

use crate::cave_ops;
use crate::events::{CaveEvent, CaveEvents};
use crate::host::Host;

/// Tell the views that the staging area may have changed.
pub fn announce(cx: &mut App) {
    CaveEvents::emit(CaveEvent::PendingEditsChanged, cx);
}

/// Every note with staged changes, ordered by slug.
pub fn pending_summary(cx: &App) -> Vec<PendingSummary> {
    Host::core(cx).pending_edits().summary()
}

/// The slugs of the notes with staged changes, for the views that mark
/// them.
pub fn pending_slugs(cx: &App) -> HashSet<String> {
    pending_summary(cx)
        .into_iter()
        .map(|entry| entry.slug)
        .collect()
}

/// How many notes have staged changes.
pub fn pending_count(cx: &App) -> usize {
    pending_summary(cx).len()
}

/// Whether any note has staged changes.
pub fn has_pending(cx: &App) -> bool {
    !Host::core(cx).pending_edits().is_empty()
}

/// The staged changes of the note `slug`, top to bottom.
pub fn changes(slug: &str, cx: &App) -> Vec<Change> {
    Host::core(cx).pending_edits().changes(slug)
}

/// Whether the note `slug` changed on disk after its edit was staged: then
/// none of its changes can be kept, only rejected.
pub fn base_changed(slug: &str, cx: &App) -> bool {
    let core = Host::core(cx);
    let Some(base) = core.pending_edits().base(slug) else {
        return false;
    };
    core.with_cave(|cave| Ok(cave.read_note(slug)?.content != base))
        .unwrap_or(false)
}

/// Which lines of the staged note `slug` a plain-text view draws in the
/// monospace font (code blocks and tables), for its body on disk and for
/// the proposed body.
pub fn preformatted_lines(slug: &str, cx: &App) -> (Vec<bool>, Vec<bool>) {
    let core = Host::core(cx);
    let (base, proposed) = {
        let pending = core.pending_edits();
        (pending.base(slug), pending.staged_body(slug))
    };
    let lines = |body: Option<String>| {
        body.map(|body| Markdown::body_only(&body).preformatted_lines())
            .unwrap_or_default()
    };
    (lines(base), lines(proposed))
}

/// Write the body `keep` picks for `slug` and move the entry's base on.
fn write_kept(
    slug: &str,
    cx: &mut App,
    keep: impl FnOnce(&granit_core::cave::PendingEdits, &str) -> Result<String, CaveError>,
) -> Result<(), CaveError> {
    let core = Host::core(cx);
    let body = core.with_cave(|cave| {
        let disk = cave.read_note(slug)?.content;
        keep(&cave.pending_edits().lock(), &disk)
    })?;
    cave_ops::save_note(slug, &body, cx)?;
    core.pending_edits().advance_base(slug, &body);
    Ok(())
}

/// Keep change `index` of `slug`: write the note with that one change.
pub fn keep(slug: &str, index: usize, cx: &mut App) -> Result<(), CaveError> {
    let result = write_kept(slug, cx, |pending, disk| {
        Ok(pending.keep(slug, index, disk)?)
    });
    announce(cx);
    result
}

/// Drop change `index` of `slug` from the agent's proposal.
pub fn reject(slug: &str, index: usize, cx: &mut App) -> Result<(), CaveError> {
    let result = Host::core(cx).pending_edits().reject(slug, index);
    announce(cx);
    Ok(result?)
}

/// Keep every change of `slug`: write the proposed body.
pub fn keep_all(slug: &str, cx: &mut App) -> Result<(), CaveError> {
    let result = write_kept(slug, cx, |pending, disk| Ok(pending.keep_all(slug, disk)?));
    announce(cx);
    result
}

/// Drop every staged change of `slug`.
pub fn reject_all(slug: &str, cx: &mut App) {
    Host::core(cx).pending_edits().reject_all(slug);
    announce(cx);
}

/// Keep everything staged, note by note. A note that cannot be kept (it
/// changed on disk) stays staged and is returned with its error; the others
/// are still written.
pub fn keep_everything(cx: &mut App) -> Vec<(String, CaveError)> {
    let mut failed = Vec::new();
    for entry in pending_summary(cx) {
        let kept = write_kept(&entry.slug, cx, |pending, disk| {
            Ok(pending.keep_all(&entry.slug, disk)?)
        });
        if let Err(err) = kept {
            failed.push((entry.slug, err));
        }
    }
    announce(cx);
    failed
}

/// Why the review of the agent's edits could not be switched.
#[derive(Debug, thiserror::Error)]
pub enum ReviewSettingError {
    #[error(
        "Keep or reject the agent's changes that wait for review before turning the review off"
    )]
    ChangesWaiting,

    #[error(transparent)]
    Config(#[from] CaveError),
}

/// Switch the review of the agent's edits (`agent.review_edits`) on or off.
/// Switching it off is refused while changes are staged: they would have
/// nowhere to be reviewed.
pub fn set_review_edits(on: bool, cx: &mut App) -> Result<(), ReviewSettingError> {
    if !on && has_pending(cx) {
        return Err(ReviewSettingError::ChangesWaiting);
    }
    crate::config_ops::update_config(cx, |config| config.agent.review_edits = on)?;
    Ok(())
}

/// Drop everything staged.
pub fn reject_everything(cx: &mut App) {
    Host::core(cx).pending_edits().clear();
    announce(cx);
}
