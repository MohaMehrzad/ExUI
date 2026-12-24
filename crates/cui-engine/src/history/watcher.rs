//! Keeps the index current: FSEvents on Codex rollouts and title changes (debounced 500 ms with a 2 s
//! max-wait so it still fires while a session streams) plus a periodic stat reconcile that also
//! catches dropped events and changes made while the Mac slept.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use notify::{RecursiveMode, Watcher};
use tokio::sync::{broadcast, mpsc};

use super::Indexer;

pub const DEBOUNCE: Duration = Duration::from_millis(500);
pub const MAX_WAIT: Duration = Duration::from_secs(2);
pub const RECONCILE_EVERY: Duration = Duration::from_secs(60);

/// Starts the watcher; changed session ids are published on `changes`.
/// Returns the notify watcher, which must be kept alive.
pub fn spawn(
    indexer: Indexer,
    changes: broadcast::Sender<Vec<String>>,
) -> anyhow::Result<notify::RecommendedWatcher> {
    let (tx, mut rx) = mpsc::unbounded_channel::<PathBuf>();
    let idx = indexer.clone();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(event) = res {
            for path in event.paths {
                if idx.is_transcript(&path)
                    || path.ends_with("session_index.jsonl")
                    || path.ends_with("archived_sessions")
                {
                    let _ = tx.send(path);
                }
            }
        }
    })?;
    let projects = indexer.projects_dir().to_owned();
    std::fs::create_dir_all(&projects)?;
    watcher.watch(&projects, RecursiveMode::Recursive)?;
    if let Some(home) = projects.parent() {
        watcher.watch(home, RecursiveMode::NonRecursive)?;
    }
    let archives = indexer.archives_dir();
    if archives.is_dir() {
        watcher.watch(&archives, RecursiveMode::NonRecursive)?;
    }
    if let Some(extra) = indexer.extra_dir() {
        let _ = std::fs::create_dir_all(extra);
        let _ = watcher.watch(extra, RecursiveMode::Recursive);
    }

    tokio::spawn(async move {
        let mut pending: HashSet<PathBuf> = HashSet::new();
        let mut first_at = tokio::time::Instant::now();
        let mut last_at = first_at;
        let mut reconcile = tokio::time::interval(RECONCILE_EVERY);
        reconcile.tick().await;
        loop {
            // Flush after DEBOUNCE of quiet, but never later than MAX_WAIT after the first change.
            let flush_at = (last_at + DEBOUNCE).min(first_at + MAX_WAIT);
            tokio::select! {
                maybe = rx.recv() => {
                    let Some(path) = maybe else { break };
                    let now = tokio::time::Instant::now();
                    if pending.is_empty() {
                        first_at = now;
                    }
                    last_at = now;
                    pending.insert(path);
                }
                _ = tokio::time::sleep_until(flush_at), if !pending.is_empty() => {
                    flush(&indexer, &mut pending, &changes).await;
                }
                _ = reconcile.tick() => {
                    match indexer.scan().await {
                        Ok(stats) if stats.parsed > 0 || stats.removed > 0 => {
                            let _ = changes.send(Vec::new());
                        }
                        Ok(_) => {}
                        Err(e) => tracing::warn!(error = %e, "index reconcile failed"),
                    }
                }
            }
        }
    });
    Ok(watcher)
}

async fn flush(
    indexer: &Indexer,
    pending: &mut HashSet<PathBuf>,
    changes: &broadcast::Sender<Vec<String>>,
) {
    if pending
        .iter()
        .any(|p| p.ends_with("session_index.jsonl") || p.ends_with("archived_sessions"))
    {
        pending.clear();
        match indexer.scan().await {
            Ok(_) => {
                let _ = changes.send(vec![]);
            }
            Err(e) => tracing::warn!(error=%e,"index refresh failed"),
        }
        return;
    }
    let mut ids = Vec::new();
    for path in pending.drain() {
        match indexer.update(path.clone()).await {
            Ok(Some(id)) => ids.push(id),
            Ok(None) => {}
            Err(e) => tracing::debug!(path = %path.display(), error = %e, "index update failed"),
        }
    }
    if !ids.is_empty() {
        let _ = changes.send(ids);
    }
}
