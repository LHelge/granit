//! The app's self-update, on top of `granit_core::updater`.
//!
//! As the Tauri app does, a release build checks for a newer release when it
//! starts ([`check`] from `main`), on the tokio runtime, and installs it
//! without asking: the new version applies on the next launch. The about
//! dialog's "Check for updates" button runs the same check. A failure to
//! check, download or install is logged and shown in the about dialog; it
//! never stops the app.
//!
//! The installed version's release notes are kept in
//! `<config dir>/se.lhelge.granit/pending-update.json`
//! ([`PendingUpdateStore`]) across the restart; the next launch shows them
//! once in a dialog ([`show_pending_notes`]) and forgets them, and forgets
//! without showing an entry for another version than the running one.
//!
//! On Windows the update is an installer, which runs when the app quits.
//!
//! [`Updates`] is a global entity holding the updater (none in debug builds,
//! outside an updatable install, and in tests: [`HostOptions`]'s
//! `check_for_updates`) and the last check's [`UpdateStatus`], which the
//! about dialog observes.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    div, px, App, AppContext as _, Context, Entity, Global, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_kit::component::{
    button::Button, h_flex, text::TextView, ActiveTheme as _, Disableable as _, Sizable as _,
    WindowExt as _,
};
use granit_core::updater::{
    self, PendingNotes, PendingUpdate, UpdateError, UpdateOutcome, Updater,
};
use log::{info, warn};
use serde::{de::DeserializeOwned, Serialize};

use crate::external_links;
use crate::host::HostOptions;
use crate::runtime;

/// The pending-update file's name inside the app's config directory.
const FILE_NAME: &str = "pending-update.json";

/// The running app's version.
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, thiserror::Error)]
pub enum PendingUpdateError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Where an installed update's release notes wait for the next launch.
#[derive(Clone, Debug)]
pub struct PendingUpdateStore {
    file: PathBuf,
}

impl PendingUpdateStore {
    /// The store in the platform config directory, beside the last-open
    /// cave, or `None` when the platform has none.
    pub fn in_config_dir() -> Option<Self> {
        dirs::config_dir().map(|dir| Self::at(dir.join(crate::host::APP_ID).join(FILE_NAME)))
    }

    /// A store backed by `file`.
    pub fn at(file: PathBuf) -> Self {
        Self { file }
    }

    pub fn load(&self) -> Result<Option<PendingUpdate>, PendingUpdateError> {
        read_json(&self.file)
    }

    pub fn save(&self, pending: &PendingUpdate) -> Result<(), PendingUpdateError> {
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        write_json(&self.file, pending)
    }

    pub fn clear(&self) -> Result<(), PendingUpdateError> {
        match std::fs::remove_file(&self.file) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
            _ => Ok(()),
        }
    }
}

