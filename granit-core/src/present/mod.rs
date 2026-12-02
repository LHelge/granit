//! The presentation server: a note's slides in the system browser, live.
//!
//! [`PresentationServer::start`] binds `127.0.0.1:0` and serves on the given
//! tokio runtime until the server is dropped. The host presents a note
//! ([`PresentationServer::present`], which returns the page's URL to open),
//! pushes the editor's body for it as it changes
//! ([`PresentationServer::update`]) and the caret's offset in it
//! ([`PresentationServer::follow`]), and closes decks
//! ([`PresentationServer::close`], [`PresentationServer::close_all`] on a
//! cave switch). Every call returns its outcome; nothing is announced. A
//! deck is rendered without the decks lock and inserted under it only when
//! no other call presented the note meanwhile, so the pages of a deck keep
//! the watch they subscribed to.
//!
//! # Routes
//!
//! Every route is under `/<token>/`, a random 128-bit token (32 hex digits)
//! per server, so no other local process or web page can guess a URL; a
//! wrong token is 404. A request whose `Host` is not `127.0.0.1:<port>` or
//! `localhost:<port>` is refused with 403 (DNS rebinding).
//!
//! - `deck/<slug>`: the page of a presented note
//!   ([`crate::markdown::DeckBody::page`]), 404 for a note not presented.
//! - `deck/<slug>/slides`: the deck as a live fragment
//!   ([`crate::markdown::DeckBody::fragment`]).
//! - `deck/<slug>/events`: server-sent events. `change` (data: the deck's
//!   revision) on connecting and whenever the deck's rendering changed;
//!   `follow` (data: a slide index) on connecting once the host named the
//!   slide the editor's caret is in ([`PresentationServer::follow`]), and
//!   whenever that slide changes, after the `change` of a body pushed with
//!   it (a caret move alone sends no `change`); `closed` (data: `closed`)
//!   when the deck is closed, which ends the stream.
//! - `presentations/<path>`: the files of `.granit/presentations/`, the
//!   template CSS and its assets.
//! - `builtin/<file>`: the built-in stylesheet of a note with no template
//!   ([`BUILTIN_CSS`] as [`FALLBACK_TEMPLATE_FILE`]).
//! - `cave/<path>`: files under the cave root, for images.
//!
//! The slug is one percent-encoded path segment, matched case-insensitively.
//! No file path escapes its root (`..`, absolute paths, symlinks out), and
//! nothing hidden is served (`.granit/` only through `presentations/`); see
//! [`files::resolve`]. CSS and pages are `Cache-Control: no-store`, so a
//! reload shows an edited template.
//!
//! The page links its images (`Markdown::with_image_url_prefix`) and its
//! template CSS as path-absolute URLs of these routes. The template is the
//! note's `presentation` frontmatter field; without one, or when the named
//! template is missing, the built-in fallback is used.

mod files;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use futures::StreamExt as _;
use parking_lot::Mutex;
use tokio::sync::{oneshot, watch};

use crate::cave::{CaveError, BUILTIN_CSS, PRESENTATIONS_DIR};
use crate::markdown::{DeckBody, Markdown};
use crate::state::{with_shared_cave, SharedCave};
use crate::urls::{encode_path, encode_segment};

