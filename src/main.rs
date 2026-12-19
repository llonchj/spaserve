mod admin;
mod cache;
mod config;
mod metrics;
mod server;
mod telemetry;
mod templates;
mod watcher;

use anyhow::{Context, Result};
use clap::Parser;
use config::{Cli, Config};
use server::AppState;
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::watch;

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let config = Config::from_cli(cli)?;
    let telemetry = telemetry::init(config.log_json)?;
    let metrics = metrics::Metrics::new(telemetry.meter.clone());
    let loaded_templates = templates::load(&config.root).context("loading templates")?;
    // Watch mode reads files from disk so edits are visible immediately; keep
    // the memory cache off there regardless of the flag.
    let cache = if config.memory_cache && !config.watch {
        Some(Arc::new(cache::FileCache::new(
            config.memory_cache_max_bytes,
        )))
    } else {
        None
    };
    let cache_enabled = cache.is_some();
    let state = Arc::new(AppState {
        config: config.clone(),
        templates: RwLock::new(loaded_templates),
        metrics: metrics.clone(),
        cache,
    });

    let app_listener = TcpListener::bind(config.addr)
        .await
        .with_context(|| format!("binding {}", config.addr))?;
    let admin_listener = TcpListener::bind(config.admin_addr)
        .await
        .with_context(|| format!("binding {}", config.admin_addr))?;

    let _watcher = if config.watch {
        Some(watcher::spawn(&config.root, state.clone())?)
    } else {
        None
    };

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let app_shutdown_rx = shutdown_rx.clone();
    let admin_shutdown_rx = shutdown_rx;
    let app = server::router(state.clone());
    let admin = admin::router(state.clone());

    metrics.set_ready(true);
    tracing::info!(
        root = %config.root.display(),
        addr = %config.addr,
        admin_addr = %config.admin_addr,
        watch = config.watch,
        memory_cache = cache_enabled,
        "spaserve listening"
    );

    let app_task = tokio::spawn(async move {
        let shutdown = wait_shutdown(app_shutdown_rx);
        if let Err(error) = axum::serve(app_listener, app)
            .with_graceful_shutdown(shutdown)
            .await
        {
            tracing::error!(error = %error, "application server failed");
        }
    });
    let admin_task = tokio::spawn(async move {
        let shutdown = wait_shutdown(admin_shutdown_rx);
        if let Err(error) = axum::serve(admin_listener, admin)
            .with_graceful_shutdown(shutdown)
            .await
        {
            tracing::error!(error = %error, "admin server failed");
        }
    });

    wait_for_signals(&state).await;

    metrics.set_ready(false);
    let _ = shutdown_tx.send(true);
    let timeout = Duration::from_secs(config.graceful_timeout.max(1));
    if tokio::time::timeout(timeout, async {
        let _ = tokio::join!(app_task, admin_task);
    })
    .await
    .is_err()
    {
        tracing::warn!("graceful shutdown timed out");
    }
    tracing::info!("shutdown complete");
    telemetry.shutdown();
    Ok(())
}

async fn wait_shutdown(mut rx: watch::Receiver<bool>) {
    loop {
        if *rx.borrow() {
            return;
        }
        if rx.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(unix)]
async fn wait_for_signals(state: &Arc<AppState>) {
    use tokio::signal::unix::{signal, SignalKind};
    let mut sighup = match signal(SignalKind::hangup()) {
        Ok(signal) => signal,
        Err(error) => {
            tracing::error!(error = %error, "failed to install SIGHUP handler");
            return;
        }
    };
    let mut sigterm = match signal(SignalKind::terminate()) {
        Ok(signal) => signal,
        Err(error) => {
            tracing::error!(error = %error, "failed to install SIGTERM handler");
            return;
        }
    };
    let mut sigint = match signal(SignalKind::interrupt()) {
        Ok(signal) => signal,
        Err(error) => {
            tracing::error!(error = %error, "failed to install SIGINT handler");
            return;
        }
    };
    loop {
        tokio::select! {
            _ = sighup.recv() => {
                tracing::info!("SIGHUP received: reloading templates");
                watcher::reload_templates(state);
                if let Some(cache) = &state.cache {
                    cache.clear();
                }
            }
            _ = sigterm.recv() => {
                tracing::info!("SIGTERM received: shutting down");
                return;
            }
            _ = sigint.recv() => {
                tracing::info!("SIGINT received: shutting down");
                return;
            }
        }
    }
}

#[cfg(not(unix))]
async fn wait_for_signals(_state: &Arc<AppState>) {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("shutdown signal received");
}