fn read_json<T: DeserializeOwned>(file: &std::path::Path) -> Result<Option<T>, PendingUpdateError> {
    match std::fs::read(file) {
        Ok(json) => Ok(Some(serde_json::from_slice(&json)?)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

fn write_json<T: Serialize>(file: &std::path::Path, value: &T) -> Result<(), PendingUpdateError> {
    std::fs::write(file, serde_json::to_vec_pretty(value)?)?;
    Ok(())
}

/// What the last update check came to, as the about dialog shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    /// Nothing was checked yet.
    Idle,
    /// This build does not update itself (a debug build, `cargo run`, a
    /// `.deb` install).
    Unavailable,
    Checking,
    UpToDate,
    /// A newer version was installed; it applies on the next launch.
    Installed {
        version: String,
    },
    Failed(String),
}

impl UpdateStatus {
    /// The line under the button.
    pub fn label(&self) -> Option<String> {
        match self {
            UpdateStatus::Idle => None,
            UpdateStatus::Unavailable => Some("This install does not update itself.".into()),
            UpdateStatus::Checking => Some("Checking for updates…".into()),
            UpdateStatus::UpToDate => Some("Granit is up to date.".into()),
            UpdateStatus::Installed { version } => Some(if cfg!(target_os = "windows") {
                format!("Granit {version} installs when you quit.")
            } else {
                format!("Granit {version} is installed and starts next time.")
            }),
            UpdateStatus::Failed(error) => Some(format!("The update failed: {error}")),
        }
    }
}

/// The app-wide update state.
pub struct Updates {
    updater: Option<Arc<Updater>>,
    store: Option<PendingUpdateStore>,
    status: UpdateStatus,
    /// The version installed this session, which later checks keep showing.
    installed: Option<String>,
    /// A staged Windows installer, run when the app quits.
    run_on_quit: Option<PathBuf>,
    _quit: Subscription,
}

struct GlobalUpdates(Entity<Updates>);

impl Global for GlobalUpdates {}

impl Updates {
    /// Create the entity. Called once at startup, by `Host::init`.
    pub(crate) fn init(options: &HostOptions, cx: &mut App) {
        let updater = options
            .check_for_updates
            .then(|| Updater::for_this_app(CURRENT_VERSION))
            .flatten()
            .map(Arc::new);
        let entity = cx.new(|cx: &mut Context<Updates>| Updates {
            status: if updater.is_some() {
                UpdateStatus::Idle
            } else {
                UpdateStatus::Unavailable
            },
            updater,
            store: options.pending_update.clone(),
            installed: None,
            run_on_quit: None,
            _quit: cx.on_app_quit(|this, _| {
                if let Some(installer) = this.run_on_quit.take() {
                    info!("starting the update installer {}", installer.display());
                    if let Err(err) = updater::launch_installer(&installer) {
                        warn!("Could not start the update installer: {err}");
                    }
                }
                async {}
            }),
        });
        cx.set_global(GlobalUpdates(entity));
    }

    /// The entity, to observe.
    pub fn entity(cx: &App) -> Entity<Updates> {
        cx.global::<GlobalUpdates>().0.clone()
    }

    /// The last check's outcome.
    pub fn status(cx: &App) -> UpdateStatus {
        Self::entity(cx).read(cx).status.clone()
    }

    fn set_status(&mut self, status: UpdateStatus, cx: &mut Context<Self>) {
        self.status = status;
        cx.notify();
    }

    /// Take a finished check's result.
    fn finish(&mut self, result: Result<UpdateOutcome, String>, cx: &mut Context<Self>) {
        let status = match result {
            Ok(UpdateOutcome::Installed(installed)) => {
                if let Some(store) = &self.store {
                    if let Err(err) = store.save(&PendingUpdate::from(&installed)) {
                        warn!(
                            "Could not keep the release notes of {}: {err}",
                            installed.version
                        );
                    }
                }
                self.run_on_quit = installed.run_on_quit;
                self.installed = Some(installed.version.clone());
                UpdateStatus::Installed {
                    version: installed.version,
                }
            }
            Ok(UpdateOutcome::UpToDate) => match &self.installed {
                Some(version) => UpdateStatus::Installed {
                    version: version.clone(),
                },
                None => UpdateStatus::UpToDate,
            },
            Err(err) => {
                warn!("Update check failed: {err}");
                UpdateStatus::Failed(err)
            }
        };
        self.set_status(status, cx);
    }
}

/// Check for a newer release and install it, in the background. Does
/// nothing while a check runs; shows [`UpdateStatus::Unavailable`] when this
/// install does not update itself.
pub fn check(cx: &mut App) {
    let entity = Updates::entity(cx);
    let updater = {
        let updates = entity.read(cx);
        if updates.status == UpdateStatus::Checking {
            return;
        }
        updates.updater.clone()
    };
    let Some(updater) = updater else {
        entity.update(cx, |updates, cx| {
            updates.set_status(UpdateStatus::Unavailable, cx)
        });
        return;
    };
    entity.update(cx, |updates, cx| {
        updates.set_status(UpdateStatus::Checking, cx)
    });
    let handle = runtime::spawn(async move { updater.update().await });
    cx.spawn(async move |cx| {
        let result = match handle.await {
            Ok(Ok(outcome)) => Ok(outcome),
            Ok(Err(UpdateError::CheckInProgress)) => return,
            Ok(Err(err)) => Err(err.to_string()),
            Err(err) => Err(err.to_string()),
        };
        cx.update(|cx| entity.update(cx, |updates, cx| updates.finish(result, cx)));
    })
    .detach();
}

/// The startup check: only where the app updates itself, so a build that
/// cannot shows nothing.
pub fn check_on_start(cx: &mut App) {
    if Updates::entity(cx).read(cx).updater.is_some() {
        check(cx);
    }
}

/// Show the release notes of the update this launch applied, once, and
/// forget them; an entry for another version is forgotten unseen.
pub fn show_pending_notes(window: &mut Window, cx: &mut App) {
    let Some(store) = Updates::entity(cx).read(cx).store.clone() else {
        return;
    };
    let pending = match store.load() {
        Ok(pending) => pending,
        Err(err) => {
            warn!("Could not read the pending release notes, dropping them: {err}");
            None
        }
    };
    let pending = match updater::pending_notes(pending, CURRENT_VERSION) {
        PendingNotes::Show(pending) => Some(pending),
        PendingNotes::ClearStale | PendingNotes::None => None,
    };
    if let Err(err) = store.clear() {
        warn!("Could not forget the pending release notes: {err}");
    }
    if let Some(pending) = pending {
        open_release_notes(pending, window, cx);
    }
}

/// The release-notes dialog.
pub(crate) fn open_release_notes(pending: PendingUpdate, window: &mut Window, cx: &mut App) {
    let title = format!("What's new in Granit {}", pending.version);
    let notes = pending.notes_markdown().to_string();
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title(title.clone()).w(px(520.)).child(
            div()
                .id("release-notes")
                .max_h(px(420.))
                .overflow_y_scroll()
                .child(
                    TextView::markdown("release-notes-text", notes.clone())
                        .selectable(true)
                        // The notes come from the release manifest: only
                        // web and mail links open.
                        .on_link_click(|url, _, _, cx| external_links::open(url, cx)),
                ),
        )
    });
}

