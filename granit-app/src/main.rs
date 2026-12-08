//! Granit's native desktop app, built on GPUI.
//!
//! `granit [<cave>]` opens the cave given on the command line, or else
//! the last-open cave, or else asks for one with the folder picker. A cave
//! given on the command line is never remembered as the last-open cave, so
//! testing against a scratch cave leaves the real one alone.
//!
//! Module layout:
//! - [`host`]: the app-wide [`host::Host`] global holding the core state.
//! - [`cave_ops`]: cave operations of the UI on top of the core.
//! - [`events`]: cave-change notifications ([`events::CaveEvents`]).
//! - [`runtime`]: the tokio runtime and its bridge to GPUI tasks.
//! - [`workspace`]: the root view (sidebar and main area).
//! - [`explorer`]: the sidebar's note tree.
//! - [`note_view`]: the main area, the open note in the live-preview editor.
//! - [`chat`]: the agent chat panel; [`agent_ops`]: its agent settings.
//! - [`settings`]: the settings view; [`config_ops`]: config changes and
//!   their notifications ([`config_ops::ConfigEvents`]).
//! - [`backup_ops`]: backups and restores of the UI
//!   ([`backup_ops::BackupOps`]); [`disaster_restore`]: restoring a cave with
//!   none open.
//! - [`present_ops`]: presenting notes as slides in the browser.
//! - [`resize`]: side panels resized by dragging their edge.
//! - [`shortcuts`], [`about`]: the keyboard-shortcuts and about dialogs.
//! - [`theme`], [`assets`]: Catppuccin themes; icons.
//! - [`clipboard`]: HTML on the clipboard, which GPUI's cannot hold.
//! - [`external_links`]: which links found in text may be opened.
//! - [`last_cave`]: the remembered last-open cave path, kept in a
//!   [`json_file::JsonFile`] like the pending update's notes.
//! - [`updates`]: the self-update and the release notes after one.

// A release build opens no console window on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about;
mod agent_ops;
mod assets;
mod backup_ops;
mod cave_ops;
mod chat;
mod chat_ops;
mod clipboard;
mod config_ops;
mod disaster_restore;
mod events;
mod explorer;
mod external_links;
mod host;
mod json_file;
mod last_cave;
mod note_view;
mod panels;
mod present_ops;
mod resize;
mod review_ops;
mod runtime;
mod settings;
mod shortcuts;
mod theme;
mod ui;
mod updates;
mod workspace;

use std::path::PathBuf;

use gpui::App;
use log::{error, warn};

use host::{Host, HostOptions};
use workspace::StartupCave;

gpui_kit::actions!(
    granit,
    [
        /// Quit Granit.
        Quit
    ]
);

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let cave_arg = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .map(|path| std::path::absolute(&path).unwrap_or(path));
    // A cave from the command line must not replace the remembered one.
    let options = HostOptions::from_environment(cave_arg.is_none());

    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            Host::init(options, cx);
            clipboard::init(cx);
            workspace::bind_keys(cx);
            cx.on_action(|_: &Quit, cx: &mut App| workspace::quit(cx));
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let startup = startup_cave(cave_arg, cx);
            let opening = workspace::open_main_window(startup, cx);
            cx.spawn(async move |cx| {
                let window = match opening.await {
                    Ok((window, _)) => window,
                    // Without its main window the app has nothing to show:
                    // stop at start-up.
                    Err(err) => {
                        error!("Could not open the main window: {err}");
                        cx.update(|cx| cx.quit());
                        return;
                    }
                };
                cx.update(|cx| {
                    cx.activate(true);
                    // The notes of the update this launch applied, then the
                    // background check for the next one.
                    if let Err(err) =
                        window.update(cx, |_, window, cx| updates::show_pending_notes(window, cx))
                    {
                        warn!("Could not show the release notes: {err}");
                    }
                    updates::check_on_start(cx);
                });
            })
            .detach();
        });
}

/// The cave to open at startup: the command-line one, else the remembered
/// one, else the folder picker. A remembered folder that no longer exists is
/// forgotten; one that fails to open is kept for the next launch.
fn startup_cave(cave_arg: Option<PathBuf>, cx: &App) -> StartupCave {
    if let Some(path) = cave_arg {
        return StartupCave::Open(path);
    }
    let Some(store) = Host::last_cave(cx) else {
        return StartupCave::Pick;
    };
    match store.load() {
        Ok(Some(path)) if path.is_dir() => StartupCave::Open(path),
        Ok(Some(path)) => {
            warn!("The last-open cave {} is gone", path.display());
            if let Err(err) = store.clear() {
                warn!("Failed to forget the last-open cave: {err}");
            }
            StartupCave::Pick
        }
        Ok(None) => StartupCave::Pick,
        Err(err) => {
            warn!("Failed to read the last-open cave, starting with none: {err}");
            StartupCave::None
        }
    }
}

#[cfg(test)]
mod backup_tests;
#[cfg(test)]
mod sidebar_tests;
#[cfg(test)]
mod tests;
