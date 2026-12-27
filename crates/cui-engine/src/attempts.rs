//! "Try N ways": one prompt, N Codex sessions, each in its own git worktree of your repository,
//! side by side. You keep the one you like: its changes are applied to your working tree as
//! uncommitted changes (nothing is committed for you), and the other attempts are cleaned up.
//!
//! - Worktrees live in the data dir (`worktrees/<group>/<repo>-try-<n>`), on branches
//!   `exui/try-<group>-<n>`, starting from your last commit (uncommitted work isn't copied).
//! - The repository's git hooks never run (`core.hooksPath` off), nor its fsmonitor.
//! - The sessions start in "Accept edits" unless you chose a mode: they edit throwaway copies.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;
use ts_rs::TS;

use crate::claude::{LaunchOptions, SessionManager, StartSpec, Target};
use crate::locks::LockOwner;
use crate::store::{Db, now_ms};
use crate::workspaces::Workspaces;

pub const MIN_ATTEMPTS: usize = 2;
pub const MAX_ATTEMPTS: usize = 4;
/// Most of a diff shown for one attempt (the rest is cut, with a note).
const DIFF_MAX_BYTES: usize = 512 * 1024;
const GIT_TIMEOUT: Duration = Duration::from_secs(60);

/// How each attempt is nudged to differ (the prompt is the same; these lines are appended).
pub const STYLES: [(&str, &str); MAX_ATTEMPTS] = [
    ("Straightforward", ""),
    (
        "Minimal",
        "Prefer the smallest change that solves this; touch as little as possible.",
    ),
    (
        "Thorough",
        "Prefer a robust solution: handle edge cases and add or update tests.",
    ),
    (
        "Different angle",
        "Before you start, consider a different approach than the obvious one, and take it if it's better.",
    ),
];

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FileStat {
    pub path: String,
    #[ts(type = "number")]
    pub added: i64,
    #[ts(type = "number")]
    pub removed: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Attempt {
    pub n: u32,
    pub session_id: String,
    pub style: String,
    pub worktree: String,
    pub branch: String,
    /// What it changed so far, against the starting commit (empty once cleaned up).
    pub files: Vec<FileStat>,
    // Digest of the entire apply patch backing this preview.
    pub revision: Option<String>,
    pub preview_error: Option<String>,
    #[ts(type = "number")]
    pub added: i64,
    #[ts(type = "number")]
    pub removed: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AttemptGroup {
    pub id: String,
    pub repo: String,
    pub prompt: String,
    /// The commit every attempt started from (short).
    pub base: String,
    #[ts(type = "number")]
    pub created_at: i64,
    /// preparing | interrupted | open | kept | discarded
    pub status: String,
    pub kept: Option<u32>,
    pub attempts: Vec<Attempt>,
}

/// What to start.
pub struct StartAttempts {
    /// The folder you asked in (a repository or a folder inside one).
    pub cwd: PathBuf,
    pub text: String,
    pub count: usize,
    pub options: LaunchOptions,
}

#[derive(Clone)]
pub struct Attempts {
    db: Db,
    root: PathBuf,
    sessions: SessionManager,
    workspaces: Workspaces,
}

/// Runs git in `dir` with the repository's hooks and fsmonitor off; stdout, or stderr as the error.
async fn git(dir: &Path, args: &[&str], stdin: Option<Vec<u8>>) -> Result<String> {
    git_with_index(dir, args, stdin, None).await
}

async fn git_with_index(
    dir: &Path,
    args: &[&str],
    stdin: Option<Vec<u8>>,
    index: Option<&Path>,
) -> Result<String> {
    use tokio::io::AsyncWriteExt;
    let mut cmd = tokio::process::Command::new("/usr/bin/git");
    // A parent may be a Git hook or an IDE with its own checkout/index.
    for (name, _) in std::env::vars_os() {
        if name.as_encoded_bytes().starts_with(b"GIT_") {
            cmd.env_remove(name);
        }
    }
    if let Some(index) = index {
        cmd.env("GIT_INDEX_FILE", index);
    }
    cmd.arg("-C")
        .arg(dir)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
        ])
        .args(args)
        .stdin(if stdin.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn().context("git isn't available")?;
    let pipe = child.stdin.take();
    let out = tokio::time::timeout(GIT_TIMEOUT, async move {
        let write = async move {
            if let (Some(input), Some(mut pipe)) = (stdin, pipe) {
                pipe.write_all(&input).await?;
            }
            std::io::Result::Ok(())
        };
        let (result, output) = tokio::join!(write, child.wait_with_output());
        let output = output?;
        if output.status.success() {
            result?;
        }
        std::io::Result::Ok(output)
    })
    .await
    .map_err(|_| anyhow!("git {} took too long", args.first().unwrap_or(&"")))??;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        bail!(
            "{}",
            if err.is_empty() {
                format!("git {} failed", args.join(" "))
            } else {
                err
            }
        );
    }
    String::from_utf8(out.stdout)
        .context("Git returned non-UTF-8 data. Review this worktree manually.")
}

/// `git diff --numstat` lines → per-file stats (binary files count as one changed line each way).
fn parse_numstat(out: &str) -> Vec<FileStat> {
    out.split_terminator('\0')
        .filter_map(|l| {
            let mut parts = l.splitn(3, '\t');
            let (a, r, path) = (parts.next()?, parts.next()?, parts.next()?);
            Some(FileStat {
                path: path.to_owned(),
                added: a.parse().unwrap_or(1),
                removed: r.parse().unwrap_or(1),
            })
        })
        .collect()
}

impl Attempts {
    pub fn new(db: Db, data_dir: &Path, sessions: SessionManager, workspaces: Workspaces) -> Self {
        Self {
            db,
            root: data_dir
                .canonicalize()
                .unwrap_or_else(|_| data_dir.to_owned())
                .join("worktrees"),
            sessions,
            workspaces,
        }
    }

