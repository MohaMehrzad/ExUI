//! Native thread/revert only removes conversation history. Keep ExUI's per-turn
//! workspace patches separately, and apply their inverse only after a clean check.
use crate::store::Db;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::{Component, Path},
    process::Stdio,
    time::Duration,
};
use tokio::io::AsyncWriteExt;

// Distinguish an untrustworthy diff from a valid no-change turn. An older
// anchor must never reverse only the known portion of an incomplete range.
const UNAVAILABLE: &str = "exui-incomplete-checkpoint";

/// One evolving checkpoint per ACP turn. Snapshots share their changes until
/// the writer finishes, so a long turn does not retain copies of earlier diffs.
#[derive(Clone, Debug, Default)]
pub(crate) struct WorkspaceEdits {
    items: std::sync::Arc<Vec<Value>>,
    patch: std::sync::Arc<String>,
    pub blocked: bool,
}

impl WorkspaceEdits {
    pub fn push(&mut self, item: Value, diff: &str) {
        self.blocked |= diff.is_empty();
        std::sync::Arc::make_mut(&mut self.patch).push_str(diff);
        std::sync::Arc::make_mut(&mut self.items).push(item);
    }

    pub fn patch(&self) -> Option<&str> {
        (!self.blocked && !self.patch.is_empty()).then_some(self.patch.as_str())
    }

    /// Update in place so the first completed edit fixes the chronological
    /// position. A repeated save cannot duplicate an edit or reopen a gap.
    pub async fn save(&self, db: &Db, session: &str, turn: &str) -> Result<()> {
        let session = session.to_owned();
        let turn = turn.to_owned();
        let state = self.clone();
        db.call(move |c| {
            let tx = c.transaction()?;
            let patch = if state.blocked { UNAVAILABLE } else { state.patch.as_str() };
            tx.execute(
                "INSERT INTO checkpoints(session_id,turn_id,patch) VALUES(?1,?2,?3)
                 ON CONFLICT(session_id,turn_id) DO UPDATE SET patch=excluded.patch
                 WHERE checkpoints.patch<>?4 AND checkpoints.patch<>excluded.patch",
                rusqlite::params![session, turn, patch, UNAVAILABLE],
            )?;
            if !state.items.is_empty() {
                let value = serde_json::to_string(state.items.as_ref())
                    .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
                tx.execute(
                    "INSERT INTO kv(key,value) VALUES(?1,?2)
                     ON CONFLICT(key) DO UPDATE SET value=excluded.value WHERE kv.value<>excluded.value",
                    rusqlite::params![format!("team:edits:{session}:{turn}"), value],
                )?;
            }
            tx.commit()
        }).await
    }
}

pub async fn record(db: &Db, session: &str, turn: &str, diff: Option<String>) -> Result<()> {
    let session = session.to_owned();
    let turn = turn.to_owned();
    db.call(move |c| {
        c.execute(
            "INSERT OR IGNORE INTO checkpoints(session_id,turn_id,patch) VALUES(?1,?2,?3)",
            rusqlite::params![session, turn, diff.unwrap_or_default()],
        )
    })
    .await?;
    Ok(())
}

fn workspace_name(cwd: &Path, raw: &str) -> Result<String> {
    ensure!(
        raw.trim_end() == raw && !raw.contains(['\\', '\t', '\r', '\n', '\0']),
        "Ambiguous checkpoint filename. Review this change manually."
    );
    let path = Path::new(raw);
    let rel = if path.is_absolute() {
        path.strip_prefix(cwd)
            .context("A change is outside this workspace")?
    } else {
        path
    };
    let mut dest = cwd.to_path_buf();
    for part in rel.components() {
        ensure!(
            matches!(part,Component::Normal(s) if !s.eq_ignore_ascii_case(".git")),
            "Invalid checkpoint path"
        );
        dest.push(part.as_os_str());
        ensure!(!dest.is_symlink(), "Cannot rewind across a symbolic link");
    }
    ensure!(!rel.as_os_str().is_empty(), "Missing patch filename");
    Ok(rel.display().to_string())
}

