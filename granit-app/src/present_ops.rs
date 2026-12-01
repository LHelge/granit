//! Presenting notes as slides in the system browser, on top of the core's
//! [`PresentationServer`]; nothing else in the app touches the server.
//!
//! The server is started on the first [`present`], on the tokio runtime of
//! [`crate::runtime`], and lives until the app quits. [`present`] returns
//! the deck's URL and opens it in the browser (only with
//! [`crate::host::HostOptions::open_browser`], so never in tests). While a
//! note is presented, the note view hands the editor's body to [`update`]
//! after a short pause in typing, with the caret's offset, and the caret
//! alone to [`follow`] when it moves; both go through one queue, rendered
//! on the background executor in order, so a slide index never reaches the
//! pages before the body it belongs to. The open pages follow the text and
//! show the caret's slide. [`close_all`] runs before another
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

/// The editor bodies and carets waiting to be sent to their decks, latest
/// per slug. A background job takes `rendering` before it drains `waiting`,
/// so a push never lands after a newer one of the same note: a job that
/// drained an older push has sent it before the next job can drain the
/// newer.
#[derive(Default)]
struct Pushes {
    waiting: Mutex<HashMap<String, Push>>,
    rendering: Mutex<()>,
}

/// What waits to be sent to one deck.
#[derive(Default)]
struct Push {
    /// The editor's body, to render.
    body: Option<String>,
    /// The caret's byte offset in the editor's body: in `body` when one
    /// waits, else in the body last sent. Sent after `body`, so the slide
    /// it names is one of the deck's.
    caret: Option<usize>,
}

impl Pushes {
    /// Queue `push` for `slug`: a body replaces a waiting one (with its
    /// caret), a caret alone keeps a waiting body.
    fn queue(&self, slug: &str, push: Push) {
        let mut waiting = self.waiting.lock().unwrap_or_else(|err| err.into_inner());
        let entry = waiting.entry(slug.to_lowercase()).or_default();
        if push.body.is_some() {
            *entry = push;
        } else if push.caret.is_some() {
            entry.caret = push.caret;
        }
    }

    /// Send every waiting push to its deck: the body first, then the caret.
    fn render(&self, server: &PresentationServer) {
        let _rendering = self.rendering.lock().unwrap_or_else(|err| err.into_inner());
        let waiting: Vec<(String, Push)> = self
            .waiting
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .drain()
            .collect();
        for (slug, push) in waiting {
            if let Some(body) = &push.body {
                if let Err(err) = server.update(&slug, body) {
                    warn!("Could not update the presentation of {slug}: {err}");
                }
            }
            if let Some(caret) = push.caret {
                server.follow(&slug, caret);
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
/// the note's deck on the background executor, then show the slide holding
/// `caret` (the editor's caret, a byte offset in `body`; `None` before the
/// editor is installed) in the pages that follow the editor. Nothing
/// happens for a note that is not presented.
pub fn update(slug: &str, body: String, caret: Option<usize>, cx: &mut App) {
    send(
        slug,
        Push {
            body: Some(body),
            caret,
        },
        cx,
    );
}

/// The caret of the editor of `slug` moved to the byte offset `caret` of
/// the body last given to [`update`] (the caller has no newer body waiting
/// to be pushed): the pages that follow the editor show the slide holding
/// it. Ordered with [`update`], on the background executor; the pages hear
/// of it only when the slide changes. Nothing happens for a note that is
/// not presented.
pub fn follow(slug: &str, caret: usize, cx: &mut App) {
    send(
        slug,
        Push {
            body: None,
            caret: Some(caret),
        },
        cx,
    );
}

/// Queue `push` for the deck of `slug` and send it on the background
/// executor.
fn send(slug: &str, push: Push, cx: &mut App) {
    let Some(server) = running(cx) else {
        return;
    };
    if !server.is_presented(slug) {
        return;
    }
    let pushes = cx.global::<Presenter>().pushes.clone();
    pushes.queue(slug, push);
    cx.background_spawn(async move { pushes.render(&server) })
        .detach();
}

/// The slide the pages of `slug` were last told the caret is in.
#[cfg(test)]
pub fn followed(slug: &str, cx: &App) -> Option<usize> {
    running(cx).and_then(|server| server.followed(slug))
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