    /// Creates the worktrees and starts one session in each.
    async fn start(&self, engine: &crate::Engine, req: StartAttempts) -> Result<AttemptGroup> {
        if !(MIN_ATTEMPTS..=MAX_ATTEMPTS).contains(&req.count) {
            bail!("Try between {MIN_ATTEMPTS} and {MAX_ATTEMPTS} ways.");
        }
        let top = PathBuf::from(
            git(&req.cwd, &["rev-parse", "--show-toplevel"], None)
                .await
                .map_err(|_| {
                    anyhow!(
                        "Trying several ways needs a git repository, and this folder isn't in one."
                    )
                })?
                .trim_end_matches('\n'),
        );
        let base = git(&top, &["rev-parse", "HEAD"], None)
            .await
            .map_err(|_| {
                anyhow!("The repository has no commits yet; commit once, then try again.")
            })?
            .trim()
            .to_owned();
        // The same subfolder inside each worktree as the folder you asked in.
        let cwd = std::fs::canonicalize(&req.cwd).unwrap_or_else(|_| req.cwd.clone());
        let top_real = std::fs::canonicalize(&top).unwrap_or_else(|_| top.clone());
        let sub = cwd
            .strip_prefix(&top_real)
            .context("The requested folder is outside the Git checkout.")?
            .to_path_buf();
        let id = uuid::Uuid::new_v4().to_string();
        let short = &id[..8];
        let repo_name = top
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "repo".into());
        let dir = self.root.join(&id);
        let mut group = AttemptGroup {
            id: id.clone(),
            repo: top.display().to_string(),
            prompt: req.text.clone(),
            base: base.chars().take(10).collect(),
            created_at: now_ms(),
            status: "preparing".into(),
            kept: None,
            attempts: (1..=req.count)
                .map(|n| Attempt {
                    n: n as u32,
                    session_id: uuid::Uuid::new_v4().to_string(),
                    style: STYLES[n - 1].0.into(),
                    worktree: dir
                        .join(format!("{repo_name}-try-{n}"))
                        .display()
                        .to_string(),
                    branch: format!("exui/try-{short}-{n}"),
                    files: Vec::new(),
                    revision: None,
                    preview_error: None,
                    added: 0,
                    removed: 0,
                })
                .collect(),
        };
        // The complete allocation plan must outlive a crash at any later step.
        let g = group.clone();
        let full_base = base.clone();
        self.db
            .call(move |c| {
                let tx = c.transaction()?;
                tx.execute(
                    "INSERT INTO attempt_groups(id, repo, base, prompt, created_at, status) VALUES (?1, ?2, ?3, ?4, ?5, 'preparing')",
                    params![g.id, g.repo, full_base, g.prompt, g.created_at],
                )?;
                for a in &g.attempts {
                    tx.execute(
                        "INSERT INTO attempts(group_id, n, session_id, style, worktree, branch) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![g.id, a.n, a.session_id, a.style, a.worktree, a.branch],
                    )?;
                }
                tx.commit()
            })
            .await?;
        let mut started = Vec::new();
        let mut submitted = false;
        let result: Result<()> = async {
            std::fs::create_dir_all(&self.root)?;
            std::fs::create_dir(&dir)?;
            // First create and register all actors. No model receives the prompt
            // before the actual (possibly reassigned) native IDs are durable.
            for a in &mut group.attempts {
                git(
                    &top,
                    &[
                        "worktree",
                        "add",
                        "--quiet",
                        "-b",
                        &a.branch,
                        &a.worktree,
                        &base,
                    ],
                    None,
                )
                .await?;
                let session_cwd = Path::new(&a.worktree).join(&sub);
                let real = session_cwd
                    .canonicalize()
                    .context("The requested folder is missing from the committed copy.")?;
                if !real.starts_with(Path::new(&a.worktree).canonicalize()?) {
                    bail!("The attempt's project folder points outside its copy.");
                }
                self.workspaces
                    .update(
                        &session_cwd.display().to_string(),
                        None,
                        Some(true),
                        Some(true),
                    )
                    .await?;
                let mut options = req.options.clone();
                options
                    .permission_mode
                    .get_or_insert_with(|| "acceptEdits".into());
                let live = self
                    .sessions
                    .start(StartSpec {
                        cwd: session_cwd,
                        target: Target::New {
                            session_id: a.session_id.clone(),
                        },
                        options,
                    })
                    .await
                    .map_err(|e| anyhow!("Attempt {} couldn't start: {e}", a.n))?;
                a.session_id = live.id.clone();
                started.push(live);
                let (gid, n, sid) = (id.clone(), a.n, a.session_id.clone());
                let updated = self
                    .db
                    .call(move |c| {
                        c.execute(
                            "UPDATE attempts SET session_id=?3 WHERE group_id=?1 AND n=?2",
                            params![gid, n, sid],
                        )
                    })
                    .await?;
                if updated != 1 {
                    bail!("The attempt reservation was lost.");
                }
            }
            for (index, live) in started.iter().enumerate() {
                let hint = STYLES[index].1;
                let text = if hint.is_empty() {
                    req.text.clone()
                } else {
                    format!("{}\n\n{hint}", req.text)
                };
                let preview = text.chars().take(140).collect();
                live.send(
                    uuid::Uuid::new_v4().to_string(),
                    Value::String(text),
                    None,
                    preview,
                )
                .await
                .with_context(|| {
                    format!("Attempt {} could not receive its first message", index + 1)
                })?;
                submitted = true;
            }
            self.finish_preparation(&id, "open").await
        }
        .await;
        if let Err(e) = result {
            for live in started {
                live.stop().await;
            }
            let cleanup: Result<()> = async {
                if submitted {
                    bail!("A prompt may already have run. All workers were stopped and the copies have been preserved");
                }
                let _guard = engine.reserve_attempts(&group.attempts).await?;
                check_trees(&top, &group.attempts, true).await?;
                for a in &group.attempts {
                    if already_removed(&top, a).await? {
                        continue;
                    }
                    let path = Path::new(&a.worktree);
                    check_worktree(&top, path, &a.branch).await?;
                    if git(path,&["rev-parse","HEAD"],None).await?.trim() != base ||
                       !git(path,&["status","--porcelain","--ignored","--untracked-files=all"],None).await?.is_empty() {
                        bail!("Setup left changes in {}. Review the copy before discarding it",path.display());
                    }
                    self.clear_trust(a).await?;
                    engine.check_attempt_owners(&group.attempts, false).await?;
                    remove_worktree(&top, Path::new(&a.worktree), &a.branch).await?;
                }
                self.finish(&group, None).await
            }
            .await;
            if let Err(cleanup) = cleanup {
                if let Err(err) = self.finish_preparation(&id, "interrupted").await {
                    tracing::error!(%err, %id, "could not mark interrupted attempts");
                }
                bail!(
                    "{e}. Cleanup incomplete in {}: {cleanup}. Inspect this group from Home before retrying.",
                    dir.display()
                );
            }
            return Err(e);
        }
        group.status = "open".into();
        Ok(group)
    }

    async fn finish_preparation(&self, id: &str, status: &'static str) -> Result<()> {
        let id = id.to_owned();
        let updated = self
            .db
            .call(move |c| {
                c.execute(
                    "UPDATE attempt_groups SET status=?2 WHERE id=?1 AND status='preparing'",
                    params![id, status],
                )
            })
            .await?;
        if updated != 1 {
            bail!("Attempt allocation was interrupted.");
        }
        Ok(())
    }

    /// Recovery never replays paid work or deletes copies someone may have edited.
    pub(crate) async fn recover(&self) -> Result<()> {
        self.db
            .call(|c| {
                c.execute(
                    "UPDATE attempt_groups SET status='interrupted' WHERE status='preparing'",
                    [],
                )
            })
            .await?;
        Ok(())
    }

    async fn load(&self, id: &str) -> Result<Option<(AttemptGroup, String)>> {
        let id = id.to_owned();
        self.db
            .call(move |c| {
                let Some((repo, base, prompt, created_at, status, kept)) = c
                    .query_row(
                        "SELECT repo, base, prompt, created_at, status, kept FROM attempt_groups WHERE id = ?1",
                        [&id],
                        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                    )
                    .optional()?
                else {
                    return Ok(None);
                };
                let mut st = c.prepare("SELECT n, session_id, style, worktree, branch FROM attempts WHERE group_id = ?1 ORDER BY n")?;
                let attempts = st
                    .query_map([&id], |r| {
                        Ok(Attempt {
                            n: r.get(0)?,
                            session_id: r.get(1)?,
                            style: r.get(2)?,
                            worktree: r.get(3)?,
                            branch: r.get(4)?,
                            files: Vec::new(),
                    revision: None,
                    preview_error: None,
                            added: 0,
                            removed: 0,
                        })
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let group = AttemptGroup { id, repo, base: base.chars().take(10).collect(), prompt, created_at, status, kept, attempts };
                Ok(Some((group, base)))
            })
            .await
    }

    /// The group with what each attempt changed so far.
    pub async fn get(&self, id: &str) -> Result<Option<AttemptGroup>> {
        let Some((mut group, base)) = self.load(id).await? else {
            return Ok(None);
        };
        if group.status == "open" && group.kept.is_none() {
            for a in &mut group.attempts {
                match preview(Path::new(&a.worktree), &base).await {
                    Ok(Preview {
                        files, revision, ..
                    }) => {
                        a.revision = Some(revision);
                        a.added = files.iter().map(|f| f.added).sum();
                        a.removed = files.iter().map(|f| f.removed).sum();
                        a.files = files;
                    }
                    Err(e) => a.preview_error = Some(e.to_string()),
                }
            }
        }
        Ok(Some(group))
    }

    /// Recent groups, newest first (without diff stats).
    pub async fn list(&self, limit: u32) -> Result<Vec<AttemptGroup>> {
        let ids: Vec<String> = self
            .db
            .call(move |c| {
                let mut st =
                    c.prepare("SELECT id FROM attempt_groups ORDER BY (status='interrupted') DESC, (status IN ('preparing','open')) DESC, created_at DESC LIMIT ?1")?;
                st.query_map([limit], |r| r.get(0))?.collect()
            })
            .await?;
        let mut out = Vec::new();
        for id in ids {
            if let Some((g, _)) = self.load(&id).await? {
                out.push(g);
            }
        }
        Ok(out)
    }

    /// One attempt's changes as a unified diff (cut at `DIFF_MAX_BYTES`).
    pub async fn diff(&self, id: &str, n: u32) -> Result<(String, String)> {
        let (group, base) = self
            .load(id)
            .await?
            .ok_or_else(|| anyhow!("No such attempt."))?;
        let a = group
            .attempts
            .iter()
            .find(|a| a.n == n)
            .ok_or_else(|| anyhow!("No such attempt."))?;
        if group.status != "open" {
            bail!("These attempts were already cleaned up.");
        }
        let Preview {
            patch: mut diff,
            revision,
            ..
        } = preview(Path::new(&a.worktree), &base).await?;
        if diff.len() > DIFF_MAX_BYTES {
            let cut = (0..=DIFF_MAX_BYTES)
                .rev()
                .find(|i| diff.is_char_boundary(*i))
                .unwrap_or(0);
            diff.truncate(cut);
            diff.push_str("\n… (diff cut here; open the attempt's session to see everything)\n");
        }
        Ok((diff, revision))
    }

    async fn mark_kept(&self, id: &str, n: u32, revision: String) -> Result<()> {
        let id = id.to_owned();
        self.db.call(move |c| {
            let tx = c.transaction()?;
            let updated = tx.execute(
                "UPDATE attempt_groups SET kept=?2 WHERE id=?1 AND status='open' AND ((?2=0 AND kept IS NULL) OR (?2>0 AND kept=0))",
                params![id,n],
            )?;
            if updated != 1 { return Err(rusqlite::Error::QueryReturnedNoRows); }
            tx.execute("INSERT OR REPLACE INTO kv(key,value) VALUES(?1,?2)", [format!("attempt:applied:{id}"),revision])?;
            tx.commit()
        }).await
    }

    async fn clear_trust(&self, attempt: &Attempt) -> Result<()> {
        let root = attempt.worktree.clone();
        self.db
            .call(move |c| {
                c.execute(
                    "DELETE FROM workspaces WHERE path=?1 OR substr(path,1,length(?1)+1)=?1 || '/'",
                    [root],
                )
            })
            .await?;
        Ok(())
    }

    async fn finish(&self, group: &AttemptGroup, kept: Option<u32>) -> Result<()> {
        remove_empty_group(&self.root.join(&group.id))?;
        let status = if kept.is_some() { "kept" } else { "discarded" };
        let (id, status) = (group.id.clone(), status.to_owned());
        let roots: Vec<_> = group.attempts.iter().map(|a| a.worktree.clone()).collect();
        let sessions: Vec<String> = group
            .attempts
            .iter()
            .map(|a| a.session_id.clone())
            .collect();
        self.db
            .call(move |c| {
                let tx = c.transaction()?;
                tx.execute(
                    "UPDATE attempt_groups SET status = ?2, kept = ?3 WHERE id = ?1",
                    params![id, status, kept],
                )?;
                tx.execute("DELETE FROM kv WHERE key=?1", [format!("attempt:applied:{id}")])?;
                for path in roots {
                    // Include a trusted subfolder of the disposable worktree, never a sibling.
                    tx.execute("DELETE FROM workspaces WHERE path=?1 OR substr(path,1,length(?1)+1)=?1 || '/'", [path])?;
                }
                // Their folders are gone: out of the sidebar (still readable, and under Archived).
                for s in &sessions {
                    tx.execute(
                        "INSERT INTO session_meta(session_id, archived) VALUES (?1, 1) \
                         ON CONFLICT(session_id) DO UPDATE SET archived = 1",
                        [s],
                    )?;
                }
                tx.commit()
            })
            .await
    }
}

/// Hold the native thread IDs during Git operations and release them even on cancellation.
struct Reservations<'a> {
    engine: &'a crate::Engine,
    ids: Vec<&'a str>,
    owner: LockOwner,
    _folders: crate::locks::FolderGuard,
}