fn normalize(cwd: &Path, patch: &str, files: &mut BTreeSet<String>) -> Result<String> {
    let mut out = String::new();
    let mut in_hunk = false;
    let mut header = None;
    let mut mode_path = None;
    let mut needs_hunk = false;
    let mut file_start = Some(0);
    for line in patch.split_inclusive('\n') {
        let content = line.strip_suffix('\n').unwrap_or(line);
        if let Some(paths) = content.strip_prefix("diff --git ") {
            ensure!(!needs_hunk, "Incomplete checkpoint");
            in_hunk = false;
            header = Some(paths);
            file_start = Some(out.len());
            mode_path = None;
            continue;
        }
        if line.starts_with("@@ ") {
            needs_hunk = false;
            in_hunk = true;
        }
        if !in_hunk {
            if let Some(mode) = content
                .strip_prefix("new file mode ")
                .or_else(|| content.strip_prefix("deleted file mode "))
            {
                // Empty files have no hunks. Dropping their mode record lets Git
                // silently skip those files when another file does have a hunk.
                // Rebuild the header only for one validated, unambiguous name.
                ensure!(
                    matches!(mode, "100644" | "100755") && !needs_hunk,
                    "Unsupported file mode"
                );
                let paths = header
                    .take()
                    .and_then(|s| s.strip_prefix("a/"))
                    .context("Missing file header")?;
                let raw = paths
                    .match_indices(" b/")
                    .find_map(|(i, _)| {
                        let src = &paths[..i];
                        (src == &paths[i + 3..]).then_some(src)
                    })
                    .context("Cannot rewind a renamed file")?;
                let name = workspace_name(cwd, raw)?;
                out.push_str(&format!("diff --git a/{name} b/{name}\n{content}\n"));
                files.insert(name.clone());
                file_start = None;
                mode_path = Some(name);
                continue;
            }
            if let Some((prefix, raw)) = content
                .strip_prefix("--- ")
                .map(|p| ("--- a/", p))
                .or_else(|| content.strip_prefix("+++ ").map(|p| ("+++ b/", p)))
            {
                needs_hunk = mode_path.is_none();
                if raw == "/dev/null" {
                    out.push_str(line);
                    continue;
                }
                let path = raw
                    .strip_prefix("a/")
                    .or_else(|| raw.strip_prefix("b/"))
                    .unwrap_or(raw);
                let name = workspace_name(cwd, path)?;
                ensure!(
                    mode_path.as_ref().is_none_or(|p| p == &name),
                    "Inconsistent file header"
                );
                if let Some(start) = file_start.take() {
                    out.insert_str(start, &format!("diff --git a/{name} b/{name}\n"));
                }
                out.push_str(&format!("{prefix}{name}\n"));
                files.insert(name);
                continue;
            }
            ensure!(
                line.starts_with("index ") || line.trim().is_empty(),
                "This change requires manual review"
            );
            continue;
        }
        out.push_str(line);
    }
    ensure!(!needs_hunk, "Incomplete checkpoint");
    Ok(out)
}

async fn run(cwd: &Path, patch: &str, check: bool) -> Result<()> {
    let mut cmd = tokio::process::Command::new("/usr/bin/git");
    cmd.args([
        "-c",
        "core.fsmonitor=false",
        "apply",
        "--reverse",
        "--whitespace=nowarn",
    ]);
    if check {
        cmd.arg("--check");
    }
    let mut child = cmd
        .current_dir(cwd)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CEILING_DIRECTORIES", cwd.parent().unwrap_or(cwd))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut input = child.stdin.take().context("Git input missing")?;
    let status = tokio::time::timeout(Duration::from_secs(10), async move {
        input.write_all(patch.as_bytes()).await?;
        drop(input);
        child.wait().await
    })
    .await??;
    ensure!(
        status.success(),
        "The files changed or the patch is unsupported. Review the diff before restoring."
    );
    Ok(())
}

