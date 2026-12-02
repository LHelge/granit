//! Replacing the installed app with a verified download, per platform. The
//! swaps work on any path, so they are tested on temporary directories on
//! every OS; only the administrator fallback of [`replace_bundle`] and
//! running the installer are platform-specific.

use std::fs;
use std::io::{ErrorKind, Write as _};
use std::path::{Component, Path, PathBuf};

use super::UpdateError;

fn package(message: impl Into<String>) -> UpdateError {
    UpdateError::Package(message.into())
}

/// Replace the app bundle at `bundle` with the one in `archive`, a
/// `.tar.gz` whose single top-level directory is the new bundle.
///
/// The archive is unpacked beside the bundle, then the old bundle is moved
/// aside and the new one into its place; if the second move fails, the old
/// one is moved back. Nothing is touched when the archive is not a bundle.
/// When the bundle's folder is not writable (an app in `/Applications`
/// installed by another user), the archive is unpacked in the temp
/// directory and, on macOS, the swap runs with administrator rights after
/// a password prompt, as the Tauri updater does.
pub(super) fn replace_bundle(bundle: &Path, archive: &[u8]) -> Result<(), UpdateError> {
    let parent = bundle
        .parent()
        .ok_or_else(|| package("the app bundle has no parent folder"))?;
    if !bundle.join("Contents").is_dir() {
        return Err(package(format!(
            "{} is not an app bundle",
            bundle.display()
        )));
    }
    let staging = match tempfile::Builder::new()
        .prefix(".granit-update-")
        .tempdir_in(parent)
    {
        Ok(dir) => Some(dir),
        Err(err) if err.kind() == ErrorKind::PermissionDenied => None,
        Err(err) => return Err(err.into()),
    };
    let Some(staging) = staging else {
        let staging = tempfile::Builder::new()
            .prefix("granit-update-")
            .tempdir()?;
        let new_bundle = staging.path().join("new.app");
        unpack_bundle(archive, &new_bundle)?;
        replace_bundle_as_admin(bundle, &new_bundle)?;
        refresh_bundle(bundle);
        return Ok(());
    };

    let new_bundle = staging.path().join("new.app");
    unpack_bundle(archive, &new_bundle)?;
    let old_bundle = staging.path().join("old.app");
    match fs::rename(bundle, &old_bundle) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            replace_bundle_as_admin(bundle, &new_bundle)?;
            refresh_bundle(bundle);
            return Ok(());
        }
        Err(err) => return Err(err.into()),
    }
    if let Err(err) = fs::rename(&new_bundle, bundle) {
        fs::rename(&old_bundle, bundle)?;
        return Err(err.into());
    }
    // Dropping `staging` removes the old bundle.
    refresh_bundle(bundle);
    Ok(())
}

/// Unpack `archive` (`.tar.gz`) into `dest`, without its top-level
/// directory. Refuses entries outside that one directory and an archive
/// without `Contents/`.
fn unpack_bundle(archive: &[u8], dest: &Path) -> Result<(), UpdateError> {
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
    let mut top: Option<PathBuf> = None;
    fs::create_dir_all(dest)?;
    for entry in tar
        .entries()
        .map_err(|err| package(format!("not a .tar.gz archive: {err}")))?
    {
        let mut entry = entry.map_err(|err| package(format!("broken archive: {err}")))?;
        let path = entry.path()?.into_owned();
        let mut components = path.components();
        let first = match components.next() {
            Some(Component::Normal(first)) => PathBuf::from(first),
            Some(Component::CurDir) => match components.next() {
                Some(Component::Normal(first)) => PathBuf::from(first),
                _ => continue,
            },
            _ => return Err(package(format!("unexpected entry {}", path.display()))),
        };
        match &top {
            None => top = Some(first),
            Some(top) if *top == first => {}
            Some(_) => return Err(package("the archive holds more than one top-level entry")),
        }
        let rest: PathBuf = components.collect();
        if rest
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
        {
            return Err(package(format!("unexpected entry {}", path.display())));
        }
        let target = dest.join(&rest);
        if rest.as_os_str().is_empty() {
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        entry.unpack(&target)?;
    }
    if !top
        .as_ref()
        .is_some_and(|top| top.extension().is_some_and(|ext| ext == "app"))
    {
        return Err(package("the archive does not hold an app bundle"));
    }
    if !dest.join("Contents").is_dir() {
        return Err(package("the archive's app bundle has no Contents folder"));
    }
    Ok(())
}

/// Move `new_bundle` over `bundle` with administrator rights.
#[cfg(target_os = "macos")]
fn replace_bundle_as_admin(bundle: &Path, new_bundle: &Path) -> Result<(), UpdateError> {
    log::info!("the app's folder is not writable, asking for administrator rights");
    let quoted = |path: &Path| {
        path.to_str()
            .filter(|path| !path.contains(['\'', '"', '\\']))
            .map(str::to_string)
            .ok_or_else(|| UpdateError::NotWritable(path.to_path_buf()))
    };
    let script = format!(
        "do shell script \"rm -rf '{bundle}' && mv -f '{new}' '{bundle}'\" with administrator privileges",
        bundle = quoted(bundle)?,
        new = quoted(new_bundle)?,
    );
    let status = std::process::Command::new("osascript")
        .arg("-e")
        .arg(script)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(UpdateError::NotWritable(
            bundle.parent().unwrap_or(bundle).to_path_buf(),
        ))
    }
}