impl Drop for Reservations<'_> {
    fn drop(&mut self) {
        for id in &self.ids {
            self.engine.locks.release(id, &self.owner);
        }
    }
}

fn uses_attempt(attempts: &[Attempt], cwd: &Path) -> bool {
    let cwd = cwd.canonicalize().unwrap_or_else(|_| cwd.to_owned());
    attempts.iter().any(|a| {
        let path = Path::new(&a.worktree);
        cwd.starts_with(path) || path.canonicalize().is_ok_and(|p| cwd.starts_with(p))
    })
}

impl crate::Engine {
    pub async fn start_attempts(&self, req: StartAttempts) -> Result<AttemptGroup> {
        self.attempts.start(self, req).await
    }

    async fn check_attempt_owners(
        &self,
        attempts: &[Attempt],
        allow_attempt_chat: bool,
    ) -> Result<()> {
        let owns = |id: &str| attempts.iter().any(|a| a.session_id == id);
        if self
            .ptys
            .list()
            .iter()
            .any(|pty| pty.exit_code.is_none() && uses_attempt(attempts, Path::new(&pty.cwd)))
            || attempts
                .iter()
                .any(|a| self.ptys.for_session(&a.session_id).is_some())
        {
            bail!("Close the terminal using an attempt before continuing.");
        }
        let writers = crate::history::live::checked_writers(&self.paths.cli_sessions_dir())
            .context("Cannot check active Codex sessions. The attempts are preserved.")?;
        for writer in writers {
            if self.ptys.for_session(&writer.session_id).is_some()
                || self.sessions.get(&writer.session_id).is_some()
            {
                continue;
            }
            if owns(&writer.session_id)
                || writer
                    .cwd
                    .as_deref()
                    .is_some_and(|p| uses_attempt(attempts, Path::new(p)))
            {
                bail!("An attempt is open in another Codex process. Close it first.");
            }
            // One app-server process can own multiple thread workspaces, so its cwd
            // alone is not conclusive. Refresh even when a cached row exists.
            let mut known = writer
                .cwd
                .as_deref()
                .is_some_and(|p| Path::new(p).is_absolute());
            if let Some(row) = self.indexer.get_fresh(&writer.session_id).await? {
                self.indexer.update(row.path).await?;
                if let Some(dir) = self
                    .indexer
                    .get(&writer.session_id)
                    .await?
                    .and_then(|s| s.cwd)
                {
                    if uses_attempt(attempts, Path::new(&dir)) {
                        bail!("An attempt is open in another Codex thread. Close it first.");
                    }
                    known |= Path::new(&dir).is_absolute();
                }
            }
            if !known {
                bail!(
                    "Cannot verify the working folder of an active Codex writer. Close it before removing attempts."
                );
            }
        }
        if self.sessions.live_folders().iter().any(|(id, cwd)| {
            if owns(id) {
                !allow_attempt_chat
            } else {
                uses_attempt(attempts, Path::new(cwd))
            }
        }) {
            bail!("Another chat is using an attempt. Stop it before continuing.");
        }
        Ok(())
    }

