//! The app-wide host state: the core, and what the host adds around it.
//!
//! [`Host`] is a GPUI global set once at startup. Views reach the core with
//! [`Host::core`] (`Arc<CoreState>`, safe to move into tokio or background
//! tasks) and change the cave through [`crate::cave_ops`], which also keeps
//! the RAG index current and announces the change on
//! [`crate::events::CaveEvents`].
//!
//! [`pick_folder`] is the one way the views ask the platform for a folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{App, Global, PathPromptOptions, Task};
use granit_core::open::EmbeddingModelDirs;
use granit_core::CoreState;
use granit_types::AppConfig;

use crate::backup_ops::BackupOps;
use crate::config_ops::ConfigEvents;
use crate::events::CaveEvents;
use crate::last_cave::LastCaveStore;
use crate::updates::{PendingUpdateStore, Updates};

/// Bundle identifier, shared with the Tauri app: config and data
/// directories are named after it.
pub const APP_ID: &str = "se.lhelge.granit";

/// The user-facing product name.
pub const PRODUCT_NAME: &str = "Granit";

/// How the host is set up; [`HostOptions::from_environment`] for the app,
/// [`HostOptions::default`] (no persistence, no saved conversation, no RAG
/// index, no model listing, no updates, no browser) for tests.
#[derive(Clone, Debug, Default)]
pub struct HostOptions {
    /// Where the last-open cave is remembered. `None` neither reads nor
    /// writes it: a cave given on the command line must never replace the
    /// remembered one.
    pub last_cave: Option<LastCaveStore>,
    /// Where the RAG embedding model lives. `None` skips building the
    /// vector index.
    pub embedding_models: Option<EmbeddingModelDirs>,
    /// Whether the chat asks the selected provider for its models when it
    /// is shown (the network call the app makes without being asked).
    /// `false` lists none, so nothing can be sent either: tests never reach
    /// a provider, such as the default config's local Ollama, whose answer
    /// on a tokio thread GPUI's deterministic test scheduler refuses.
    pub list_models: bool,
    /// Where an installed update's release notes wait for the next launch.
    /// `None` neither reads nor writes them.
    pub pending_update: Option<PendingUpdateStore>,
    /// Whether the app may update itself ([`crate::updates`]). Even when
    /// true, a debug build or one outside an updatable install never
    /// checks; `false` never reaches the release endpoint.
    pub check_for_updates: bool,
    /// Whether the chat saves its conversation in the cave's
    /// `.granit/conversation.json` and restores it when the cave opens
    /// ([`crate::chat_ops`]). `false` neither reads nor writes it.
    pub save_conversation: bool,
    /// Whether presenting a note opens its slides in the system browser
    /// ([`crate::present_ops`]). `false` still presents and returns the URL.
    pub open_browser: bool,
    /// The disk-backed folder a backup stages its encrypted archive in, and
    /// a restore (the disaster restore too) downloads it into
    /// (`CoreState::backup_now`, `CoreState::restore_backup`). `None` uses
    /// the system temp folder.
    pub backup_spool: Option<PathBuf>,
}

impl HostOptions {
    /// The options of a normal launch. `remember_cave` is false when the cave
    /// comes from the command line.
    pub fn from_environment(remember_cave: bool) -> Self {
        Self {
            last_cave: last_cave_store(remember_cave, LastCaveStore::in_config_dir),
            embedding_models: default_embedding_models(),
            list_models: true,
            pending_update: PendingUpdateStore::in_config_dir(),
            check_for_updates: true,
            save_conversation: true,
            open_browser: true,
            backup_spool: default_backup_spool(),
        }
    }
}

/// Backups stage their encrypted archive in `<cache dir>/se.lhelge.granit/
/// backup`: on disk, where the system temp folder may be a RAM-backed
/// tmpfs (as on many Linux systems), which would hold the whole archive in
/// memory. `None` when the platform has no cache folder.
fn default_backup_spool() -> Option<PathBuf> {
    dirs::cache_dir().map(|dir| dir.join(APP_ID).join("backup"))
}

/// The store `store` finds when the cave is to be remembered, else none, so
/// a cave from the command line never replaces the remembered one.
pub(crate) fn last_cave_store(
    remember_cave: bool,
    store: impl FnOnce() -> Option<LastCaveStore>,
) -> Option<LastCaveStore> {
    remember_cave.then(store).flatten()
}

/// Embedding models are cached in `<data dir>/se.lhelge.granit/models`, the
/// directory the Tauri app uses, so a model is downloaded once for both.
/// The default model comes from the app bundle when there is one.
fn default_embedding_models() -> Option<EmbeddingModelDirs> {
    let bundled_model_dir = std::env::current_exe()
        .and_then(|exe| exe.canonicalize())
        .ok()
        .and_then(|exe| bundled_model_dir(&exe));
    dirs::data_dir().map(|dir| EmbeddingModelDirs {
        models_dir: dir.join(APP_ID).join("models"),
        bundled_model_dir,
    })
}

/// Where the packaged app keeps the default embedding model, under its
/// resources (`[package.metadata.packager]` in `Cargo.toml`).
const BUNDLED_MODEL: &str = "models/all-MiniLM-L6-v2-onnx";

