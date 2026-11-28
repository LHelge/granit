//! Self-update of the packaged app, which replaced the Tauri app's
//! `tauri-plugin-updater`.
//!
//! The app reads the manifest the Tauri updater reads, `latest.json` of the
//! latest GitHub release ([`MANIFEST_URL`]), so old Tauri installs and the
//! app update from the same release:
//!
//! ```json
//! { "version": "1.2.3", "notes": "…", "pub_date": "…",
//!   "platforms": { "linux-x86_64": { "signature": "…", "url": "…" } } }
//! ```
//!
//! Unknown fields and platform keys are ignored. Only a strictly newer
//! version installs ([`Updater::check`]). The download is verified with the
//! release key ([`PUBLIC_KEY`], the minisign key in `granit.key.pub`): the
//! signature is base64 of a minisign signature box made over the file, as
//! cargo-packager and Tauri write it. Then the install is replaced
//! ([`Install`]):
//!
//! - **macOS**: the artifact is a `.tar.gz` whose one top-level directory is
//!   the app bundle; it replaces the bundle the app runs from
//!   ([`replace_bundle`]). When the bundle's folder is not writable the swap
//!   asks for an administrator password, as the Tauri updater does.
//! - **Linux**: the artifact is the AppImage itself; it replaces the file
//!   `APPIMAGE` names ([`replace_app_image`]). Other installs (a `.deb`,
//!   `cargo run`) do not update themselves.
//! - **Windows**: the artifact is an NSIS installer. It is staged
//!   ([`stage_installer`]) and the host runs it when the app quits
//!   ([`launch_installer`]), so the running app is never interrupted.
//!
//! The new version applies on the next launch. The host keeps the release
//! notes across that restart ([`PendingUpdate`], [`pending_notes`]).
//! [`Updater::for_this_app`] is `None` in debug builds and outside an
//! updatable install, so a development binary is never replaced.

mod install;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use base64::Engine as _;
use log::info;
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::{Deserialize, Serialize};

pub use install::{launch_installer, replace_app_image, replace_bundle, stage_installer};

/// The manifest of the latest release, the endpoint installed Tauri apps
/// also check (their `plugins.updater.endpoints`), so it must not move.
pub const MANIFEST_URL: &str =
    "https://github.com/LHelge/granit/releases/latest/download/latest.json";

/// The release signing key: base64 of the minisign public key file
/// `granit.key.pub` at the repository root. It is the key the Tauri app's
/// updater was configured with (`plugins.updater.pubkey`), so installed
/// Tauri apps and this app trust the same signatures; the release workflow
/// signs with its private half (the `TAURI_SIGNING_PRIVATE_KEY` secrets).
pub const PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDc0M0FBREE5Qzc0NkFCODgKUldTSXEwYkhxYTA2ZFBoYnZNMDhNRUFCeXAwaUtOK0tGa2pManQvZWdMZkhwR2lCdzlRZGpCZG4K";

/// The release notes shown when an update came without any.
pub const NO_RELEASE_NOTES: &str = "_No release notes._";

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("An update check is already running")]
    CheckInProgress,

    #[error("Request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("The update server answered {0}")]
    Status(reqwest::StatusCode),

    #[error("Invalid update manifest: {0}")]
    Manifest(#[from] serde_json::Error),

    #[error("Invalid version {version:?}: {source}")]
    Version {
        version: String,
        source: semver::Error,
    },

    #[error("The update's signature does not verify: {0}")]
    Signature(String),

    #[error("Invalid update package: {0}")]
    Package(String),

    #[error("{0} is not writable")]
    NotWritable(PathBuf),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("The install task failed: {0}")]
    Task(#[from] tokio::task::JoinError),
}

/// The update manifest, `latest.json`. Fields it does not name are ignored.
#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub platforms: HashMap<String, PlatformAsset>,
}