    async fn reserve_attempts<'a>(&'a self, attempts: &'a [Attempt]) -> Result<Reservations<'a>> {
        let mut guard = Reservations {
            engine: self,
            ids: Vec::new(),
            _folders: self.locks.removing(
                attempts
                    .iter()
                    .map(|a| {
                        let path = Path::new(&a.worktree);
                        path.canonicalize().unwrap_or_else(|_| path.to_owned())
                    })
                    .collect(),
            )?,
            owner: LockOwner::Pty(format!("attempt-cleanup-{}", uuid::Uuid::new_v4())),
        };
        for a in attempts {
            self.locks
                .acquire(&a.session_id, guard.owner.clone())
                .map_err(|_| {
                    anyhow!("An attempt is in use. Stop the session or close its terminal first.")
                })?;
            guard.ids.push(&a.session_id);
        }
        self.check_attempt_owners(attempts, false).await?;
        Ok(guard)
    }

    pub async fn keep_attempt(&self, id: &str, n: u32, revision: Option<&str>) -> Result<()> {
        self.finish_attempts(id, Some(n), revision).await
    }

    pub async fn discard_attempts(&self, id: &str) -> Result<()> {
        self.finish_attempts(id, None, None).await
    }

    async fn finish_attempts(
        &self,
        id: &str,
        choice: Option<u32>,
        revision: Option<&str>,
    ) -> Result<()> {
        let (group, base) = self
            .attempts
            .load(id)
            .await?
            .ok_or_else(|| anyhow!("No such attempt."))?;
        if group.status == "preparing" {
            bail!("These attempts are still starting. Wait until setup finishes.");
        }
        if group.status == "interrupted" && choice.is_some() {
            bail!("Setup was interrupted. Inspect the copies before discarding this group.");
        }
        if group.status != "open" && group.status != "interrupted" {
            if choice.is_none() {
                return Ok(());
            }
            bail!("These attempts were already cleaned up.");
        }
        let attempts = &group.attempts;
        let repo = Path::new(&group.repo);
        let selected = choice
            .map(|n| {
                attempts
                    .iter()
                    .find(|a| a.n == n)
                    .ok_or_else(|| anyhow!("No such attempt."))
            })
            .transpose()?;
        if group.kept == Some(0) && choice.is_some() {
            bail!(
                "An earlier apply was interrupted. Inspect your working tree before discarding the remaining copies."
            );
        }
        if let Some(n) = group.kept
            && choice.is_some_and(|c| c != n)
        {
            bail!("Attempt {n} was already applied. Retry that attempt to finish cleanup.");
        }
        let cleanup_only = selected.is_none() || group.kept.is_some();
        if !cleanup_only && revision.is_none() {
            bail!("Refresh the attempt preview before keeping it.");
        }
        check_trees(repo, attempts, cleanup_only).await?;
        self.check_attempt_owners(attempts, true).await?;
        // The discard confirmation explicitly promises to stop these chats. Keep
        // must never interrupt work, including a pending approval or queued turn.
        if choice.is_some() {
            let mut idle = Vec::new();
            for live in attempts
                .iter()
                .filter_map(|a| self.sessions.get(&a.session_id))
            {
                let check = live.idle_check(None).context(
                    "Some attempts are still working or need input. Wait until they finish.",
                )?;
                idle.push((live, check));
            }
            for (live, check) in idle {
                if !live.stop_if_idle(check).await {
                    bail!(
                        "An attempt became active again. Wait until it finishes, then review the changes."
                    );
                }
            }
        } else {
            for a in attempts {
                self.sessions.stop(&a.session_id).await;
            }
        }
        let _guard = self.reserve_attempts(attempts).await?;
        // A competing request may have completed while this one waited for a chat.
        let (latest, _) = self
            .attempts
            .load(id)
            .await?
            .ok_or_else(|| anyhow!("No such attempt."))?;
        if latest.status != group.status || latest.kept != group.kept {
            bail!("This attempt changed. Refresh before continuing.");
        }
        let mut kept = group.kept.filter(|&n| n != 0);
        if let Some(a) = selected
            && !cleanup_only
        {
            let snapshot = preview(Path::new(&a.worktree), &base).await?;
            if Some(snapshot.revision.as_str()) != revision {
                bail!("This attempt has changed. Review its latest changes before keeping it.");
            }
            if snapshot.patch.trim().is_empty() {
                bail!("Attempt {} didn't change anything.", a.n);
            }
            snapshot.check_destinations(repo).await?;
            // A delayed cleanup must preserve edits made to any surviving copy.
            let mut revisions = std::collections::BTreeMap::new();
            for copy in attempts {
                let rev = if a.n == copy.n {
                    snapshot.revision.clone()
                } else {
                    preview(Path::new(&copy.worktree), &base).await?.revision
                };
                revisions.insert(copy.n, rev);
            }
            let saved_revisions = serde_json::to_string(&revisions)?;
            let diff = snapshot.patch;
            check_trees(repo, attempts, false).await?;
            self.check_attempt_owners(attempts, false).await?;
            // Three-way application can write conflict markers even on failure. A
            // normal apply checks every hunk and leaves the user's index untouched.
            git(
                repo,
                &["apply", "-p1", "--check", "--whitespace=nowarn", "-"],
                Some(diff.as_bytes().to_vec()),
            )
            .await
            .context("These changes conflict with the working tree. The attempts are preserved.")?;
            // Keep the marker on interruption or ambiguous failure. A retry must
            // never silently apply the same change twice.
            self.check_attempt_owners(attempts, false).await?;
            self.attempts
                .mark_kept(id, 0, saved_revisions.clone())
                .await?;
            git(
                repo,
                &["apply", "-p1", "--whitespace=nowarn", "-"],
                Some(diff.into_bytes()),
            )
            .await
            .context("Applying stopped. Inspect the working tree before removing the attempts.")?;
            kept = Some(a.n);
            self.attempts
                .mark_kept(id, a.n, saved_revisions)
                .await
                .map_err(|e| anyhow!("Changes applied, but could not record the result: {e}"))?;
        }
        let cleanup: Result<()> = async {
            for a in attempts {
                let path = Path::new(&a.worktree);
                if cleanup_only && already_removed(repo, a).await? {
                    continue;
                }
                check_worktree(repo, path, &a.branch).await?;
                if choice.is_some() {
                    let saved = self.app_db.kv_get(&format!("attempt:applied:{id}")).await?
                        .and_then(|s| serde_json::from_str::<std::collections::BTreeMap<u32,String>>(&s).ok());
                    if saved.as_ref().and_then(|r|r.get(&a.n)) != Some(&preview(path, &base).await?.revision) {
                        bail!("Cannot confirm this copy is unchanged. Inspect {} and save any later edits before discarding the remaining copies.",path.display());
                    }
                }
                self.attempts.clear_trust(a).await?;
                self.check_attempt_owners(attempts, false).await?;
                remove_worktree(repo, path, &a.branch).await?;
            }
            self.attempts.finish(&group, kept).await
        }
        .await;
        match (cleanup, kept) {
            (Err(e), Some(n)) => bail!(
                "Attempt {n} is applied. Cleanup incomplete: {e}. Retry the same attempt to finish cleanup."
            ),
            (result, _) => result,
        }
    }
}

