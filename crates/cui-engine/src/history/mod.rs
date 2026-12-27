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

/// Only legacy protocol wrappers are hidden. Ordinary markup is prompt text.
fn legacy_context(text: &str) -> bool {
    let trimmed = text.trim();
    [
        "system-reminder",
        "local-command-caveat",
        "local-command-stdout",
        "local-command-stderr",
    ]
    .iter()
    .any(|tag| {
        trimmed
            .strip_prefix(&format!("<{tag}>"))
            .and_then(|rest| rest.split_once(&format!("</{tag}>")))
            .is_some_and(|(_, tail)| tail.is_empty())
    })
}

fn legacy_command(text: &str) -> bool {
    let mut rest = text.trim();
    let mut named = false;
    while !rest.is_empty() {
        let Some(tag) = ["command-name", "command-message", "command-args"]
            .into_iter()
            .find(|tag| rest.starts_with(&format!("<{tag}>")))
        else {
            return false;
        };
        let Some((inner, tail)) = rest[tag.len() + 2..].split_once(&format!("</{tag}>")) else {
            return false;
        };
        if tag == "command-name" {
            if named || inner.trim().is_empty() {
                return false;
            }
            named = true;
        }
        rest = tail.trim_start();
    }
    named
}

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
