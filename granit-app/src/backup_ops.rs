//! Backups for the UI, on top of the core's flows (the backup methods of
//! `CoreState`: `backup_now`, `restore_backup`, `list_backups`, …).
//!
//! The app-wide [`BackupOps`] entity knows the running backup or restore
//! and its stage ([`BackupOps::running`]), and announces [`BackupEvent`]s.
//! The flows run on the tokio runtime ([`crate::runtime`]); their progress
//! comes back over a channel and updates the entity, which the backup views
//! observe.
//!
//! Restores are started by the workspace, because a restore ends with
//! opening a cave and must finish even when the view that asked for it is
//! gone: a view calls [`request_restore`], the workspace (subscribed to
//! [`BackupEvent::RestoreRequested`]) writes pending edits and runs
//! [`restore`], then opens the cave it returns.
//!
//! Credentials are the open cave's `backup` config (typed edits are
//! committed first, [`config_ops::flush_config`]) or, for a disaster
//! restore, given with the request and never saved. The passphrase is
//! never stored or logged.

use std::fmt;
use std::path::PathBuf;

use gpui::{App, AppContext as _, Entity, EventEmitter, Global, Task};
use granit_core::backup::{BackupError, BackupInfo, RestoreRequest};
use granit_core::cave::CaveError;
use granit_types::{BackupConfig, BackupStage, RestoreStage, Secret};
use tokio::task::JoinError;

use crate::config_ops;
use crate::host::Host;
use crate::runtime;

/// What is running, and how far it got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Running {
    Backup(BackupStage),
    Restore(RestoreStage),
}

impl Running {
    /// The stage, for a progress line.
    pub fn label(self) -> &'static str {
        match self {
            Running::Backup(BackupStage::Packing) => "Packing and encrypting cave…",
            Running::Backup(BackupStage::Uploading) => "Uploading…",
            Running::Restore(RestoreStage::Downloading) => "Downloading…",
            Running::Restore(RestoreStage::Decrypting) => "Unlocking archive…",
            Running::Restore(RestoreStage::Unpacking) => "Decrypting and unpacking…",
        }
    }
}

/// A failed restore, as the restore views show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreFailed {
    pub message: String,
    /// The cave's cached key does not fit the snapshot (or there is none)
    /// and no passphrase was given: ask for it and try again.
    pub needs_passphrase: bool,
}

/// What happened to a backup or restore.
#[derive(Debug)]
pub enum BackupEvent {
    /// A view asks for a restore; the workspace runs it.
    RestoreRequested(RestoreRequest),
    /// A backup finished.
    BackedUp(Result<BackupInfo, BackupOpsError>),
    /// A restore failed. A successful one opens the restored cave.
    RestoreFailed(RestoreFailed),
}

/// The app-wide backup state and emitter of [`BackupEvent`]s.
#[derive(Default)]
pub struct BackupOps {
    running: Option<Running>,
}

impl EventEmitter<BackupEvent> for BackupOps {}

struct GlobalBackupOps(Entity<BackupOps>);

impl Global for GlobalBackupOps {}

impl BackupOps {
    /// Create the entity. Called once at startup, by [`Host::init`].
    pub(crate) fn init(cx: &mut App) {
        let entity = cx.new(|_| BackupOps::default());
        cx.set_global(GlobalBackupOps(entity));
    }

    /// The entity, to observe and subscribe to.
    pub fn entity(cx: &App) -> Entity<BackupOps> {
        cx.global::<GlobalBackupOps>().0.clone()
    }

    /// The running backup or restore, if any.
    pub fn running(cx: &App) -> Option<Running> {
        Self::entity(cx).read(cx).running
    }

    pub(crate) fn emit(event: BackupEvent, cx: &mut App) {
        Self::entity(cx).update(cx, |_, cx| cx.emit(event));
    }

    pub(crate) fn set_running(running: Option<Running>, cx: &mut App) {
        Self::entity(cx).update(cx, |ops, cx| {
            ops.running = running;
            cx.notify();
        });
    }
}