async fn already_removed(repo: &Path, a: &Attempt) -> Result<bool> {
    let path = Path::new(&a.worktree);
    if path.try_exists()? || path.is_symlink() {
        return Ok(false);
    }
    let branches = git(repo, &["branch", "--list", &a.branch], None).await?;
    if !branches.is_empty() {
        bail!(
            "{} is missing but branch {} remains. Inspect it in Git before continuing.",
            a.worktree,
            a.branch
        );
    }
    Ok(true)
}

async fn check_trees(repo: &Path, attempts: &[Attempt], cleanup_only: bool) -> Result<()> {
    for a in attempts {
        if cleanup_only && already_removed(repo, a).await? {
            continue;
        }
        check_worktree(repo, Path::new(&a.worktree), &a.branch).await?;
    }
    Ok(())
}

struct Preview {
    files: Vec<FileStat>,
    patch: String,
    revision: String,
}

/// Git can include untracked files via intent-to-add. Both commands operate on
/// a private copy of this linked worktree's index, never on the worker's staging area.
async fn preview(worktree: &Path, base: &str) -> Result<Preview> {
    use sha2::{Digest, Sha256};
    let actual = git(
        worktree,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
        None,
    )
    .await?;
    let dir = tempfile::tempdir()?;
    let index = dir.path().join("index");
    tokio::fs::copy(actual.trim_end_matches('\n'), &index)
        .await
        .context("Cannot copy the worktree index")?;
    git_with_index(
        worktree,
        &["add", "--all", "--intent-to-add", "--", "."],
        None,
        Some(&index),
    )
    .await?;
    // Obtain names, counts and content in a single invocation, including binary changes.
    let raw = git_with_index(
        worktree,
        &[
            "diff",
            "--numstat",
            "-z",
            "--patch",
            "--full-index",
            "--binary",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-renames",
            "--no-relative",
            "--ignore-submodules=none",
            "--submodule=short",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            base,
            "--",
        ],
        None,
        Some(&index),
    )
    .await?;
    let (stats, patch) = if raw.is_empty() {
        ("", "")
    } else {
        raw.split_once("\0\0")
            .context("Cannot verify the Git preview. The attempts are preserved.")?
    };
    // Plain git apply intentionally ignores gitlink updates. Do not report a
    // successful Keep and remove a nested repository that cannot be transferred.
    if patch.lines().any(|line| {
        (line.starts_with("index ")
            || line.starts_with("old mode ")
            || line.starts_with("new mode ")
            || line.starts_with("new file mode ")
            || line.starts_with("deleted file mode "))
            && line.ends_with(" 160000")
    }) {
        bail!("Changes to a nested Git repository need manual review. The attempts are preserved.");
    }
    let files = parse_numstat(stats);
    if !patch.is_empty() && (files.is_empty() || files.len() != stats.split('\0').count()) {
        bail!("Incomplete Git file list. The attempts are preserved.");
    }
    Ok(Preview {
        files,
        patch: patch.to_owned(),
        revision: format!("{:x}", Sha256::digest(patch.as_bytes())),
    })
}