/// One platform's artifact in the manifest.
#[derive(Debug, Clone, Deserialize)]
pub struct PlatformAsset {
    /// The base64 minisign signature box of the file (the `.sig` file).
    pub signature: String,
    pub url: String,
}

impl Manifest {
    pub fn parse(json: &[u8]) -> Result<Self, UpdateError> {
        Ok(serde_json::from_slice(json)?)
    }

    /// The release to install over `current` on `target`: `None` unless the
    /// manifest's version is strictly newer and has an artifact for
    /// `target`.
    pub fn release_for(
        &self,
        current: &Version,
        target: &str,
    ) -> Result<Option<Release>, UpdateError> {
        let version = parse_version(&self.version)?;
        if version <= *current {
            return Ok(None);
        }
        let Some(asset) = self.platforms.get(target) else {
            info!("update {version} has no artifact for {target}");
            return Ok(None);
        };
        Ok(Some(Release {
            version,
            notes: self.notes.clone(),
            url: asset.url.clone(),
            signature: asset.signature.clone(),
        }))
    }
}

/// A version as the manifest and the Tauri updater write it, with an
/// optional leading `v`.
pub fn parse_version(version: &str) -> Result<Version, UpdateError> {
    let trimmed = version.trim();
    Version::parse(trimmed.trim_start_matches('v')).map_err(|source| UpdateError::Version {
        version: version.to_string(),
        source,
    })
}

/// A newer release for this platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub notes: Option<String>,
    pub url: String,
    pub signature: String,
}

/// Check `data` against `signature` (base64 of a minisign signature box)
/// with `public_key` (base64 of a minisign public key file).
pub fn verify_signature(data: &[u8], signature: &str, public_key: &str) -> Result<(), UpdateError> {
    let bad =
        |what: &str, err: &dyn std::fmt::Display| UpdateError::Signature(format!("{what}: {err}"));
    let key = decode_base64_text(public_key).map_err(|err| bad("public key", &err))?;
    let key = PublicKey::decode(&key).map_err(|err| bad("public key", &err))?;
    let signature = decode_base64_text(signature).map_err(|err| bad("signature", &err))?;
    let signature = Signature::decode(&signature).map_err(|err| bad("signature", &err))?;
    // Legacy (not prehashed) signatures are accepted, as the Tauri updater
    // accepts them.
    key.verify(data, &signature, true)
        .map_err(|err| UpdateError::Signature(err.to_string()))
}

fn decode_base64_text(text: &str) -> Result<String, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(text.trim())
        .map_err(|err| err.to_string())?;
    String::from_utf8(bytes).map_err(|err| err.to_string())
}

/// What an update replaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Install {
    /// A macOS app bundle (`…/Granit.app`), replaced by the one in the
    /// downloaded `.tar.gz`.
    Bundle(PathBuf),
    /// A Linux AppImage, replaced by the downloaded one.
    AppImage(PathBuf),
    /// A Windows NSIS install: the downloaded installer is kept in this
    /// directory and run when the app quits.
    Installer { staging_dir: PathBuf },
}

/// The install the running app was started from, if it can update itself:
/// never in a debug build; on macOS when it runs from an app bundle, on
/// Linux from an AppImage (`APPIMAGE` is set), on Windows from an NSIS
/// install (an `uninstall.exe` beside the executable).
pub fn current_install() -> Option<Install> {
    if cfg!(debug_assertions) {
        return None;
    }
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    detect_install(&exe)
}

#[cfg(target_os = "macos")]
fn detect_install(exe: &Path) -> Option<Install> {
    bundle_of(exe).map(Install::Bundle)
}

#[cfg(target_os = "linux")]
fn detect_install(_exe: &Path) -> Option<Install> {
    let app_image = PathBuf::from(std::env::var_os("APPIMAGE")?);
    app_image.is_file().then_some(Install::AppImage(app_image))
}

