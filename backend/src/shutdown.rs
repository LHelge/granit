//! Stopping the server on SIGTERM or SIGINT, promptly and without leaving
//! half-written state.
//!
//! [`Shutdown::on_signals`] listens from the start of the process, so a
//! signal that arrives while the server is still starting is kept: the
//! server sees it in [`Shutdown::requested`] and stops before it binds its
//! port. While [`Shutdown::serve`] runs, the first signal closes the
//! listener, so new connections are refused, and lets the requests in flight
//! finish; idle keep-alive connections are closed at once. The wait ends
//! when they are done, when the grace period runs out, or at a second
//! signal, and the result is logged in one line. The caller then closes the
//! catalog and returns from `main`.
//!
//! A request still running then is cut when the process exits and its
//! future is dropped. For an upload that drop removes the temporary file
//! (see [`crate::storage`]), and whatever a hard kill leaves in `tmp/` is
//! swept at the next start, so `archives/` only ever holds archives whose
//! size and SHA-256 were checked. The aim is a clean exit, not finishing
//! every transfer: a large archive cannot arrive within any stop timeout,
//! and the desktop app's next backup sends it again.

use std::future::IntoFuture;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use axum::Router;
use http_body_util::BodyExt;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};

/// How long a stop waits for the requests in flight before the server exits
/// anyway. It stays below the `stop_timeout` of `backend/backup.stack.toml`
/// (15 s) and below the 10 s Docker and Podman give by default, leaving the
/// rest for closing the catalog before the container is killed. An API call
/// or a page takes milliseconds and a small transfer a few seconds; a large
/// one cannot finish in any sensible stop timeout, so a longer wait would
/// only lengthen the outage of a deploy.
pub const GRACE_PERIOD: Duration = Duration::from_secs(8);

/// The requests to stop: the signals the process receives, by name.
pub struct Shutdown {
    requests: mpsc::UnboundedReceiver<&'static str>,
}

/// How serving ended after a stop request.
#[derive(Debug, PartialEq, Eq)]
pub enum Stopped {
    /// Every request in flight finished.
    Drained,
    /// The grace period ran out with `cut` requests still running.
    GraceElapsed { cut: usize },
    /// A second stop request came with `cut` requests still running.
    Forced { cut: usize },
}

impl Shutdown {
    /// Listen for SIGTERM (what `docker stop` and hoster send) and SIGINT
    /// (Ctrl-C) from now on.
    pub fn on_signals() -> std::io::Result<Self> {
        let (sender, requests) = mpsc::unbounded_channel();
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            for (kind, name) in [
                (SignalKind::terminate(), "SIGTERM"),
                (SignalKind::interrupt(), "SIGINT"),
            ] {
                let mut stream = signal(kind)?;
                let sender = sender.clone();
                tokio::spawn(async move {
                    while stream.recv().await.is_some() {
                        if sender.send(name).is_err() {
                            break;
                        }
                    }
                });
            }
        }
        #[cfg(not(unix))]
        tokio::spawn(async move {
            while tokio::signal::ctrl_c().await.is_ok() {
                if sender.send("Ctrl-C").is_err() {
                    break;
                }
            }
        });
        Ok(Self { requests })
    }

    /// Stop requests sent by hand through the returned sender, for tests.
    #[cfg(test)]
    pub fn manual() -> (mpsc::UnboundedSender<&'static str>, Self) {
        let (sender, requests) = mpsc::unbounded_channel();
        (sender, Self { requests })
    }

    /// The signal that asked to stop so far, if one did; does not wait.
    pub fn requested(&mut self) -> Option<&'static str> {
        self.requests.try_recv().ok()
    }

    /// The next stop request. Never resolves once no request can come.
    async fn next(&mut self) -> &'static str {
        match self.requests.recv().await {
            Some(name) => name,
            None => std::future::pending().await,
        }
    }

    /// Serve `router` on `listener` until a stop request, then wait for the
    /// requests in flight for at most `grace`, and log how it ended. An
    /// error is the listener failing, before any stop request.
    pub async fn serve(
        mut self,
        listener: TcpListener,
        router: Router,
        grace: Duration,
    ) -> std::io::Result<Stopped> {
        let in_flight = InFlight::default();
        let router = router.layer(axum::middleware::from_fn_with_state(
            in_flight.clone(),
            track,
        ));
        let (stop, stopping) = oneshot::channel::<()>();
        let server = axum::serve(listener, router).with_graceful_shutdown(async move {
            // A dropped sender stops the server too.
            let _ = stopping.await;
        });
        let mut server = std::pin::pin!(server.into_future());

        let signal = tokio::select! {
            result = &mut server => return result.map(|()| Stopped::Drained),
            signal = self.next() => signal,
        };
        let waited_for = in_flight.count();
        // The receiver lives inside the server, which is still running.
        let _ = stop.send(());

        let (stopped, second) = tokio::select! {
            result = &mut server => {
                result?;
                (Stopped::Drained, None)
            }
            () = tokio::time::sleep(grace) => {
                (Stopped::GraceElapsed { cut: in_flight.count() }, None)
            }
            second = self.next() => (Stopped::Forced { cut: in_flight.count() }, Some(second)),
        };
        match (&stopped, second) {
            (Stopped::Drained, _) => tracing::info!(
                "{signal} received: stopped after {waited_for} request(s) in flight finished"
            ),
            (Stopped::GraceElapsed { cut }, _) => tracing::warn!(
                "{signal} received: waited for {waited_for} request(s) in flight, the grace \
                 period of {}s ran out with {cut} still running; stopping anyway",
                grace.as_secs()
            ),
            (Stopped::Forced { cut }, second) => tracing::warn!(
                "{signal} received, then {}: stopping at once with {cut} of {waited_for} \
                 request(s) still running",
                second.unwrap_or("another signal")
            ),
        }
        Ok(stopped)
    }
}

