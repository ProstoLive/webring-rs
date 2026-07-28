mod config;
mod error;
mod health;
mod member;
mod ring;
mod routes;
mod state;
mod sync;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use arc_swap::ArcSwap;
use clap::Parser;
use tokio::net::TcpListener;

use crate::config::ServerConfig;
use crate::state::AppState;

#[derive(Parser)]
#[command(name = "webring-rs", about = "Self-hosted webring server")]
struct Cli {
    /// Path to the server's TOML config file. Individual values can also be
    /// overridden via WEBRING_* environment variables.
    #[arg(long, env = "WEBRING_CONFIG")]
    config: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let cli = Cli::parse();
    // If no path was given explicitly (--config / WEBRING_CONFIG), fall back
    // to ./config.toml when it exists, so a plain `cargo run` picks up the
    // conventional file next to the crate without extra flags.
    let config_path = cli.config.or_else(|| {
        let default = PathBuf::from("config.toml");
        default.exists().then_some(default)
    });
    let config = Arc::new(ServerConfig::load(config_path.as_deref())?);

    tracing::info!(
        ring_name = %config.ring_name,
        repo = %config.members_repo_url,
        "starting webring-rs"
    );

    // Block startup on the first sync: serving a permanently-empty ring
    // silently is a worse failure mode than a visible crash-loop in
    // orchestrator logs when the members repo can't be reached at all.
    let initial_members = sync::sync_once(&config)
        .await
        .map_err(|e| anyhow::anyhow!("initial members repo sync failed: {e}"))?;
    tracing::info!(count = initial_members.len(), "initial members repo sync complete");

    let members = Arc::new(ArcSwap::from_pointee(initial_members));
    let health = Arc::new(RwLock::new(HashMap::new()));
    let http_client = reqwest::Client::builder().user_agent("webring-rs").build()?;

    let state = AppState {
        config: config.clone(),
        members: members.clone(),
        health: health.clone(),
    };

    tokio::spawn(sync::sync_task(config.clone(), members.clone()));
    tokio::spawn(health::health_task(config.clone(), members, health, http_client));

    let router = routes::build_router(state);
    let listener = TcpListener::bind(config.listen_addr).await?;
    tracing::info!(addr = %config.listen_addr, "listening");

    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c().await.expect("failed to install ctrl_c handler");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install SIGTERM handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutdown signal received");
}
