//! The presentation server: a note's slides in the system browser, live.
//!
//! [`PresentationServer::start`] binds `127.0.0.1:0` and serves on the given
//! tokio runtime until the server is dropped. The host presents a note
//! ([`PresentationServer::present`], which returns the page's URL to open),
//! pushes the editor's body for it as it changes
//! ([`PresentationServer::update`]) and closes decks
//! ([`PresentationServer::close`], [`PresentationServer::close_all`] on a
//! cave switch). Every call returns its outcome; nothing is announced.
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
//!   revision) on connecting and whenever the deck changed; `closed` (data:
//!   `closed`) when the deck is closed, which ends the stream.
//! - `presentations/<path>`: the files of `.granit/presentations/`, the
//!   template CSS and its assets.
//! - `builtin/<file>`: the built-in stylesheet of a note with no template
//!   ([`fallback_template`]).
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
use parking_lot::Mutex;
use tokio::sync::{oneshot, watch};

use crate::cave::{CaveError, DEFAULT_DARK_CSS, PRESENTATIONS_DIR};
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

/// File name of the built-in stylesheet under the `builtin/` route.
const FALLBACK_TEMPLATE_FILE: &str = "default.css";

/// The built-in stylesheet of a note with no template, or whose template is
/// missing: its file name under the `builtin/` route and its CSS.
pub fn fallback_template() -> (&'static str, &'static str) {
    (FALLBACK_TEMPLATE_FILE, DEFAULT_DARK_CSS)
}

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
        let revision = self.shared.next_revision();
        let deck = Deck {
            slug: slug.clone(),
            state: watch::Sender::new(DeckState {
                revision,
                view: Some(Arc::new(view)),
            }),
        };
        self.shared.decks.lock().insert(slug.to_lowercase(), deck);
        Ok(self.shared.deck_url(&slug))
    }

    /// Render `body` (the note's body without frontmatter, as the editor
    /// holds it) as the deck of the presented note `slug`; its template and
    /// dates are read from the note on disk. Returns whether the deck
    /// changed, which the open pages are told: `false` for a note not
    /// presented and for a rendering equal to the last.
    pub fn update(&self, slug: &str, body: &str) -> Result<bool, PresentError> {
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
                *state = DeckState {
                    revision,
                    view: Some(Arc::new(view)),
                };
            }
            !unchanged
        }))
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
        let revision = self.next_revision();
        deck.state.send_replace(DeckState {
            revision,
            view: None,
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

    /// Render the note `slug`: `body`, or the body on disk, with the
    /// template and dates of the note on disk. Returns the slug as the cave
    /// spells it. The cave is locked only to read the note and its paths.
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
        let body = Markdown::body_only(body.unwrap_or(disk.body()))
            .with_image_base(dir)
            .with_image_url_prefix(format!("/{}/cave/", self.token));
        let deck = body.render_deck(&slug, disk.frontmatter());
        let template_href = match template {
            Some(file) => format!("/{}/presentations/{}", self.token, encode_path(&file)),
            None => format!("/{}/builtin/{}", self.token, fallback_template().0),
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

    /// The cave root, `None` without a cave.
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
    let closed = || Event::default().event("closed").data("closed");
    let stream = futures::stream::unfold(Some((state, true)), move |watching| async move {
        let (mut state, first) = watching?;
        if !first && state.changed().await.is_err() {
            return Some((Ok::<_, Infallible>(closed()), None));
        }
        let revision = {
            let current = state.borrow_and_update();
            current.view.as_ref().map(|_| current.revision)
        };
        Some(match revision {
            Some(revision) => (
                Ok(Event::default().event("change").data(revision.to_string())),
                Some((state, false)),
            ),
            None => (Ok(closed()), None),
        })
    });
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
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
    let (file, css) = fallback_template();
    if path == file {
        file_response("text/css; charset=utf-8", Body::from(css))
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
