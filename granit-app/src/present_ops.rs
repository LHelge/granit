//! Presenting notes as slides in the system browser, on top of the core's
//! [`PresentationServer`]; nothing else in the app touches the server.
//!
//! The server is started on the first [`present`], on the tokio runtime of
//! [`crate::runtime`], and lives until the app quits. [`present`] returns
//! the deck's URL and opens it in the browser (only with
//! [`crate::host::HostOptions::open_browser`], so never in tests). While a
//! note is presented, the note view hands the editor's body to [`update`]
//! after a short pause in typing; the deck is rendered on the background
//! executor and the open pages follow. [`close_all`] runs before another
//! cave is installed and before an in-place restore; a presented note that
//! is renamed or removed has its deck closed here, from the cave events.
//!
//! Every call runs on the GPUI foreground, so two `present` calls for one
//! note never race.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gpui::{App, AppContext as _, Global};
use granit_core::present::{PresentError, PresentationServer};
use log::{info, warn};

use crate::events::{CaveEvent, CaveEvents};
use crate::host::Host;
use crate::runtime;

/// The app's presentation state: the server once started, and the pushes
/// waiting to be rendered.
#[derive(Default)]
struct Presenter {
    server: Option<Arc<PresentationServer>>,
    pushes: Arc<Pushes>,
}

impl Global for Presenter {}

/// The editor bodies waiting to be rendered into their decks, latest per
/// slug. A background job takes `rendering` before it drains `waiting`, so a
/// body never lands after a newer one of the same note: a job that drained
/// an older body has rendered it before the next job can drain the newer.
#[derive(Default)]
struct Pushes {
    waiting: Mutex<HashMap<String, String>>,
    rendering: Mutex<()>,
}

impl Pushes {
    /// Render every waiting body into its deck.
    fn render(&self, server: &PresentationServer) {
        let _rendering = self.rendering.lock().unwrap_or_else(|err| err.into_inner());
        let waiting: Vec<(String, String)> = self
            .waiting
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .drain()
            .collect();
        for (slug, body) in waiting {
            if let Err(err) = server.update(&slug, &body) {
                warn!("Could not update the presentation of {slug}: {err}");
            }
        }
    }
}

/// Set up the presentation state and close the deck of a presented note
/// that is renamed or removed. Called once, by [`Host::init`].
pub(crate) fn init(cx: &mut App) {
    cx.set_global(Presenter::default());
    cx.subscribe(
        &CaveEvents::entity(cx),
        |_, event: &CaveEvent, cx| match event {
            CaveEvent::NoteRenamed { from, .. } => {
                close(from, cx);
            }
            CaveEvent::NotesRemoved(slugs) => {
                for slug in slugs {
                    close(slug, cx);
                }
            }
            // An agent tool's rename or delete announces only this.
            CaveEvent::NotesChanged => close_missing(cx),
            _ => {}
        },
    )
    .detach();
}

/// Close the decks of presented notes that no longer exist in the open
/// cave.
fn close_missing(cx: &mut App) {
    let Some(server) = running(cx) else {
        return;
    };
    let presented = server.presented_slugs();
    if presented.is_empty() {
        return;
    }
    let gone: Vec<String> = Host::core(cx)
        .with_cave(|cave| {
            Ok(presented
                .into_iter()
                .filter(|slug| cave.resolve_slug(slug).is_err())
                .collect())
        })
        .unwrap_or_default();
    for slug in gone {
        server.close(&slug);
    }
}

/// The running server, started now if it is not yet.
fn server(cx: &mut App) -> Result<Arc<PresentationServer>, PresentError> {
    if let Some(server) = &cx.global::<Presenter>().server {
        return Ok(server.clone());
    }
    let cave = Host::core(cx).shared_cave();
    let server = Arc::new(PresentationServer::start(cave, &runtime::handle())?);
    info!("Presentation server listening on {}", server.addr());
    cx.global_mut::<Presenter>().server = Some(server.clone());
    Ok(server)
}

/// The server, when it has been started.
fn running(cx: &App) -> Option<Arc<PresentationServer>> {
    cx.global::<Presenter>().server.clone()
}

/// Present the note `slug`: start the server if needed, open the deck in
/// the browser and return its URL. A note presented already keeps its deck
/// (and its open pages); the same URL is opened again. The deck is rendered
/// from the note on disk; the caller pushes the editor's body with
/// [`update`] when it differs.
pub fn present(slug: &str, cx: &mut App) -> Result<String, PresentError> {
    let url = server(cx)?.present(slug)?;
    if Host::opens_browser(cx) {
        // GPUI hands the URL to the system; if no browser can be opened,
        // the log still names it.
        info!("Presenting {slug} at {url}");
        cx.open_url(&url);
    }
    Ok(url)
}

/// Render `body` (the editor's body of `slug`, without frontmatter) into
/// the note's deck on the background executor. Nothing happens for a note
/// that is not presented.
pub fn update(slug: &str, body: String, cx: &mut App) {
    let Some(server) = running(cx) else {
        return;
    };
    if !server.is_presented(slug) {
        return;
    }
    let pushes = cx.global::<Presenter>().pushes.clone();
    pushes
        .waiting
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .insert(slug.to_lowercase(), body);
    cx.background_spawn(async move { pushes.render(&server) })
        .detach();
}

/// Whether the note `slug` is presented. Cheap, and false while the server
/// was never started.
pub fn is_presented(slug: &str, cx: &App) -> bool {
    running(cx).is_some_and(|server| server.is_presented(slug))
}

/// Close the deck of `slug`; its pages show that the presentation ended.
/// Returns whether it was presented.
pub fn close(slug: &str, cx: &mut App) -> bool {
    running(cx).is_some_and(|server| server.close(slug))
}

/// Close every deck (another cave opens, the open one is restored over).
pub fn close_all(cx: &mut App) {
    if let Some(server) = running(cx) {
        server.close_all();
    }
}