/// Why a backup operation failed. Its messages hold no passphrase, key or
/// URL: the core's [`BackupError`] keeps them out, and the settings error is
/// about the config file.
#[derive(Debug, thiserror::Error)]
pub enum BackupOpsError {
    /// Typed settings edits (the credentials among them) could not be saved.
    #[error("Could not save the settings: {0}")]
    Settings(#[from] CaveError),

    #[error(transparent)]
    Backup(#[from] BackupError),

    /// The flow's task on the runtime panicked or was cancelled.
    #[error("The backup task stopped: {0}")]
    Task(#[from] JoinError),
}

/// Commit typed settings edits, so the flows read the credentials as shown.
fn flush_settings(cx: &mut App) -> Result<(), BackupOpsError> {
    config_ops::flush_config(cx)?;
    Ok(())
}

/// Run `work` on the runtime and bring its result back to the foreground.
fn run<T, Fut>(work: Fut, cx: &mut App) -> Task<Result<T, BackupOpsError>>
where
    T: Send + 'static,
    Fut: std::future::Future<Output = Result<T, BackupError>> + Send + 'static,
{
    let handle = runtime::spawn(work);
    cx.spawn(async move |_| Ok(handle.await??))
}

/// Run `work` on tokio with a progress callback, showing each stage as
/// `stage(..)` on [`BackupOps`] until it finishes. Returns its output on the
/// foreground; [`BackupOps::running`] is cleared before the task resolves.
fn run_with_progress<S, T, F, Fut>(
    first: Running,
    stage: fn(S) -> Running,
    work: F,
    cx: &mut App,
) -> Task<Result<T, JoinError>>
where
    S: Send + 'static,
    T: Send + 'static,
    F: FnOnce(Box<dyn Fn(S) + Send + Sync>) -> Fut,
    Fut: std::future::Future<Output = T> + Send + 'static,
{
    BackupOps::set_running(Some(first), cx);
    let (sender, mut stages) = tokio::sync::mpsc::unbounded_channel();
    let progress: Box<dyn Fn(S) + Send + Sync> = Box::new(move |stage| {
        let _ = sender.send(stage);
    });
    // The callback (and with it the sender) is dropped when `work` is done,
    // which ends the stage loop below.
    let handle = runtime::spawn(work(progress));
    cx.spawn(async move |cx| {
        while let Some(next) = stages.recv().await {
            cx.update(|cx| BackupOps::set_running(Some(stage(next)), cx));
        }
        let output = handle.await;
        cx.update(|cx| BackupOps::set_running(None, cx));
        output
    })
}

/// Back up the open cave with its saved credentials and cached key. The
/// outcome is announced as [`BackupEvent::BackedUp`].
pub fn backup_now(cx: &mut App) {
    if let Err(err) = flush_settings(cx) {
        BackupOps::emit(BackupEvent::BackedUp(Err(err)), cx);
        return;
    }
    let core = Host::core(cx);
    let spool = Host::backup_spool(cx);
    let ticket = match core.backup_guard().start() {
        Ok(ticket) => ticket,
        Err(err) => {
            BackupOps::emit(BackupEvent::BackedUp(Err(err.into())), cx);
            return;
        }
    };
    let task = run_with_progress(
        Running::Backup(BackupStage::Packing),
        Running::Backup,
        move |progress| async move {
            let result = core.backup_now(&ticket, spool, progress).await;
            drop(ticket);
            result
        },
        cx,
    );
    cx.spawn(async move |cx| {
        let result = match task.await {
            Ok(result) => result.map_err(BackupOpsError::from),
            Err(err) => Err(err.into()),
        };
        if let Err(err) = &result {
            log::warn!("Backup failed: {err}");
        }
        cx.update(|cx| BackupOps::emit(BackupEvent::BackedUp(result), cx));
    })
    .detach();
}

/// Ask the workspace to run a restore ([`BackupEvent::RestoreRequested`]).
pub fn request_restore(request: RestoreRequest, cx: &mut App) {
    BackupOps::emit(BackupEvent::RestoreRequested(request), cx);
}

/// Announce a restore that could not start or failed.
pub fn report_restore_failure(message: String, cx: &mut App) {
    BackupOps::emit(
        BackupEvent::RestoreFailed(RestoreFailed {
            message,
            needs_passphrase: false,
        }),
        cx,
    );
}

/// What the workspace does after a restore.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RestoreOutcome {
    /// The cave to open: the restored one, or the original again after an
    /// in-place restore failed past closing it.
    pub open: Option<PathBuf>,
    /// Why the restore failed (also announced as
    /// [`BackupEvent::RestoreFailed`]).
    pub error: Option<String>,
}

/// Run a restore. Failures are announced as [`BackupEvent::RestoreFailed`];
/// the caller opens [`RestoreOutcome::open`]. The caller writes pending
/// edits first: an in-place restore closes the cave before it swaps the
/// directories.
pub fn restore(request: RestoreRequest, cx: &mut App) -> Task<RestoreOutcome> {
    let fail = |err: BackupOpsError, cx: &mut App| {
        let message = err.to_string();
        report_restore_failure(message.clone(), cx);
        Task::ready(RestoreOutcome {
            open: None,
            error: Some(message),
        })
    };
    if let Err(err) = flush_settings(cx) {
        return fail(err, cx);
    }
    let core = Host::core(cx);
    let spool = Host::backup_spool(cx);
    let ticket = match core.backup_guard().start() {
        Ok(ticket) => ticket,
        Err(err) => return fail(err.into(), cx),
    };
    let task = run_with_progress(
        Running::Restore(RestoreStage::Downloading),
        Running::Restore,
        move |progress| async move {
            let result = core.restore_backup(&ticket, request, spool, progress).await;
            drop(ticket);
            result
        },
        cx,
    );
    cx.spawn(async move |cx| {
        let (outcome, failed) = match task.await {
            Ok(Ok(restored)) => (
                RestoreOutcome {
                    open: Some(restored.cave),
                    error: None,
                },
                None,
            ),
            Ok(Err(failure)) => {
                let failed = RestoreFailed {
                    needs_passphrase: matches!(failure.error, BackupError::PassphraseRequired),
                    message: failure.error.to_string(),
                };
                (
                    RestoreOutcome {
                        open: failure.reopen,
                        error: Some(failed.message.clone()),
                    },
                    Some(failed),
                )
            }
            Err(err) => {
                let message = BackupOpsError::from(err).to_string();
                (
                    RestoreOutcome {
                        open: None,
                        error: Some(message.clone()),
                    },
                    Some(RestoreFailed {
                        message,
                        needs_passphrase: false,
                    }),
                )
            }
        };
        if let Some(failed) = failed {
            log::warn!("Restore failed: {}", failed.message);
            cx.update(|cx| BackupOps::emit(BackupEvent::RestoreFailed(failed), cx));
        }
        outcome
    })
}

/// The snapshots on the backend, with the open cave's credentials or the
/// given ones (disaster restore).
pub fn list(
    credentials: Option<BackupConfig>,
    cx: &mut App,
) -> Task<Result<Vec<BackupInfo>, BackupOpsError>> {
    if credentials.is_none() {
        if let Err(err) = flush_settings(cx) {
            return Task::ready(Err(err));
        }
    }
    let core = Host::core(cx);
    run(async move { core.list_backups(credentials).await }, cx)
}

/// Delete a snapshot with the open cave's credentials.
pub fn delete(info: &BackupInfo, cx: &mut App) -> Task<Result<(), BackupOpsError>> {
    if let Err(err) = flush_settings(cx) {
        return Task::ready(Err(err));
    }
    let core = Host::core(cx);
    let id = info.id;
    run(async move { core.delete_backup(id).await }, cx)
}

/// Derive and cache the open cave's backup key from `passphrase`.
pub fn set_passphrase(passphrase: Secret, cx: &mut App) -> Task<Result<(), BackupOpsError>> {
    let core = Host::core(cx);
    run(
        async move { core.set_backup_passphrase(passphrase).await },
        cx,
    )
}

/// Whether the open cave has a cached backup key.
pub fn has_key(cx: &App) -> bool {
    Host::core(cx).has_backup_key()
}

/// Whether the open cave's backend URL and API key are filled in.
pub fn is_configured(cx: &App) -> bool {
    Host::core(cx).lock_config().backup.is_configured()
}

/// A count of bytes, displayed for people: `512 B`, `1.5 KiB`, `1.2 MiB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ByteSize(pub u64);

impl fmt::Display for ByteSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes = self.0;
        if bytes >= 1024 * 1024 {
            write!(f, "{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
        } else if bytes >= 1024 {
            write!(f, "{:.1} KiB", bytes as f64 / 1024.0)
        } else {
            write!(f, "{bytes} B")
        }
    }
}

/// A snapshot as people read it. Its `Display` is the snapshot in one
/// line, "2026-11-27 10:00 (my-cave, 1.2 MiB)".
#[derive(Clone, Copy, Debug)]
pub struct Snapshot<'a>(pub &'a BackupInfo);

impl Snapshot<'_> {
    /// When the snapshot was made, "2026-11-27 10:00".
    pub fn time(&self) -> impl fmt::Display + '_ {
        self.0.created_at.format("%Y-%m-%d %H:%M")
    }

    /// The snapshot's size.
    pub fn size(&self) -> ByteSize {
        ByteSize(self.0.size_bytes)
    }
}

impl fmt::Display for Snapshot<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({}, {})", self.time(), self.0.cave_name, self.size())
    }
}