pub async fn apply(
    db: &Db,
    session: &str,
    cwd: &Path,
    turn: &str,
    dry: bool,
    preview: &str,
) -> Result<Value> {
    let sid = session.to_owned();
    let anchor = turn.to_owned();
    let patches=db.call(move|c|{
        let mut q=c.prepare("SELECT patch FROM checkpoints WHERE session_id=?1 AND rowid >= (SELECT rowid FROM checkpoints WHERE session_id=?1 AND turn_id=?2) ORDER BY rowid")?;
        q.query_map([sid,anchor],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()
    }).await?;
    ensure!(
        !patches.is_empty(),
        "No ExUI checkpoint exists for this turn"
    );
    ensure!(
        !patches.iter().any(|patch| patch == UNAVAILABLE),
        "A file checkpoint is incomplete. Review these changes manually or choose a later turn."
    );
    use sha2::{Digest, Sha256};
    let token = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(session, turn, &patches))?)
    );
    ensure!(
        dry || token == preview,
        "The checkpoint changed. Preview it again before restoring."
    );
    let mut files = BTreeSet::new();
    let mut patch = String::new();
    for p in patches {
        patch.push_str(&normalize(cwd, &p, &mut files)?);
    }
    ensure!(!files.is_empty(), "No recorded file changes to restore");
    let insertions = patch
        .lines()
        .filter(|l| l.starts_with('-') && !l.starts_with("--- "))
        .count();
    let deletions = patch
        .lines()
        .filter(|l| l.starts_with('+') && !l.starts_with("+++ "))
        .count();
    run(cwd, &patch, true).await?;
    if !dry {
        run(cwd, &patch, false).await?;
        let sid = session.to_owned();
        let anchor = turn.to_owned();
        db.call(move|c|c.execute("DELETE FROM checkpoints WHERE session_id=?1 AND rowid >= (SELECT rowid FROM checkpoints WHERE session_id=?1 AND turn_id=?2)",[sid,anchor])).await?;
    }
    Ok(
        json!({"canRewind":true,"previewToken":token,"filesChanged":files,"insertions":insertions,"deletions":deletions}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn progressive_conflict_invalidates_its_preview_and_earlier_anchors() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_app(&dir.path().join("app.db")).unwrap();
        let patch =
            "diff --git a/note b/note\n--- a/note\n+++ b/note\n@@ -1 +1 @@\n-first\n+second\n";
        std::fs::write(dir.path().join("note"), "second\n").unwrap();
        record(&db, "s", "u1", None).await.unwrap();
        let mut progress = WorkspaceEdits::default();
        progress.push(json!({"id":"edit"}), patch);
        progress.save(&db, "s", "u2").await.unwrap();
        let token = apply(&db, "s", dir.path(), "u1", true, "").await.unwrap();
        let early = progress.clone();
        progress.blocked = true;
        progress.save(&db, "s", "u2").await.unwrap();
        early.save(&db, "s", "u2").await.unwrap();
        assert!(
            apply(
                &db,
                "s",
                dir.path(),
                "u1",
                false,
                token["previewToken"].as_str().unwrap()
            )
            .await
            .is_err()
        );
        for anchor in ["u1", "u2"] {
            assert!(
                apply(&db, "s", dir.path(), anchor, true, "")
                    .await
                    .unwrap_err()
                    .to_string()
                    .contains("incomplete")
            );
        }
        assert_eq!(
            std::fs::read_to_string(dir.path().join("note")).unwrap(),
            "second\n"
        );
    }

    #[tokio::test]
    async fn reverses_sequential_edits_to_the_same_file() {
        let d = tempfile::tempdir().unwrap();
        let db = Db::open_app(&d.path().join("private.db")).unwrap();
        let file = d.path().join("note");
        for (a, b) in [("first", "second"), ("second", "third")] {
            let patch = format!(
                "diff --git a/note b/note\n--- a/note\n+++ b/note\n@@ -1 +1 @@\n-{a}\n+{b}\n"
            );
            record(&db, "s", a, Some(patch)).await.unwrap();
        }
        std::fs::write(&file, "third\n").unwrap();
        let preview = apply(&db, "s", d.path(), "first", true, "").await.unwrap();
        apply(
            &db,
            "s",
            d.path(),
            "first",
            false,
            preview["previewToken"].as_str().unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "first\n");
    }
    #[tokio::test]
    async fn protects_newer_edits_then_restores() {
        let d = tempfile::tempdir().unwrap();
        let db = Db::open_app(&d.path().join("private.db")).unwrap();
        let file = d.path().join("note");
        let patch =
            "diff --git a/note b/note\n--- a/note\n+++ b/note\n@@ -1 +1 @@\n-before\n+after\n";
        record(&db, "s", "t", Some(patch.into())).await.unwrap();
        std::fs::write(&file, "after\n").unwrap();
        let preview = apply(&db, "s", d.path(), "t", true, "").await.unwrap();
        assert_eq!(preview["filesChanged"], json!(["note"]));
        let token = preview["previewToken"].as_str().unwrap();
        assert!(
            apply(&db, "s", d.path(), "t", false, "wrong")
                .await
                .is_err()
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "after\n");
        std::fs::write(&file, "other\n").unwrap();
        assert!(apply(&db, "s", d.path(), "t", false, token).await.is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "other\n");
        std::fs::write(&file, "after\n").unwrap();
        apply(&db, "s", d.path(), "t", false, token).await.unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "before\n");
        assert!(normalize(d.path(), "--- a/../bad\n", &mut BTreeSet::new()).is_err());
        assert!(normalize(d.path(), "--- a/name \n", &mut BTreeSet::new()).is_err());
    }
}