impl Preview {
    async fn check_destinations(&self, repo: &Path) -> Result<()> {
        let raw = git(
            repo,
            &["apply", "--numstat", "-z", "-p1", "-"],
            Some(self.patch.as_bytes().to_vec()),
        )
        .await?;
        let parsed = parse_numstat(&raw);
        let mut destinations: Vec<_> = parsed.iter().map(|f| &f.path).collect();
        let mut expected: Vec<_> = self.files.iter().map(|f| &f.path).collect();
        destinations.sort_unstable();
        expected.sort_unstable();
        if destinations.is_empty()
            || destinations != expected
            || parsed.len() != raw.split_terminator('\0').count()
        {
            bail!(
                "The patch would change different files from the preview. The attempts are preserved."
            );
        }
        Ok(())
    }
}

/// Check Git's registration, including locks on *other* attempts, before touching
/// the original checkout. NULs keep paths and multiline lock reasons unambiguous.
async fn check_worktree(repo: &Path, path: &Path, branch: &str) -> Result<()> {
    let listing = git(repo, &["worktree", "list", "--porcelain", "-z"], None).await?;
    let canonical = path
        .canonicalize()
        .with_context(|| format!("Cannot verify {}", path.display()))?;
    if path.is_symlink() || !path.join(".git").is_file() {
        bail!("{} is no longer an attempt worktree.", path.display());
    }
    let expected_branch = format!("branch refs/heads/{branch}");
    let entry = listing
        .split("\0\0")
        .find(|record| {
            record
                .split('\0')
                .next()
                .and_then(|line| line.strip_prefix("worktree "))
                .is_some_and(|registered| Path::new(registered) == canonical)
        })
        .ok_or_else(|| {
            anyhow!(
                "{} is no longer registered to this repository.",
                path.display()
            )
        })?;
    if entry
        .split('\0')
        .any(|line| line == "locked" || line.starts_with("locked "))
    {
        bail!(
            "{} is locked. Unlock it in Git before continuing.",
            path.display()
        );
    }
    if !entry.split('\0').any(|line| line == expected_branch) {
        bail!(
            "{} is no longer on its original attempt branch.",
            path.display()
        );
    }
    Ok(())
}

async fn remove_worktree(repo: &Path, path: &Path, branch: &str) -> Result<()> {
    // A single --force permits the expected uncommitted edits, but still honors
    // a lock taken after preflight. Never bypass Git or prune unrelated entries.
    git(
        repo,
        &[
            "worktree",
            "remove",
            "--force",
            "--",
            &path.display().to_string(),
        ],
        None,
    )
    .await?;
    git(repo, &["branch", "-D", "--", branch], None).await?;
    Ok(())
}

