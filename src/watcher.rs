use crate::server::AppState;
use anyhow::{Context, Result};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// Re-render templates from the current environment and swap them in place.
pub fn reload_templates(state: &AppState) -> bool {
    match crate::templates::load(&state.config.root) {
        Ok(templates) => {
            *state.templates.write().unwrap_or_else(|e| e.into_inner()) = templates;
            state.metrics.record_reload();
            tracing::info!("templates reloaded");
            true
        }
        Err(error) => {
            state.metrics.record_reload_error();
            tracing::error!(error = %error, "template reload failed; keeping previous templates");
            false
        }
    }
}

/// Start watching `root` recursively. On any change, debounce and reload templates.
pub fn spawn(root: &Path, state: Arc<AppState>) -> Result<RecommendedWatcher> {
    let root_buf = root.to_path_buf();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
        if let Ok(event) = result {
            let _ = tx.send(event);
        }
    })
    .context("creating filesystem watcher")?;
    watcher
        .watch(&root_buf, RecursiveMode::Recursive)
        .with_context(|| format!("watching {}", root_buf.display()))?;
    tokio::spawn(async move {
        while rx.recv().await.is_some() {
            tokio::time::sleep(Duration::from_millis(100)).await;
            while rx.try_recv().is_ok() {}
            state.metrics.record_watch_event();
            reload_templates(&state);
        }
    });
    Ok(watcher)
}
