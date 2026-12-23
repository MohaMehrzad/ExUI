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

fn normalize(cwd: &Path, patch: &str, files: &mut BTreeSet<String>) -> Result<String> {
    let mut out = String::new();
    let mut in_hunk = false;
    for line in patch.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            in_hunk = false;
            continue;
        }
        if line.starts_with("@@ ") {
            in_hunk = true;
        }
        if !in_hunk {
            if let Some((prefix, rest)) = line
                .strip_prefix("--- ")
                .map(|p| ("--- a/", p))
                .or_else(|| line.strip_prefix("+++ ").map(|p| ("+++ b/", p)))
            {
                let path = rest.trim_end();
                if path == "/dev/null" {
                    out.push_str(line);
                    continue;
                }
                let path = Path::new(
                    path.strip_prefix("a/")
                        .or_else(|| path.strip_prefix("b/"))
                        .unwrap_or(path),
                );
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
                let name = rel.display().to_string();
                out.push_str(&format!("{prefix}{name}\n"));
                files.insert(name);
                continue;
            }
            ensure!(
                line.starts_with("index ")
                    || line.starts_with("new file mode 100")
                    || line.starts_with("deleted file mode 100")
                    || line.trim().is_empty(),
                "This change requires manual review"
            );
            continue;
        }
        out.push_str(line);
    }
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
    }
}