#[cfg(target_os = "windows")]
fn detect_install(exe: &Path) -> Option<Install> {
    exe.parent()
        .filter(|dir| dir.join("uninstall.exe").is_file())
        .map(|_| Install::Installer {
            staging_dir: std::env::temp_dir().join("Granit-update"),
        })
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn detect_install(_exe: &Path) -> Option<Install> {
    None
}

/// The app bundle an executable runs from: `X.app` of
/// `X.app/Contents/MacOS/<exe>`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    let is_bundle = macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && bundle.extension()? == "app";
    is_bundle.then(|| bundle.to_path_buf())
}

/// This platform's key in the manifest's `platforms`: `darwin-aarch64`,
/// `linux-x86_64`, `windows-x86_64`, …, named as the Tauri updater names
/// them.
pub fn platform_key() -> Option<String> {
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        return None;
    };
    let arch = if cfg!(target_arch = "x86_64") {
        "x86_64"
    } else if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else if cfg!(target_arch = "x86") {
        "i686"
    } else if cfg!(target_arch = "arm") {
        "armv7"
    } else if cfg!(target_arch = "riscv64") {
        "riscv64"
    } else {
        return None;
    };
    Some(format!("{os}-{arch}"))
}

/// Where and how to update; [`Updater::for_this_app`] for the release
/// endpoint and key.
#[derive(Debug, Clone)]
pub struct UpdaterConfig {
    pub manifest_url: String,
    /// Base64 of the minisign public key file.
    pub public_key: String,
    /// The running app's version.
    pub current_version: String,
    /// The manifest's platform key to install from ([`platform_key`]).
    pub target: String,
    pub install: Install,
}

/// What an update check came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateOutcome {
    /// Nothing newer for this platform.
    UpToDate,
    /// A newer version was installed; it applies on the next launch.
    Installed(InstalledUpdate),
}

/// An installed update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledUpdate {
    pub version: String,
    /// The manifest's Markdown release notes.
    pub notes: Option<String>,
    /// On Windows, the staged installer the host runs when the app quits
    /// ([`launch_installer`]).
    pub run_on_quit: Option<PathBuf>,
}

/// Checks for, downloads, verifies and installs updates. One check runs at
/// a time ([`UpdateError::CheckInProgress`]); after an install, the
/// installed version is the one later checks compare with, so the same
/// update is not installed twice before a restart.
pub struct Updater {
    config: UpdaterConfig,
    current: Version,
    installed: parking_lot::Mutex<Option<Version>>,
    client: reqwest::Client,
    running: AtomicBool,
}

impl Updater {
    pub fn new(config: UpdaterConfig) -> Result<Self, UpdateError> {
        let current = parse_version(&config.current_version)?;
        let client = reqwest::Client::builder()
            .user_agent(concat!("Granit/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            config,
            current,
            installed: parking_lot::Mutex::new(None),
            client,
            running: AtomicBool::new(false),
        })
    }

    /// The updater of the running app, from the release endpoint: `None`
    /// when this install cannot update itself ([`current_install`]).
    pub fn for_this_app(current_version: &str) -> Option<Self> {
        let install = current_install()?;
        let target = platform_key()?;
        let config = UpdaterConfig {
            manifest_url: MANIFEST_URL.to_string(),
            public_key: PUBLIC_KEY.to_string(),
            current_version: current_version.to_string(),
            target,
            install,
        };
        match Self::new(config) {
            Ok(updater) => Some(updater),
            Err(err) => {
                log::warn!("updates are off: {err}");
                None
            }
        }
    }

    /// What this updater replaces.
    pub fn install_target(&self) -> &Install {
        &self.config.install
    }

