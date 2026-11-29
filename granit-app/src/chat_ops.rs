//! The chat's saved conversation: `.granit/conversation.json` of the open
//! cave, through the core's [`granit_core::cave::conversation`]. Nothing else
//! in the app reads or writes it, and nothing here emits a `CaveEvent`.
//!
//! The chat saves after every turn that ends (finished, stopped or failed),
//! deletes the file whenever it starts over (New conversation, a provider,
//! model or mode change, any other reset of the agent's config), and
//! restores it on `CaveEvent::Opened`.
//!
//! **Writes** go off the foreground, on the background executor, and in
//! order: a write only records what it wants for its cave ([`Writer`]), and
//! every write task, under one lock, applies whatever is wanted at that
//! moment. A write task that runs late finds its request already applied
//! (or replaced by a newer one), so an older write can never land after a
//! newer one. [`flush`] applies what waits on the foreground, so it is on
//! disk before the workspace switches caves, restores one in place, closes
//! the window or quits, and before a cave's conversation is read back.
//!
//! **Which cave**: every write names the cave the chat's transcript belongs
//! to and is dropped unless that cave is the open one. A cave switch
//! installs the next cave before the chat hears of it (`CaveEvent::Opened`),
//! and events queued by the switch reach the chat in between: its
//! transcript must not land in the next cave. From the start of an in-place
//! restore until a cave opens, nothing is written for the cave being
//! replaced ([`suspend`] / [`resume`]).
//! With [`crate::host::HostOptions::save_conversation`] off (tests) nothing
//! is read or written.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use gpui::{App, AppContext as _, Global};
use granit_core::agent::ConversationUsage;
use granit_core::cave::conversation::{self, HeldWith, SavedConversation};
use log::warn;

use crate::host::Host;

/// What a write does to a cave's file.
enum Write {
    Save(Box<SavedConversation>),
    Delete,
}

/// The writes asked for, applied one at a time.
#[derive(Default)]
struct Writer {
    /// The latest write asked for, per cave root.
    wanted: Mutex<HashMap<PathBuf, Write>>,
    /// Held while writes are applied, so they never overlap.
    writing: Mutex<()>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Writer {
    /// Want `write` for the cave at `cave`, replacing what waits for it.
    fn want(&self, cave: PathBuf, write: Write) {
        lock(&self.wanted).insert(cave, write);
    }

    /// Apply every write that waits, until none does.
    fn drain(&self) {
        let _writing = lock(&self.writing);
        loop {
            let next = {
                let mut wanted = lock(&self.wanted);
                let cave = wanted.keys().next().cloned();
                cave.and_then(|cave| wanted.remove_entry(&cave))
            };
            let Some((cave, write)) = next else {
                return;
            };
            let result = match write {
                Write::Save(saved) => conversation::save_conversation(&cave, &saved),
                Write::Delete => conversation::delete_conversation(&cave),
            };
            if let Err(err) = result {
                warn!(
                    "Could not write the conversation of {}: {err}",
                    cave.display()
                );
            }
        }
    }
}

#[derive(Default)]
struct ConversationWriter {
    writer: Arc<Writer>,
    /// The cave root an in-place restore is replacing: nothing is written
    /// for it until the cave that replaces it opens ([`suspend`]).
    suspended: Option<PathBuf>,
}

impl Global for ConversationWriter {}

fn writer(cx: &mut App) -> Arc<Writer> {
    cx.default_global::<ConversationWriter>().writer.clone()
}

/// Whether a write for the conversation of the cave at `cave` may be asked
/// for: conversations are saved, that cave is the one open (the chat's
/// transcript belongs to the cave it was shown in, and a cave switch
/// installs the next cave before the chat hears of it), and no in-place
/// restore is replacing it.
fn may_write(cave: &Path, cx: &mut App) -> bool {
    Host::saves_conversation(cx)
        && Host::cave_path(cx).as_deref() == Some(cave)
        && cx
            .default_global::<ConversationWriter>()
            .suspended
            .as_deref()
            != Some(cave)
}

/// Ask for `write` to the file of the cave at `cave`, written in the
/// background.
fn want(write: Write, cave: &Path, cx: &mut App) {
    let writer = writer(cx);
    writer.want(cave.to_path_buf(), write);
    cx.background_spawn(async move { writer.drain() }).detach();
}

/// Save the conversation of the cave at `cave` (the one the chat shows),
/// when it is still the open one: the chat's `transcript` and `usage`, and
/// the history the core's agent holds now (or the restored one it has not
/// been built for yet). An empty transcript deletes the file. Nothing is
/// saved without a selected provider (no conversation can be held then).
pub fn save(cave: &Path, transcript: String, usage: ConversationUsage, cx: &mut App) {
    if !may_write(cave, cx) {
        return;
    }
    if transcript.is_empty() {
        return want(Write::Delete, cave, cx);
    }
    let core = Host::core(cx);
    let Some(held_with) = HeldWith::of(&core.lock_config().agent) else {
        return;
    };
    let saved = SavedConversation::new(held_with, transcript, core.history_turns(), usage);
    want(Write::Save(Box::new(saved)), cave, cx);
}

/// Delete the saved conversation of the cave at `cave`, when it is still
/// the open one: the chat started over.
pub fn delete(cave: &Path, cx: &mut App) {
    if may_write(cave, cx) {
        want(Write::Delete, cave, cx);
    }
}

/// An in-place restore is about to replace the cave at `cave`: write what
/// waits, then nothing for that root until a cave opens there (or the
/// restore ends without one, [`resume`]), so no late write lands in the
/// folder being moved aside or in the restored one.
pub fn suspend(cave: PathBuf, cx: &mut App) {
    flush(cx);
    cx.default_global::<ConversationWriter>().suspended = Some(cave);
}

/// Writes go on again: a cave opened, or a restore ended without opening
/// one.
pub fn resume(cx: &mut App) {
    cx.default_global::<ConversationWriter>().suspended = None;
}

/// Whether writes for the cave at `cave` are suspended, for tests.
#[cfg(test)]
pub fn is_suspended(cave: &Path, cx: &mut App) -> bool {
    cx.default_global::<ConversationWriter>()
        .suspended
        .as_deref()
        == Some(cave)
}

/// Write what waits, on the foreground.
pub fn flush(cx: &mut App) {
    writer(cx).drain();
}

/// The open cave's saved conversation, when it was held with the selected
/// provider type, model and mode: its history goes to the core's agent
/// (filled once it is built, [`granit_core::CoreState::restore_history`]),
/// and the conversation is handed back for the chat to show. One held with
/// anything else is dropped and its file deleted; one that cannot be read
/// is removed by the core. Called on `CaveEvent::Opened`, which ends a
/// [`suspend`].
pub fn restore(cx: &mut App) -> Option<SavedConversation> {
    resume(cx);
    if !Host::saves_conversation(cx) {
        return None;
    }
    flush(cx);
    let cave = Host::cave_path(cx)?;
    let mut saved = conversation::load_conversation(&cave)?;
    let core = Host::core(cx);
    if !saved.fits(&core.lock_config().agent) {
        log::info!(
            "Not restoring the conversation of {}: it was held with another provider, model or mode",
            cave.display()
        );
        if let Err(err) = conversation::delete_conversation(&cave) {
            warn!("Could not delete {}: {err}", cave.display());
        }
        return None;
    }
    core.restore_history(std::mem::take(&mut saved.history));
    Some(saved)
}