/// Elsewhere a bundle whose folder is not writable is not replaced.
#[cfg(not(target_os = "macos"))]
fn replace_bundle_as_admin(bundle: &Path, _new_bundle: &Path) -> Result<(), UpdateError> {
    Err(UpdateError::NotWritable(
        bundle.parent().unwrap_or(bundle).to_path_buf(),
    ))
}

/// Tell Launch Services the bundle changed, as the Tauri updater does.
fn refresh_bundle(bundle: &Path) {
    if cfg!(target_os = "macos") {
        let _ = std::process::Command::new("touch").arg(bundle).status();
    }
}

/// Whether `bytes` start like an AppImage: an ELF file with the AppImage
/// magic `AI` and the type at offset 8.
fn is_app_image(bytes: &[u8]) -> bool {
    bytes.len() > 11 && bytes.starts_with(b"\x7fELF") && &bytes[8..10] == b"AI"
}

/// Replace the AppImage at `app_image` with `bytes`, keeping its
/// permissions. The new file is written beside it and renamed over it, so
/// a failure leaves the old one in place.
pub(super) fn replace_app_image(app_image: &Path, bytes: &[u8]) -> Result<(), UpdateError> {
    if !is_app_image(bytes) {
        return Err(package("the download is not an AppImage"));
    }
    let app_image = app_image.canonicalize()?;
    let dir = app_image
        .parent()
        .ok_or_else(|| package("the AppImage has no parent folder"))?;
    let permissions = fs::metadata(&app_image)?.permissions();
    let mut file = match tempfile::Builder::new()
        .prefix(".granit-update-")
        .tempfile_in(dir)
    {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            return Err(UpdateError::NotWritable(dir.to_path_buf()))
        }
        Err(err) => return Err(err.into()),
    };
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    fs::set_permissions(file.path(), permissions)?;
    file.persist(&app_image).map_err(|err| err.error)?;
    Ok(())
}

/// Keep the downloaded Windows installer as `dir/file_name`, replacing
/// whatever an earlier update left there, for [`launch_installer`].
pub(super) fn stage_installer(
    dir: &Path,
    file_name: &str,
    bytes: &[u8],
) -> Result<PathBuf, UpdateError> {
    if !bytes.starts_with(b"MZ") {
        return Err(package("the download is not a Windows installer"));
    }
    match fs::remove_dir_all(dir) {
        Err(err) if err.kind() != ErrorKind::NotFound => return Err(err.into()),
        _ => {}
    }
    fs::create_dir_all(dir)?;
    let path = dir.join(file_name);
    fs::write(&path, bytes)?;
    Ok(path)
}

/// Start a staged NSIS installer and leave it running: `/P` installs with
/// a progress bar only and no questions, `/UPDATE` marks it as an update
/// (the flags the Tauri updater passes, without its `/R` relaunch, since
/// the app is quitting). Call it as the app quits.
pub fn launch_installer(installer: &Path) -> Result<(), UpdateError> {
    std::process::Command::new(installer)
        .args(["/P", "/UPDATE"])
        .spawn()?;
    Ok(())
}