/// The about dialog's update row: the "Check for updates" button and the
/// last check's outcome.
pub struct UpdateRow {
    _observe: Subscription,
}

impl UpdateRow {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            _observe: cx.observe(&Updates::entity(cx), |_, _, cx| cx.notify()),
        }
    }
}

impl Render for UpdateRow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = Updates::status(cx);
        let checking = status == UpdateStatus::Checking;
        let muted = cx.theme().muted_foreground;
        h_flex()
            .gap_3()
            .items_center()
            .child(
                Button::new("check-for-updates")
                    .small()
                    .outline()
                    .label("Check for updates")
                    .loading(checking)
                    .disabled(checking)
                    .on_click(|_, _, cx| check(cx)),
            )
            .children(status.label().map(|label| {
                div()
                    .text_size(crate::ui::TEXT_META)
                    .text_color(muted)
                    .child(label)
            }))
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::tests::App;
    use crate::workspace::StartupCave;

    fn store(dir: &tempfile::TempDir) -> PendingUpdateStore {
        PendingUpdateStore::at(dir.path().join("nested").join(FILE_NAME))
    }

    fn pending(version: &str) -> PendingUpdate {
        PendingUpdate {
            version: version.into(),
            notes: Some("- Faster search".into()),
        }
    }

    /// Start the app with `store`, then run the startup's notes step.
    fn start_with(store: &PendingUpdateStore, cx: &mut TestAppContext) -> App {
        let options = HostOptions {
            pending_update: Some(store.clone()),
            ..Default::default()
        };
        let app = App::start(options, StartupCave::None, cx);
        cx.update_window(app.window, |_, window, cx| show_pending_notes(window, cx))
            .unwrap();
        cx.run_until_parked();
        app.draw(cx);
        app
    }

    fn dialog_open(app: &App, cx: &mut TestAppContext) -> bool {
        cx.update_window(app.window, |_, window, cx| window.has_active_dialog(cx))
            .unwrap()
    }

    #[test]
    fn the_store_round_trips_and_clears() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        assert_eq!(store.load().unwrap(), None);
        store.clear().unwrap();
        store.save(&pending("1.2.3")).unwrap();
        assert_eq!(store.load().unwrap(), Some(pending("1.2.3")));
        store.clear().unwrap();
        assert_eq!(store.load().unwrap(), None);
    }

    #[gpui::test]
    fn the_release_notes_of_the_running_version_show_once(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        store.save(&pending(CURRENT_VERSION)).unwrap();

        let app = start_with(&store, cx);
        assert!(dialog_open(&app, cx), "the release notes are shown");
        assert_eq!(store.load().unwrap(), None, "and forgotten");

        // The next launch shows nothing.
        cx.update_window(app.window, |_, window, cx| {
            window.close_dialog(cx);
            show_pending_notes(window, cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(!dialog_open(&app, cx));
    }

    #[gpui::test]
    fn a_stale_entry_is_cleared_without_showing(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        store.save(&pending("0.0.1")).unwrap();

        let app = start_with(&store, cx);
        assert!(
            !dialog_open(&app, cx),
            "notes of another version are not shown"
        );
        assert_eq!(store.load().unwrap(), None, "the stale entry is gone");
    }

    #[gpui::test]
    fn a_corrupt_entry_is_dropped(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        store.save(&pending(CURRENT_VERSION)).unwrap();
        std::fs::write(dir.path().join("nested").join(FILE_NAME), "not json").unwrap();

        let app = start_with(&store, cx);
        assert!(!dialog_open(&app, cx));
        assert_eq!(store.load().unwrap(), None);
    }

    #[gpui::test]
    fn tests_never_update(cx: &mut TestAppContext) {
        let _app = App::start(HostOptions::default(), StartupCave::None, cx);
        cx.update(check_on_start);
        assert_eq!(cx.read(Updates::status), UpdateStatus::Unavailable);
        // The button's check says so too, without reaching the network.
        cx.update(check);
        cx.run_until_parked();
        assert_eq!(cx.read(Updates::status), UpdateStatus::Unavailable);
    }

    #[gpui::test]
    fn an_installed_update_keeps_its_notes_for_the_next_launch(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        let _app = start_with(&store, cx);
        let installed = updater::InstalledUpdate {
            version: "99.0.0".into(),
            notes: Some("- New".into()),
            run_on_quit: None,
        };
        cx.update(|cx| {
            Updates::entity(cx).update(cx, |updates, cx| {
                updates.finish(Ok(UpdateOutcome::Installed(installed)), cx);
                // A later check finding nothing newer keeps the install shown.
                updates.finish(Ok(UpdateOutcome::UpToDate), cx);
            })
        });
        assert_eq!(
            store.load().unwrap(),
            Some(PendingUpdate {
                version: "99.0.0".into(),
                notes: Some("- New".into()),
            })
        );
        assert_eq!(
            cx.read(Updates::status),
            UpdateStatus::Installed {
                version: "99.0.0".into()
            }
        );
    }
}