    /// Fetch the manifest; `Some` for a strictly newer release for this
    /// platform than the running (or already installed) version.
    pub async fn check(&self) -> Result<Option<Release>, UpdateError> {
        let response = self
            .client
            .get(&self.config.manifest_url)
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(UpdateError::Status(response.status()));
        }
        let manifest = Manifest::parse(&response.bytes().await?)?;
        let baseline = self
            .installed
            .lock()
            .clone()
            .unwrap_or_else(|| self.current.clone());
        manifest.release_for(&baseline, &self.config.target)
    }

    /// Download `release` and verify its signature.
    pub async fn download(&self, release: &Release) -> Result<Vec<u8>, UpdateError> {
        let response = self
            .client
            .get(&release.url)
            .header(reqwest::header::ACCEPT, "application/octet-stream")
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(UpdateError::Status(response.status()));
        }
        let bytes = response.bytes().await?.to_vec();
        verify_signature(&bytes, &release.signature, &self.config.public_key)?;
        Ok(bytes)
    }

    /// Download, verify and install `release`.
    pub async fn install(&self, release: Release) -> Result<InstalledUpdate, UpdateError> {
        let bytes = self.download(&release).await?;
        let install = self.config.install.clone();
        let version = release.version.to_string();
        let file_name = format!("Granit_{version}_setup.exe");
        let run_on_quit = tokio::task::spawn_blocking(move || match install {
            Install::Bundle(bundle) => replace_bundle(&bundle, &bytes).map(|_| None),
            Install::AppImage(app_image) => replace_app_image(&app_image, &bytes).map(|_| None),
            Install::Installer { staging_dir } => {
                stage_installer(&staging_dir, &file_name, &bytes).map(Some)
            }
        })
        .await??;
        *self.installed.lock() = Some(release.version.clone());
        Ok(InstalledUpdate {
            version,
            notes: release.notes,
            run_on_quit,
        })
    }

    /// Check, and install a newer release.
    pub async fn update(&self) -> Result<UpdateOutcome, UpdateError> {
        if self.running.swap(true, Ordering::SeqCst) {
            return Err(UpdateError::CheckInProgress);
        }
        let _running = RunningGuard(&self.running);
        let Some(release) = self.check().await? else {
            return Ok(UpdateOutcome::UpToDate);
        };
        info!("downloading and installing update {}", release.version);
        let installed = self.install(release).await?;
        info!("update {} installed, applies on restart", installed.version);
        Ok(UpdateOutcome::Installed(installed))
    }
}

/// Clears the running flag however [`Updater::update`] ends.
struct RunningGuard<'a>(&'a AtomicBool);

impl Drop for RunningGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// An update that was installed but whose release notes were not shown yet.
/// The host keeps it across the restart that applies the new version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingUpdate {
    pub version: String,
    /// The manifest's Markdown release notes.
    pub notes: Option<String>,
}

impl From<&InstalledUpdate> for PendingUpdate {
    fn from(installed: &InstalledUpdate) -> Self {
        Self {
            version: installed.version.clone(),
            notes: installed.notes.clone(),
        }
    }
}

impl PendingUpdate {
    /// The notes as Markdown, or [`NO_RELEASE_NOTES`].
    pub fn notes_markdown(&self) -> &str {
        self.notes
            .as_deref()
            .filter(|notes| !notes.trim().is_empty())
            .unwrap_or(NO_RELEASE_NOTES)
    }
}

/// What to do with a stored pending update at startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingNotes {
    /// The running version is the one the update installed: show its notes.
    Show(PendingUpdate),
    /// It is not (the install failed, or another version was installed by
    /// hand): forget it without showing anything.
    ClearStale,
    None,
}

/// [`PendingNotes`] for `pending` in the app running `current_version`.
pub fn pending_notes(pending: Option<PendingUpdate>, current_version: &str) -> PendingNotes {
    match pending {
        Some(pending) if same_version(&pending.version, current_version) => {
            PendingNotes::Show(pending)
        }
        Some(_) => PendingNotes::ClearStale,
        None => PendingNotes::None,
    }
}

fn same_version(a: &str, b: &str) -> bool {
    match (parse_version(a), parse_version(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests;