/// The default embedding model shipped with the packaged app, found from the
/// executable. cargo-packager puts the resources in `Contents/Resources` of
/// the macOS bundle (`Granit.app/Contents/MacOS/<exe>`), in `usr/lib/<exe>`
/// beside `usr/bin/<exe>` of the `.deb` and the AppImage, and beside
/// `<exe>.exe` in the install folder of the Windows (NSIS) installer. `None`
/// outside a package, e.g. under `cargo run`: the model is then downloaded.
fn bundled_model_dir(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    let mut candidates = vec![dir.to_path_buf()];
    if let Some(prefix) = dir.parent() {
        candidates.push(prefix.join("Resources"));
        candidates.push(prefix.join("lib").join(exe.file_name()?));
    }
    candidates
        .into_iter()
        .map(|resources| resources.join(BUNDLED_MODEL))
        .find(|dir| dir.is_dir())
}

/// The app-wide host state.
pub struct Host {
    core: Arc<CoreState>,
    options: HostOptions,
}

impl Global for Host {}

impl Host {
    /// Set up the host, the cave- and config-event emitters, the backup
    /// and the update state. Call once, after `gpui_kit::init`.
    pub fn init(options: HostOptions, cx: &mut App) {
        CaveEvents::init(cx);
        ConfigEvents::init(cx);
        BackupOps::init(cx);
        Updates::init(&options, cx);
        crate::present_ops::init(cx);
        cx.set_global(Host {
            core: Arc::new(CoreState::new(AppConfig::default())),
            options,
        });
    }

    fn get(cx: &App) -> &Host {
        cx.global::<Host>()
    }

    /// The core state: config, open cave, agent and vector index.
    pub fn core(cx: &App) -> Arc<CoreState> {
        Self::get(cx).core.clone()
    }

    /// Where the last-open cave is remembered, when it is.
    pub fn last_cave(cx: &App) -> Option<LastCaveStore> {
        Self::get(cx).options.last_cave.clone()
    }

    /// Where the RAG embedding model lives, when the index is built.
    pub fn embedding_models(cx: &App) -> Option<EmbeddingModelDirs> {
        Self::get(cx).options.embedding_models.clone()
    }

    /// Whether the chat lists the selected provider's models
    /// ([`HostOptions::list_models`]).
    pub fn lists_models(cx: &App) -> bool {
        Self::get(cx).options.list_models
    }

    /// Whether the chat's conversation is saved in the cave
    /// ([`HostOptions::save_conversation`]).
    pub fn saves_conversation(cx: &App) -> bool {
        Self::get(cx).options.save_conversation
    }

    /// Whether a presented note opens in the system browser
    /// ([`HostOptions::open_browser`]).
    pub fn opens_browser(cx: &App) -> bool {
        Self::get(cx).options.open_browser
    }

    /// Where a backup stages, and a restore downloads, the encrypted archive
    /// ([`HostOptions::backup_spool`]).
    pub fn backup_spool(cx: &App) -> Option<PathBuf> {
        Self::get(cx).options.backup_spool.clone()
    }

    /// The path of the open cave.
    pub fn cave_path(cx: &App) -> Option<PathBuf> {
        Self::get(cx).core.active_cave_path()
    }
}

/// Ask for one folder with the system's folder picker, whose confirm
/// button reads `prompt`. The task ends with the chosen folder, or `None`
/// when the picker was cancelled or failed (logged).
///
/// A free function: the picker belongs to the platform, not to the host
/// state. Each view keeps its own "one picker at a time" flag.
pub fn pick_folder(prompt: &'static str, cx: &mut App) -> Task<Option<PathBuf>> {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(prompt.into()),
    });
    cx.spawn(async move |_| match paths.await {
        Ok(Ok(Some(paths))) => paths.into_iter().next(),
        Ok(Ok(None)) | Err(_) => None,
        Ok(Err(err)) => {
            log::warn!("The folder picker failed: {err}");
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_model_is_found_beside_the_executable_of_a_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let contents = dir.path().join("Granit.app/Contents");
        let exe = contents.join("MacOS/granit");
        assert_eq!(bundled_model_dir(&exe), None);

        let model = contents.join("Resources").join(BUNDLED_MODEL);
        std::fs::create_dir_all(&model).unwrap();
        assert_eq!(bundled_model_dir(&exe), Some(model));
    }

    /// The `.deb` installs to `/usr`, the AppImage mounts the same tree as
    /// its AppDir: `usr/bin/granit` and `usr/lib/granit/models/…`.
    #[test]
    fn the_bundled_model_is_found_in_the_linux_package_layout() {
        let dir = tempfile::tempdir().unwrap();
        let usr = dir.path().join("Granit.AppDir/usr");
        let exe = usr.join("bin/granit");
        assert_eq!(bundled_model_dir(&exe), None);

        // Another executable's resources are not this one's.
        std::fs::create_dir_all(usr.join("lib/other").join(BUNDLED_MODEL)).unwrap();
        assert_eq!(bundled_model_dir(&exe), None);

        let model = usr.join("lib/granit").join(BUNDLED_MODEL);
        std::fs::create_dir_all(&model).unwrap();
        assert_eq!(bundled_model_dir(&exe), Some(model));
    }

    /// The NSIS installer puts the executable and the resources in one
    /// folder (`%LOCALAPPDATA%\Granit` by default): `granit.exe` and
    /// `models\…` beside it.
    #[test]
    fn the_bundled_model_is_found_in_the_windows_install_folder() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("AppData/Local/Granit");
        let exe = install.join("granit.exe");
        assert_eq!(bundled_model_dir(&exe), None);

        let model = install.join(BUNDLED_MODEL);
        std::fs::create_dir_all(&model).unwrap();
        assert_eq!(bundled_model_dir(&exe), Some(model));
    }
}