/// The number of requests whose response is not yet fully sent.
#[derive(Clone, Default)]
struct InFlight(Arc<AtomicUsize>);

/// One request counted in [`InFlight`] until it drops.
struct InFlightGuard(Arc<AtomicUsize>);

impl InFlight {
    fn enter(&self) -> InFlightGuard {
        self.0.fetch_add(1, Ordering::SeqCst);
        InFlightGuard(self.0.clone())
    }

    fn count(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Middleware counting each request in [`InFlight`] until its response body
/// is sent or dropped: a download streams long after its handler returned.
/// A free function because axum's `from_fn` takes one.
async fn track(State(in_flight): State<InFlight>, request: Request, next: Next) -> Response {
    let guard = in_flight.enter();
    next.run(request).await.map(|body| {
        Body::new(body.map_frame(move |frame| {
            let _counted = &guard;
            frame
        }))
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::SocketAddr;

    use axum::routing::get;
    use tokio::sync::Notify;
    use tokio::task::JoinHandle;

    use super::*;
    use crate::config::DataDir;
    use crate::routes::testing::{create, insert_key, test_ctx, ORIGIN};
    use crate::storage::Storage;

    /// Long enough that no test ends by it unless it means to.
    const LONG: Duration = Duration::from_secs(60);

    /// Longer than any of the tests' stops should take.
    const PROMPTLY: Duration = Duration::from_secs(5);

    struct Running {
        addr: SocketAddr,
        stop: mpsc::UnboundedSender<&'static str>,
        server: JoinHandle<std::io::Result<Stopped>>,
    }

    async fn start(router: Router, grace: Duration) -> Running {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (stop, shutdown) = Shutdown::manual();
        let server = tokio::spawn(shutdown.serve(listener, router, grace));
        Running { addr, stop, server }
    }

    /// `/slow` tells `entered` it has started and answers once `release` is
    /// notified; `/quick` answers at once.
    fn gated_router(entered: mpsc::UnboundedSender<()>, release: Arc<Notify>) -> Router {
        Router::new()
            .route(
                "/slow",
                get(move || {
                    let entered = entered.clone();
                    let release = release.clone();
                    async move {
                        entered.send(()).unwrap();
                        release.notified().await;
                        "done"
                    }
                }),
            )
            .route("/quick", get(|| async { "ok" }))
    }

    /// `/hang` never answers.
    fn hanging_router(entered: mpsc::UnboundedSender<()>) -> Router {
        Router::new().route(
            "/hang",
            get(move || {
                let entered = entered.clone();
                async move {
                    entered.send(()).unwrap();
                    std::future::pending::<()>().await;
                }
            }),
        )
    }

    async fn stopped_promptly(server: JoinHandle<std::io::Result<Stopped>>) -> Stopped {
        tokio::time::timeout(PROMPTLY, server)
            .await
            .expect("the server did not stop in time")
            .unwrap()
            .unwrap()
    }

    #[tokio::test]
    async fn a_stop_refuses_new_connections_and_lets_a_request_in_flight_finish() {
        let (entered_tx, mut entered) = mpsc::unbounded_channel();
        let release = Arc::new(Notify::new());
        let running = start(gated_router(entered_tx, release.clone()), LONG).await;
        let request = tokio::spawn(reqwest::get(format!("http://{}/slow", running.addr)));
        entered.recv().await.unwrap();

        running.stop.send("SIGTERM").unwrap();
        tokio::time::timeout(PROMPTLY, async {
            while tokio::net::TcpStream::connect(running.addr).await.is_ok() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("new connections were still accepted");
        assert!(!running.server.is_finished());

        release.notify_one();
        let response = request.await.unwrap().unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert_eq!(response.text().await.unwrap(), "done");
        assert_eq!(stopped_promptly(running.server).await, Stopped::Drained);
    }

    #[tokio::test]
    async fn an_idle_keep_alive_connection_does_not_hold_the_stop() {
        let (entered_tx, _entered) = mpsc::unbounded_channel();
        let running = start(gated_router(entered_tx, Arc::new(Notify::new())), LONG).await;
        // The client keeps its connection open for the next request.
        let client = reqwest::Client::new();
        let response = client
            .get(format!("http://{}/quick", running.addr))
            .send()
            .await
            .unwrap();
        assert_eq!(response.text().await.unwrap(), "ok");

        running.stop.send("SIGTERM").unwrap();
        assert_eq!(stopped_promptly(running.server).await, Stopped::Drained);
        drop(client);
    }

    #[tokio::test]
    async fn a_request_running_past_the_grace_period_does_not_hold_the_stop() {
        let (entered_tx, mut entered) = mpsc::unbounded_channel();
        let running = start(hanging_router(entered_tx), Duration::from_millis(100)).await;
        let _request = tokio::spawn(reqwest::get(format!("http://{}/hang", running.addr)));
        entered.recv().await.unwrap();

        running.stop.send("SIGTERM").unwrap();
        assert_eq!(
            stopped_promptly(running.server).await,
            Stopped::GraceElapsed { cut: 1 }
        );
    }

    #[tokio::test]
    async fn a_second_signal_ends_the_wait_at_once() {
        let (entered_tx, mut entered) = mpsc::unbounded_channel();
        let running = start(hanging_router(entered_tx), LONG).await;
        let _request = tokio::spawn(reqwest::get(format!("http://{}/hang", running.addr)));
        entered.recv().await.unwrap();

        running.stop.send("SIGTERM").unwrap();
        running.stop.send("SIGINT").unwrap();
        assert_eq!(
            stopped_promptly(running.server).await,
            Stopped::Forced { cut: 1 }
        );
    }

    #[tokio::test]
    async fn a_signal_before_serving_is_kept() {
        let (stop, mut shutdown) = Shutdown::manual();
        assert_eq!(shutdown.requested(), None);
        stop.send("SIGTERM").unwrap();
        assert_eq!(shutdown.requested(), Some("SIGTERM"));
    }

    /// An upload still streaming when the grace period runs out: the server
    /// stops, the process exits (its runtime is dropped), and after a
    /// restart neither `tmp/` nor `archives/` holds anything of it.
    #[test]
    fn an_upload_cut_by_a_stop_leaves_nothing_after_a_restart() {
        let server_runtime = tokio::runtime::Runtime::new().unwrap();
        let (dir, ctx, listener, upload_path) = server_runtime.block_on(async {
            let (dir, ctx) = test_ctx().await;
            let (token, _) = insert_key(&ctx.db, "laptop").await;
            let created = create(&ctx, &token, "my-cave").await;
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let path = created.upload_url.strip_prefix(ORIGIN).unwrap().to_string();
            (dir, ctx, listener, path)
        });
        let addr = listener.local_addr().unwrap();
        let tmp_count = || std::fs::read_dir(dir.path().join("tmp")).unwrap().count();
        let archive_count = || {
            std::fs::read_dir(dir.path().join("archives"))
                .unwrap()
                .count()
        };

        // Half the archive, then nothing: the client stalls, as a slow
        // network does. The connection waits in the backlog until served.
        let mut client = std::net::TcpStream::connect(addr).unwrap();
        let archive = crate::routes::testing::ARCHIVE;
        write!(
            client,
            "PUT {upload_path} HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {}\r\n\r\n",
            archive.len()
        )
        .unwrap();
        client.write_all(&archive[..archive.len() / 2]).unwrap();

        let stopped = server_runtime.block_on(async {
            let (stop, shutdown) = Shutdown::manual();
            let server = tokio::spawn(shutdown.serve(
                listener,
                crate::routes::router(ctx),
                Duration::from_millis(100),
            ));
            tokio::time::timeout(PROMPTLY, async {
                while tmp_count() == 0 {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("the upload did not start");
            stop.send("SIGTERM").unwrap();
            stopped_promptly(server).await
        });
        assert_eq!(stopped, Stopped::GraceElapsed { cut: 1 });

        // The process exits; the client is still connected.
        drop(server_runtime);
        let restart = tokio::runtime::Runtime::new().unwrap();
        restart
            .block_on(Storage::open(
                &DataDir::from(dir.path().to_path_buf()),
                ORIGIN.parse().unwrap(),
            ))
            .unwrap();
        assert_eq!(tmp_count(), 0);
        assert_eq!(archive_count(), 0);
        drop(client);
    }
}
