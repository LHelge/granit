//! `granit-server`: the self-hosted backup server.
//!
//! Without a subcommand (or with `serve`) it reads its configuration from the
//! environment, opens the SQLite catalog in `DATA_DIR` and applies pending
//! migrations, opens the archive store beside it and serves the HTTP API and
//! the web UI, until SIGTERM or SIGINT stops it (see [`shutdown`]); a stop
//! closes the catalog and exits with status 0. API keys are managed by
//! their owners in the web UI. Logging
//! goes through `tracing`, filtered by `RUST_LOG` (default
//! `granit_server=info`).

mod auth;
mod backups;
mod config;
mod db;
mod error;
mod github;
mod routes;
mod secret;
mod shutdown;
mod storage;
mod web;

use std::sync::Arc;

use clap::{Parser, Subcommand};

use crate::config::ServerConfig;
use crate::error::ServerError;
use crate::github::GitHub;
use crate::routes::AppCtx;
use crate::shutdown::{Shutdown, GRACE_PERIOD};
use crate::storage::Storage;
use crate::web::WebConfig;

/// Granit cave backup server.
#[derive(Parser)]
#[command(name = "granit-server", version, about)]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the HTTP server (default).
    Serve,
}

async fn serve() -> Result<(), ServerError> {
    // First, so that a stop requested while the server starts is not lost.
    let mut shutdown = Shutdown::on_signals().map_err(ServerError::Signals)?;
    let config = ServerConfig::from_env()?;
    let pool = db::open(&config.data_dir).await?;

    let storage = Arc::new(Storage::open(&config.data_dir, config.public_origin.clone()).await?);

    let github = GitHub::new(&config.github)
        .map_err(|err| ServerError::Config(format!("cannot set up sign-in: {err}")))?;
    if config.github.allowed_users.is_empty() {
        tracing::warn!("GITHUB_ALLOWED_USERS is empty or not set: no one can sign in");
    }
    match config.retention {
        Some(keep) => tracing::info!("keeping the newest {keep} complete snapshots of each cave"),
        None => tracing::info!("RETENTION_KEEP is not set: keeping every snapshot"),
    }
    let web = Arc::new(WebConfig {
        github,
        allowed_users: config.github.allowed_users.clone(),
        origin: config.public_origin.clone(),
    });

    let router = routes::router(AppCtx {
        db: pool.clone(),
        storage,
        web,
        retention: config.retention,
    });
    if let Some(signal) = shutdown.requested() {
        tracing::info!("{signal} received while starting: stopping before serving");
        pool.close().await;
        return Ok(());
    }
    let listener = tokio::net::TcpListener::bind(&config.bind_addr)
        .await
        .map_err(|source| ServerError::Bind {
            addr: config.bind_addr.clone(),
            source,
        })?;
    tracing::info!(
        "listening on {}, public origin {}",
        config.bind_addr,
        config.public_origin.as_str()
    );
    let served = shutdown.serve(listener, router, GRACE_PERIOD).await;
    // Closing the last connection checkpoints the WAL into the catalog. It
    // waits for connections still checked out, which no handler holds for
    // longer than a query.
    pool.close().await;
    served.map_err(ServerError::Serve)?;
    Ok(())
}

async fn run(args: Args) -> Result<(), ServerError> {
    match args.command.unwrap_or(Command::Serve) {
        Command::Serve => serve().await,
    }
}

#[expect(
    clippy::print_stderr,
    reason = "a failed command is reported on the operator's terminal, logging or not"
)]
#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "granit_server=info".into()),
        )
        .init();

    if let Err(err) = run(Args::parse()).await {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}