fn remove_empty_group(dir: &Path) -> Result<()> {
    match std::fs::remove_dir(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => bail!("Could not remove {}: {e}", dir.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numstat_lines_become_file_stats() {
        let stats = parse_numstat("3\t1\tsrc/a.ts\0-\t-\tlogo.png\x000\t5\tdocs/old file.md\0");
        assert_eq!(stats.len(), 3);
        assert_eq!(
            (stats[0].path.as_str(), stats[0].added, stats[0].removed),
            ("src/a.ts", 3, 1)
        );
        assert_eq!(
            (stats[1].added, stats[1].removed),
            (1, 1),
            "binary files count as changed"
        );
        assert_eq!(stats[2].path, "docs/old file.md");
    }

    #[tokio::test]
    async fn locked_sibling_blocks_apply_and_cleanup_retry_preserves_unrelated_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let repo = root.join("app");
        let paths = crate::Paths {
            home: root.clone(),
            data_dir: root.join("data"),
            logs_dir: root.join("logs"),
            claude_dir: root.join("codex"),
            claude_json: root.join("codex/config.toml"),
        };
        std::fs::create_dir_all(paths.projects_dir()).unwrap();
        std::fs::create_dir_all(&repo).unwrap();
        let engine = crate::Engine::start_with(
            paths,
            crate::EngineOptions {
                env_override: Some(crate::env::EnvSnapshot {
                    vars: Default::default(),
                    source: "test".into(),
                    captured_at_ms: 0,
                }),
            },
        )
        .await
        .unwrap();
        git(&repo, &["init", "-q"], None).await.unwrap();
        git(
            &repo,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--allow-empty",
                "-qm",
                "init",
            ],
            None,
        )
        .await
        .unwrap();
        let base = git(&repo, &["rev-parse", "HEAD"], None)
            .await
            .unwrap()
            .trim()
            .to_owned();
        let group = engine.attempts.root.join("test");
        std::fs::create_dir_all(&group).unwrap();
        let app = repo.to_str().unwrap().to_owned();
        engine
            .app_db
            .call(move |c| {
                c.execute(
                    "INSERT INTO attempt_groups VALUES ('test', ?1, ?2, 'test', 0, 'open', NULL)",
                    params![app, base],
                )
            })
            .await
            .unwrap();
        for n in 1..=2 {
            let path = group.join(format!("app-try-{n}")).display().to_string();
            let branch = format!("exui/try-test-{n}");
            git(
                &repo,
                &["worktree", "add", "-q", "-b", &branch, &path],
                None,
            )
            .await
            .unwrap();
            std::fs::write(Path::new(&path).join("sentinel"), format!("attempt {n}")).unwrap();
            engine
                .app_db
                .call(move |c| {
                    c.execute(
                        "INSERT INTO attempts VALUES ('test', ?1, ?2, 'style', ?3, ?4)",
                        params![n, format!("chat{n}"), path, branch],
                    )
                })
                .await
                .unwrap();
        }
        let (_, rev) = engine.attempts.diff("test", 1).await.unwrap();
        let sibling = group.join("app-try-2");
        let second = sibling.to_str().unwrap();
        git(
            &repo,
            &["worktree", "lock", "--reason", "protected\ncopy", second],
            None,
        )
        .await
        .unwrap();
        assert!(
            engine
                .keep_attempt("test", 1, Some(&rev))
                .await
                .unwrap_err()
                .to_string()
                .contains("locked")
        );
        assert!(engine.discard_attempts("test").await.is_err());
        assert!(!repo.join("sentinel").exists());
        assert_eq!(
            std::fs::read_to_string(sibling.join("sentinel")).unwrap(),
            "attempt 2"
        );
        assert!(group.join("app-try-1/sentinel").exists());
        git(&repo, &["worktree", "unlock", second], None)
            .await
            .unwrap();

        let lock_dir = engine.paths.claude_dir.join("thread-writer-locks");
        std::fs::create_dir_all(&lock_dir).unwrap();
        let lock = lock_dir.join(format!("{}.lock", uuid::Uuid::new_v4()));
        // An unreadable lock isn't evidence of an idle process.
        std::fs::create_dir(&lock).unwrap();
        assert!(engine.discard_attempts("test").await.is_err());
        std::fs::remove_dir(&lock).unwrap();
        let subfolder = sibling.join("sub");
        std::fs::create_dir_all(&subfolder).unwrap();
        let mut writer = tokio::process::Command::new("/usr/bin/python3")
            .arg("-c").arg("import fcntl,sys; f=open(sys.argv[1],'w'); fcntl.flock(f,fcntl.LOCK_EX); print('!',flush=True); sys.stdin.read()")
            .arg(&lock).current_dir(&subfolder).env_clear().env("HOME",&root)
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped())
            .kill_on_drop(true).spawn().unwrap();
        use tokio::io::AsyncReadExt;
        assert_eq!(writer.stdout.take().unwrap().read_u8().await.unwrap(), b'!');
        let writers = engine.external_sessions();
        assert_eq!(writers.len(), 1);
        #[cfg(target_os = "macos")]
        assert_eq!(writers[0].cwd.as_deref(), subfolder.to_str());
        assert!(engine.keep_attempt("test", 1, Some(&rev)).await.is_err());
        assert!(engine.discard_attempts("test").await.is_err());
        assert!(sibling.exists() && writer.try_wait().unwrap().is_none());
        drop(writer.stdin.take());
        writer.wait().await.unwrap();

        let owner = LockOwner::Pty("terminal".into());
        engine.locks.acquire("chat2", owner.clone()).unwrap();
        assert!(engine.keep_attempt("test", 1, Some(&rev)).await.is_err());
        assert!(engine.discard_attempts("test").await.is_err());
        assert!(!repo.join("sentinel").exists());
        assert!(engine.locks.owner("chat1").is_none());
        engine.locks.release("chat2", &owner);

        let extra = group.join("user-file");
        std::fs::write(&extra, "keep me").unwrap();
        let err = engine
            .keep_attempt("test", 1, Some(&rev))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("Cleanup incomplete"), "{err}");
        assert_eq!(
            std::fs::read_to_string(repo.join("sentinel")).unwrap(),
            "attempt 1"
        );
        assert_eq!(std::fs::read_to_string(&extra).unwrap(), "keep me");
        assert!(engine.keep_attempt("test", 2, None).await.is_err());
        std::fs::rename(extra, root.join("saved-file")).unwrap();
        std::fs::write(repo.join("sentinel"), "my subsequent edit").unwrap();
        engine.keep_attempt("test", 1, None).await.unwrap();
        assert_eq!(
            std::fs::read_to_string(repo.join("sentinel")).unwrap(),
            "my subsequent edit"
        );
        let result = engine.attempts.get("test").await.unwrap().unwrap();
        assert_eq!(result.status, "kept");
        assert_eq!(result.kept, Some(1));
        engine.shutdown(Duration::ZERO).await;
    }

    #[tokio::test]
    async fn failed_setup_is_rollback_safe_and_interrupted_copies_are_recoverable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let paths = crate::Paths {
            home: root.clone(),
            data_dir: root.join("data"),
            logs_dir: root.join("logs"),
            claude_dir: root.join("codex"),
            claude_json: root.join("codex/config.toml"),
        };
        std::fs::create_dir_all(paths.projects_dir()).unwrap();
        let repo = root.join("project");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q"], None).await.unwrap();
        git(
            &repo,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--allow-empty",
                "-qm",
                "init",
            ],
            None,
        )
        .await
        .unwrap();
        let fixture = root.join("fake-claude");
        std::fs::write(&fixture, "#!/bin/sh\nwhile read -r data; do :; done\n").unwrap();
        std::fs::set_permissions(&fixture, std::fs::Permissions::from_mode(0o700)).unwrap();
        let env = crate::env::EnvSnapshot {
            vars: std::collections::BTreeMap::from([(
                "EXUI_CODEX_BIN".to_string(),
                fixture.display().to_string(),
            )]),
            source: "test".into(),
            captured_at_ms: 0,
        };
        let start = || {
            crate::Engine::start_with(
                paths.clone(),
                crate::EngineOptions {
                    env_override: Some(env.clone()),
                },
            )
        };
        let engine = start().await.unwrap();
        let req = || StartAttempts {
            cwd: repo.clone(),
            text: "test".into(),
            count: 2,
            options: Default::default(),
        };
        for (i, when) in [
            "BEFORE INSERT ON attempt_groups",
            "BEFORE UPDATE OF session_id ON attempts WHEN NEW.n=2",
            "BEFORE UPDATE OF status ON attempt_groups WHEN NEW.status='open'",
        ]
        .into_iter()
        .enumerate()
        {
            engine.app_db.call(move|c| c.execute_batch(&format!(
                "CREATE TRIGGER fail_setup {when} BEGIN SELECT RAISE(ABORT,'simulated failure'); END;"
            ))).await.unwrap();
            let error = engine.start_attempts(req()).await.unwrap_err().to_string();
            assert!(error.contains("simulated failure"), "{error}");
            engine
                .app_db
                .call(|c| c.execute_batch("DROP TRIGGER fail_setup"))
                .await
                .unwrap();
            assert!(engine.sessions.live_folders().is_empty());
            let groups = engine.attempts.list(20).await.unwrap();
            if i == 0 {
                assert!(groups.is_empty());
            }
            if i < 2 {
                assert!(
                    git(&repo, &["branch", "--list", "exui/*"], None)
                        .await
                        .unwrap()
                        .is_empty()
                );
            } else {
                assert!(error.contains("may already have run"));
                assert_eq!(groups[0].status, "interrupted");
                assert!(
                    groups[0]
                        .attempts
                        .iter()
                        .all(|a| Path::new(&a.worktree).is_dir())
                );
            }
        }
        // Simulate loss of the launcher before it marked the interrupted group.
        let interrupted = engine.attempts.list(1).await.unwrap().remove(0);
        let copy = Path::new(&interrupted.attempts[0].worktree);
        std::fs::write(copy.join("edit"), "still here").unwrap();
        engine
            .app_db
            .call(|c| {
                c.execute(
                    "UPDATE attempt_groups SET status='preparing' WHERE status='interrupted'",
                    [],
                )
            })
            .await
            .unwrap();
        engine.shutdown(Duration::ZERO).await;
        drop(engine);
        let restarted = start().await.unwrap();
        assert!(restarted.sessions.live_folders().is_empty());
        assert_eq!(
            restarted.attempts.list(1).await.unwrap()[0].status,
            "interrupted"
        );
        assert_eq!(
            std::fs::read_to_string(copy.join("edit")).unwrap(),
            "still here"
        );
        assert!(
            restarted
                .keep_attempt(&interrupted.id, 1, None)
                .await
                .is_err()
        );
        restarted.discard_attempts(&interrupted.id).await.unwrap();
        assert!(!copy.exists());
        assert!(
            !restarted
                .workspaces
                .is_trusted(copy.to_str().unwrap())
                .await
                .unwrap()
        );
        restarted.shutdown(Duration::ZERO).await;
    }

    /// The git side end to end: worktrees from HEAD, changes seen (new files too), the kept one
    /// applied to the working tree uncommitted, everything cleaned up.
    #[tokio::test]
    async fn worktrees_diff_and_apply() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("app");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q"], None).await.unwrap();
        std::fs::write(repo.join("a.txt"), "one\n").unwrap();
        git(&repo, &["add", "--", "a.txt"], None).await.unwrap();
        git(
            &repo,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                "init",
            ],
            None,
        )
        .await
        .unwrap();
        let base = git(&repo, &["rev-parse", "HEAD"], None)
            .await
            .unwrap()
            .trim()
            .to_owned();

        let wt = dir.path().join("wt");
        git(
            &repo,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "exui/try-test-1",
                &wt.display().to_string(),
                &base,
            ],
            None,
        )
        .await
        .unwrap();
        std::fs::write(wt.join("a.txt"), "one\ntwo\n").unwrap();
        std::fs::write(wt.join("new.txt"), "fresh\n").unwrap();

        let index = git(
            &wt,
            &["rev-parse", "--path-format=absolute", "--git-path", "index"],
            None,
        )
        .await
        .unwrap();
        let before = std::fs::read(index.trim_end()).unwrap();
        let (first, second) = tokio::join!(preview(&wt, &base), preview(&wt, &base));
        let view = first.unwrap();
        assert_eq!(second.unwrap().revision, view.revision);
        assert_eq!(std::fs::read(index.trim_end()).unwrap(), before);
        assert_eq!(
            git(&wt, &["ls-files", "--", "new.txt"], None)
                .await
                .unwrap(),
            ""
        );
        view.check_destinations(&repo).await.unwrap();
        let files = view.files;
        let mut paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        paths.sort_unstable();
        assert_eq!(paths, vec!["a.txt", "new.txt"]);

        let p = view.patch;
        std::fs::write(repo.join("a.txt"), "local changes\n").unwrap();
        assert!(
            git(
                &repo,
                &["apply", "--check", "-"],
                Some(p.as_bytes().to_vec())
            )
            .await
            .is_err()
        );
        assert!(!repo.join("new.txt").exists());
        assert_eq!(
            std::fs::read_to_string(repo.join("a.txt")).unwrap(),
            "local changes\n"
        );
        std::fs::write(repo.join("a.txt"), "one\n").unwrap();
        git(&repo, &["apply", "-"], Some(p.into_bytes()))
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(repo.join("a.txt")).unwrap(),
            "one\ntwo\n"
        );
        assert_eq!(
            std::fs::read_to_string(repo.join("new.txt")).unwrap(),
            "fresh\n"
        );
        // Applied, not committed.
        assert_eq!(
            git(&repo, &["rev-parse", "HEAD"], None)
                .await
                .unwrap()
                .trim(),
            base
        );

        git(
            &wt,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qam",
                "tracked only",
            ],
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            git(&wt, &["ls-tree", "--name-only", "HEAD"], None)
                .await
                .unwrap(),
            "a.txt\n"
        );
        git(&repo, &["worktree", "lock", wt.to_str().unwrap()], None)
            .await
            .unwrap();
        std::fs::write(wt.join("sentinel"), "protected").unwrap();
        assert!(
            check_worktree(&repo, &wt, "exui/try-test-1")
                .await
                .unwrap_err()
                .to_string()
                .contains("locked")
        );
        assert!(
            remove_worktree(&repo, &wt, "exui/try-test-1")
                .await
                .is_err()
        );
        assert_eq!(
            std::fs::read_to_string(wt.join("sentinel")).unwrap(),
            "protected"
        );
        git(&repo, &["worktree", "unlock", wt.to_str().unwrap()], None)
            .await
            .unwrap();
        check_worktree(&repo, &wt, "exui/try-test-1").await.unwrap();
        remove_worktree(&repo, &wt, "exui/try-test-1")
            .await
            .unwrap();
        assert!(!wt.exists());
        let branches = git(&repo, &["branch", "--list", "exui/*"], None)
            .await
            .unwrap();
        assert!(branches.trim().is_empty(), "{branches}");
    }
}
