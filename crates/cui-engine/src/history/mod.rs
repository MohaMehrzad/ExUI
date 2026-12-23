//! Read-only access to Codex rollouts and a separate, rebuildable ExUI search index.

pub(crate) mod codex;
pub mod export;
pub mod indexer;
pub mod live;
pub mod transcript;
pub mod watcher;

pub use indexer::{Indexer, SessionSummary};
pub use live::ExternalSession;
pub use transcript::TranscriptPage;

/// Leave rollout moves and state database updates to the native app-server. Never
/// rewrite the CLI's files or retry a potentially successful mutation.
pub async fn set_archived(
    indexer: &Indexer,
    probes: &crate::control::probe::ProbeManager,
    session_id: &str,
    archived: bool,
) -> anyhow::Result<()> {
    let current = indexer
        .get_fresh(session_id)
        .await?
        .filter(|s| s.is_codex())
        .ok_or_else(|| anyhow::anyhow!("No such Codex thread."))?;
    if current.is_archived() == archived {
        return Ok(());
    }
    let method = if archived {
        "thread/archive"
    } else {
        "thread/unarchive"
    };
    probes
        .rpc(
            probes.neutral_cwd(),
            method,
            serde_json::json!({"threadId":session_id}),
            None,
        )
        .await?;
    indexer.update(current.path).await?;
    anyhow::ensure!(
        indexer
            .get_fresh(session_id)
            .await?
            .is_some_and(|s| s.is_archived() == archived),
        "Codex accepted the change but the moved thread isn't indexed yet. Refresh the session list."
    );
    Ok(())
}

#[cfg(test)]
mod tests;