/// Errors of the presentation server.
#[derive(Debug, thiserror::Error)]
pub enum PresentError {
    /// The server could not bind its socket or join the runtime.
    #[error("could not start the presentation server: {0}")]
    Start(#[from] std::io::Error),
    /// The note could not be read (no cave, no such note, …).
    #[error(transparent)]
    Cave(#[from] CaveError),
}

/// File name under the `builtin/` route of the built-in stylesheet
/// ([`BUILTIN_CSS`]), which a note with no template, or whose template is
/// missing, links.
const FALLBACK_TEMPLATE_FILE: &str = "default.css";

/// A local HTTP server presenting notes as slides. Dropping it closes every
/// deck (open pages show "Presentation ended") and shuts the server down.
pub struct PresentationServer {
    shared: Arc<Shared>,
    shutdown: Option<oneshot::Sender<()>>,
}

/// What the server's handlers and the host share.
struct Shared {
    cave: SharedCave,
    token: String,
    port: u16,
    /// The presented decks by lowercased slug. Never held across an await.
    decks: Mutex<HashMap<String, Deck>>,
    /// The last revision handed out, across all decks.
    revision: AtomicU64,
}

/// One presented note: its slug as the cave spells it and its state, which
/// every page's event stream watches.
struct Deck {
    slug: String,
    state: watch::Sender<DeckState>,
}

/// A deck's state as its watchers see it.
#[derive(Clone)]
struct DeckState {
    revision: u64,
    /// `None` once the deck is closed.
    view: Option<Arc<DeckView>>,
    /// The slide the editor's caret was last in, `None` before the host
    /// named one ([`PresentationServer::follow`]).
    follow: Option<usize>,
}

/// A rendered deck as the routes serve it.
struct DeckView {
    body: DeckBody,
    template_href: String,
    fragment: String,
}

impl PresentationServer {
    /// Bind `127.0.0.1:0` and serve on `runtime` until dropped. Notes are
    /// read from `cave`, whichever cave it holds at the time.
    pub fn start(cave: SharedCave, runtime: &tokio::runtime::Handle) -> Result<Self, PresentError> {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared {
            cave,
            token: format!("{:032x}", rand::random::<u128>()),
            port,
            decks: Mutex::new(HashMap::new()),
            revision: AtomicU64::new(0),
        });
        let listener = {
            let _runtime = runtime.enter();
            tokio::net::TcpListener::from_std(listener)?
        };
        let app = router(shared.clone());
        let (shutdown, stop) = oneshot::channel::<()>();
        runtime.spawn(async move {
            let serve = axum::serve(listener, app).with_graceful_shutdown(async {
                let _ = stop.await;
            });
            if let Err(err) = serve.await {
                log::warn!("presentation server stopped: {err}");
            }
        });
        Ok(Self {
            shared,
            shutdown: Some(shutdown),
        })
    }

    /// The address the server listens on.
    pub fn addr(&self) -> SocketAddr {
        SocketAddr::from((Ipv4Addr::LOCALHOST, self.shared.port))
    }

    /// Present the note `slug` (case-insensitive): render it from disk
    /// unless it is presented already (then its deck stays as last pushed),
    /// and return the URL of its page.
    pub fn present(&self, slug: &str) -> Result<String, PresentError> {
        if let Some(slug) = self.presented_slug(slug) {
            return Ok(self.shared.deck_url(&slug));
        }
        let (slug, view) = self.shared.render(slug, None)?;
        // Rendered without the lock: a deck another call presented
        // meanwhile is kept, so its pages' watch stays the one they hold.
        let mut decks = self.shared.decks.lock();
        let deck = decks.entry(slug.to_lowercase()).or_insert_with(|| Deck {
            slug,
            state: watch::Sender::new(DeckState {
                revision: self.shared.next_revision(),
                view: Some(Arc::new(view)),
                follow: None,
            }),
        });
        Ok(self.shared.deck_url(&deck.slug))
    }

    /// Render `body` (the note's body without frontmatter, as the editor
    /// holds it) as the deck of the presented note `slug`; its template and
    /// dates are read from the note on disk. Returns whether the deck
    /// changed, which the open pages are told: `false` for a note not
    /// presented and for a rendering equal to the last.
    pub fn update(&self, slug: &str, body: &str) -> Result<bool, PresentError> {
        // Deliberate: a note not presented is not rendered at all (the
        // editor pushes every edit of every note). The check after
        // rendering, under the lock, is the one that decides.
        if self.presented_slug(slug).is_none() {
            return Ok(false);
        }
        let (slug, view) = self.shared.render(slug, Some(body))?;
        let decks = self.shared.decks.lock();
        let Some(deck) = decks.get(&slug.to_lowercase()) else {
            return Ok(false);
        };
        let revision = self.shared.next_revision();
        Ok(deck.state.send_if_modified(|state| {
            // The fragment holds everything a page shows: the slides, the
            // body's properties (title, dates) and the template.
            let unchanged = state
                .view
                .as_ref()
                .is_some_and(|old| old.fragment == view.fragment);
            if !unchanged {
                state.revision = revision;
            }
            // Stored either way: an edit that renders the same (a blank
            // line, a comment) still moves the slides' offsets, which
            // `follow` maps the caret through. Unchanged, the pages are not
            // told (the watch keeps the value without notifying).
            state.view = Some(Arc::new(view));
            !unchanged
        }))
    }

    /// The editor's caret of the presented note `slug` is at the body byte
    /// `offset` of the body last rendered ([`Self::update`], or the one on
    /// disk): the open pages that follow the editor are sent the slide
    /// holding it (a `follow` event, never a `change`). Returns whether that
    /// slide differs from the one last sent; `false` for a note not
    /// presented or a deck without slides.
    pub fn follow(&self, slug: &str, offset: usize) -> bool {
        let decks = self.shared.decks.lock();
        let Some(deck) = decks.get(&slug.to_lowercase()) else {
            return false;
        };
        deck.state.send_if_modified(|state| {
            let index = state
                .view
                .as_ref()
                .and_then(|view| view.body.slide_at(offset));
            if index.is_none() || index == state.follow {
                return false;
            }
            state.follow = index;
            true
        })
    }

    /// The slide last sent to the pages of `slug` by [`Self::follow`].
    pub fn followed(&self, slug: &str) -> Option<usize> {
        self.shared
            .deck_state(slug)
            .and_then(|state| state.borrow().follow)
    }

    /// Close the deck of `slug` (a note renamed or deleted while
    /// presented): its pages show that the presentation ended. Returns
    /// whether it was presented.
    pub fn close(&self, slug: &str) -> bool {
        let deck = self.shared.decks.lock().remove(&slug.to_lowercase());
        deck.map(|deck| self.shared.close_deck(deck)).is_some()
    }

    /// Close every deck (another cave opens, the app quits).
    pub fn close_all(&self) {
        let decks: Vec<Deck> = self.shared.decks.lock().drain().map(|(_, d)| d).collect();
        for deck in decks {
            self.shared.close_deck(deck);
        }
    }

    /// Whether the note `slug` (case-insensitive) is presented.
    pub fn is_presented(&self, slug: &str) -> bool {
        self.presented_slug(slug).is_some()
    }

    /// The slugs of every presented note, as the cave spelled them when
    /// they were presented, sorted (for the host to close the decks of
    /// notes that are gone).
    pub fn presented_slugs(&self) -> Vec<String> {
        let mut slugs: Vec<String> = self
            .shared
            .decks
            .lock()
            .values()
            .map(|deck| deck.slug.clone())
            .collect();
        slugs.sort();
        slugs
    }

    /// The presented slug matching `slug`, as the cave spelled it.
    fn presented_slug(&self, slug: &str) -> Option<String> {
        self.shared
            .decks
            .lock()
            .get(&slug.to_lowercase())
            .map(|deck| deck.slug.clone())
    }
}

impl Drop for PresentationServer {
    fn drop(&mut self) {
        // Ends every event stream, so the graceful shutdown can finish.
        self.close_all();
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
    }
}

impl Shared {
    fn next_revision(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The page URL of the deck `slug`.
    fn deck_url(&self, slug: &str) -> String {
        format!(
            "http://127.0.0.1:{}/{}/deck/{}",
            self.port,
            self.token,
            encode_segment(slug)
        )
    }

    /// Tell the deck's watchers that it is closed.
    fn close_deck(&self, deck: Deck) {
        log::info!("Presentation of {} closed", deck.slug);
        let revision = self.next_revision();
        deck.state.send_replace(DeckState {
            revision,
            view: None,
            follow: None,
        });
    }

    /// The deck's current state, `None` when it is not presented.
    fn deck_state(&self, slug: &str) -> Option<watch::Receiver<DeckState>> {
        self.decks
            .lock()
            .get(&slug.to_lowercase())
            .map(|deck| deck.state.subscribe())
    }

    /// The open deck's view, `None` when it is not presented.
    fn deck_view(&self, slug: &str) -> Option<Arc<DeckView>> {
        self.deck_state(slug)?.borrow().view.clone()
    }

    /// Render the note `slug`: `body` (a live update), or the body on disk
    /// (a new deck, which retries the diagrams that timed out before), with
    /// the template and dates of the note on disk. Returns the slug as the
    /// cave spells it. The cave is locked only to read the note and its
    /// paths.
    fn render(&self, slug: &str, body: Option<&str>) -> Result<(String, DeckView), PresentError> {
        let (slug, raw, dir, template) = with_shared_cave(&self.cave, |cave| {
            let slug = cave.resolve_slug(slug)?;
            let raw = cave.read_note_raw(&slug)?;
            let dir = cave.note_dir(&slug)?;
            let template = Markdown::new(&raw).presentation().and_then(|name| {
                let path = cave.presentation_path(name.trim()).ok()?;
                let relative = path.strip_prefix(cave.presentations_dir()).ok()?;
                Some(relative.to_string_lossy().replace('\\', "/"))
            });
            Ok((slug, raw, dir, template))
        })?;
        let disk = Markdown::new(&raw);
        let markdown = Markdown::body_only(body.unwrap_or(disk.body()))
            .with_image_base(dir)
            .with_image_url_prefix(format!("/{}/cave/", self.token));
        let deck = match body {
            Some(_) => markdown.render_deck(&slug, disk.frontmatter()),
            None => markdown.render_new_deck(&slug, disk.frontmatter()),
        };
        let template_href = match template {
            Some(file) => format!("/{}/presentations/{}", self.token, encode_path(&file)),
            None => format!("/{}/builtin/{FALLBACK_TEMPLATE_FILE}", self.token),
        };
        let fragment = deck.fragment(&template_href);
        Ok((
            slug,
            DeckView {
                body: deck,
                template_href,
                fragment,
            },
        ))
    }

    /// The cave root, `None` without a cave. Not through `with_shared_cave`:
    /// the root needs no scan, and this runs on a runtime thread, where a
    /// first scan of the cave (blocking file I/O) must not.
    fn cave_root(&self) -> Option<PathBuf> {
        self.cave
            .lock()
            .as_ref()
            .map(|cave| cave.path().to_path_buf())
    }

    /// Whether `host` (a `Host` header) names this server.
    fn allowed_host(&self, host: &str) -> bool {
        [
            format!("127.0.0.1:{}", self.port),
            format!("localhost:{}", self.port),
        ]
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
    }
}

/// The server's routes, under `/<token>`, behind the `Host` check.
fn router(shared: Arc<Shared>) -> Router {
    let routes = Router::new()
        .route("/deck/{slug}", get(page))
        .route("/deck/{slug}/slides", get(fragment))
        .route("/deck/{slug}/events", get(events))
        .route("/presentations/{*path}", get(presentation_file))
        .route("/builtin/{*path}", get(builtin_file))
        .route("/cave/{*path}", get(cave_file));
    Router::new()
        .nest(&format!("/{}", shared.token), routes)
        .layer(middleware::from_fn_with_state(shared.clone(), check_host))
        .with_state(shared)
}

/// Refuse a request whose `Host` is not this server.
async fn check_host(State(shared): State<Arc<Shared>>, request: Request, next: Next) -> Response {
    let allowed = request
        .headers()
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
        .is_some_and(|host| shared.allowed_host(host));
    if allowed {
        next.run(request).await
    } else {
        (StatusCode::FORBIDDEN, "Forbidden").into_response()
    }
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, "Not found").into_response()
}

/// An HTML response that is never cached.
fn html(body: String) -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        body,
    )
        .into_response()
}

