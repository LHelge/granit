//! `granit-server`: the self-hosted backup server and its operator CLI.
//!
//! Without a subcommand (or with `serve`) it reads its configuration from the
//! environment, opens the SQLite catalog in `DATA_DIR` and applies pending
//! migrations, opens the archive store beside it and serves the HTTP API and
//! the web UI. The other subcommands manage API keys in the same catalog and
//! exit. Logging goes through `tracing`, filtered by `RUST_LOG` (default
//! `granit_server=info`).

mod auth;
mod cli;
mod config;
mod db;
mod error;
mod github;
mod routes;
mod storage;
mod web;

use std::sync::Arc;

use clap::{Parser, Subcommand};
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::config::{DataDir, ServerConfig};
use crate::error::ServerError;
use crate::github::GitHub;
use crate::routes::AppCtx;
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
    /// Create a new API key and print its token once.
    CreateKey {
        /// Human-readable key name, e.g. the machine it belongs to.
        #[arg(long)]
        name: String,
    },
    /// List all API keys.
    ListKeys,
    /// Revoke an API key's token and print a replacement, preserving backup access.
    RevokeKey {
        #[arg(long)]
        id: Uuid,
    },
}

/// The catalog of `DATA_DIR`, for the CLI subcommands.
async fn open_catalog() -> Result<SqlitePool, ServerError> {
    db::open(&DataDir::from_env()).await
}

async fn serve() -> Result<(), ServerError> {
    let config = ServerConfig::from_env()?;
    let pool = db::open(&config.data_dir).await?;

    let storage = Arc::new(Storage::open(&config.data_dir, config.public_origin.clone()).await?);

    let github = GitHub::new(&config.github)
        .map_err(|err| ServerError::Config(format!("cannot set up sign-in: {err}")))?;
    if config.github.allowed_users.is_empty() {
        tracing::warn!("GITHUB_ALLOWED_USERS is empty or not set: no one can sign in");
    }
    let web = Arc::new(WebConfig {
        github,
        allowed_users: config.github.allowed_users.clone(),
        origin: config.public_origin.clone(),
    });

    let router = routes::router(AppCtx {
        db: pool,
        storage,
        web,
    });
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
    axum::serve(listener, router)
        .await
        .map_err(ServerError::Serve)?;
    Ok(())
}

async fn run(args: Args) -> Result<(), ServerError> {
    match args.command.unwrap_or(Command::Serve) {
        Command::Serve => serve().await,
        Command::CreateKey { name } => cli::create_key(&open_catalog().await?, &name).await,
        Command::ListKeys => cli::list_keys(&open_catalog().await?).await,
        Command::RevokeKey { id } => cli::revoke_key(&open_catalog().await?, id).await,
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