async fn page(State(shared): State<Arc<Shared>>, Path(slug): Path<String>) -> Response {
    match shared.deck_view(&slug) {
        Some(view) => html(view.body.page(&view.template_href)),
        None => (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            "This presentation is not open in Granit.",
        )
            .into_response(),
    }
}

async fn fragment(State(shared): State<Arc<Shared>>, Path(slug): Path<String>) -> Response {
    match shared.deck_view(&slug) {
        Some(view) => html(view.fragment.clone()),
        None => not_found(),
    }
}

async fn events(State(shared): State<Arc<Shared>>, Path(slug): Path<String>) -> Response {
    let Some(state) = shared.deck_state(&slug) else {
        return not_found();
    };
    let watching = Watching {
        state,
        sent_revision: None,
        sent_follow: None,
    };
    let stream = futures::stream::unfold(Some(watching), |watching| async move {
        let mut watching = watching?;
        let events = watching.next_events().await;
        let open = !events.iter().any(|event| matches!(event, Sent::Closed));
        Some((events, open.then_some(watching)))
    })
    .flat_map(|events| {
        futures::stream::iter(
            events
                .into_iter()
                .map(|event| Ok::<_, Infallible>(event.event())),
        )
    });
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

/// One page's event stream: the deck's state and what it was last sent.
struct Watching {
    state: watch::Receiver<DeckState>,
    /// `None` until the first event, which is always a `change`.
    sent_revision: Option<u64>,
    sent_follow: Option<usize>,
}

/// An event of a page's stream.
enum Sent {
    Change(u64),
    Follow(usize),
    Closed,
}

impl Sent {
    fn event(&self) -> Event {
        match self {
            Sent::Change(revision) => Event::default().event("change").data(revision.to_string()),
            Sent::Follow(index) => Event::default().event("follow").data(index.to_string()),
            Sent::Closed => Event::default().event("closed").data("closed"),
        }
    }
}

impl Watching {
    /// Wait for the deck to change (not on the first call) and return what
    /// the page has not seen yet: a `change` when the rendering changed, a
    /// `follow` when the followed slide did, or `closed`.
    async fn next_events(&mut self) -> Vec<Sent> {
        loop {
            if self.sent_revision.is_some() && self.state.changed().await.is_err() {
                return vec![Sent::Closed];
            }
            let (revision, follow) = {
                let current = self.state.borrow_and_update();
                if current.view.is_none() {
                    return vec![Sent::Closed];
                }
                (current.revision, current.follow)
            };
            let mut events = Vec::new();
            if self.sent_revision != Some(revision) {
                self.sent_revision = Some(revision);
                events.push(Sent::Change(revision));
            }
            if let Some(index) = follow.filter(|index| self.sent_follow != Some(*index)) {
                self.sent_follow = Some(index);
                events.push(Sent::Follow(index));
            }
            if !events.is_empty() {
                return events;
            }
        }
    }
}

/// Serve the file `requested` under `root` (see [`files::resolve`]).
async fn serve_file(root: PathBuf, requested: String) -> Response {
    let read = tokio::task::spawn_blocking(move || {
        let path = files::resolve(&root, &requested)?;
        let bytes = std::fs::read(&path).ok()?;
        Some((files::content_type(&path), bytes))
    })
    .await;
    match read {
        Ok(Some((content_type, bytes))) => file_response(content_type, Body::from(bytes)),
        _ => not_found(),
    }
}

/// A served file: CSS never cached, everything else revalidated; never
/// sniffed, and sandboxed when opened on its own (an SVG runs no script).
fn file_response(content_type: &'static str, body: Body) -> Response {
    let cache = if content_type.starts_with("text/css") {
        "no-store"
    } else {
        "no-cache"
    };
    let mut response = Response::new(body);
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox"),
    );
    response
}

async fn presentation_file(
    State(shared): State<Arc<Shared>>,
    Path(path): Path<String>,
) -> Response {
    match shared.cave_root() {
        Some(root) => serve_file(root.join(PRESENTATIONS_DIR), path).await,
        None => not_found(),
    }
}

async fn builtin_file(Path(path): Path<String>) -> Response {
    if path == FALLBACK_TEMPLATE_FILE {
        file_response("text/css; charset=utf-8", Body::from(BUILTIN_CSS))
    } else {
        not_found()
    }
}

async fn cave_file(State(shared): State<Arc<Shared>>, Path(path): Path<String>) -> Response {
    match shared.cave_root() {
        Some(root) => serve_file(root, path).await,
        None => not_found(),
    }
}
