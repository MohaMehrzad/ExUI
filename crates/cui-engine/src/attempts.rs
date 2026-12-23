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

use crate::claude::{LaunchOptions, RunState, SessionManager, StartSpec, Target};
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
    /// open | kept | discarded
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
    use tokio::io::AsyncWriteExt;
    let mut cmd = tokio::process::Command::new("git");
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
    if let (Some(input), Some(mut pipe)) = (stdin, child.stdin.take()) {
        pipe.write_all(&input).await?;
        drop(pipe);
    }
    let out = tokio::time::timeout(GIT_TIMEOUT, child.wait_with_output())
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
    out.lines()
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
            root: data_dir.join("worktrees"),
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
                .trim(),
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
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let id = uuid::Uuid::new_v4().to_string();
        let short = &id[..8];
        let repo_name = top
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "repo".into());
        let dir = self.root.join(&id);
        std::fs::create_dir_all(&dir)?;

        let mut made: Vec<Attempt> = Vec::new();
        let mut started: Vec<String> = Vec::new();
        let result: Result<()> = async {
            for n in 1..=req.count {
                let path = dir.join(format!("{repo_name}-try-{n}"));
                let branch = format!("exui/try-{short}-{n}");
                git(
                    &top,
                    &[
                        "worktree",
                        "add",
                        "--quiet",
                        "-b",
                        &branch,
                        &path.display().to_string(),
                        &base,
                    ],
                    None,
                )
                .await?;
                let session_id = uuid::Uuid::new_v4().to_string();
                let (style, hint) = STYLES[n - 1];
                made.push(Attempt {
                    n: n as u32,
                    session_id: session_id.clone(),
                    style: style.into(),
                    worktree: path.display().to_string(),
                    branch,
                    files: Vec::new(),
                    added: 0,
                    removed: 0,
                });
                let session_cwd = path.join(&sub);
                let session_str = session_cwd.display().to_string();
                // The same repository you trusted: its copies are trusted too.
                self.workspaces
                    .update(&session_str, None, Some(true), Some(true))
                    .await?;
                let text = if hint.is_empty() {
                    req.text.clone()
                } else {
                    format!("{}\n\n{hint}", req.text)
                };
                let mut options = req.options.clone();
                options
                    .permission_mode
                    .get_or_insert_with(|| "acceptEdits".into());
                let preview: String = text.chars().take(140).collect();
                let (live, _) = self
                    .sessions
                    .start_with_message(
                        StartSpec {
                            cwd: session_cwd,
                            target: Target::New {
                                session_id: session_id.clone(),
                            },
                            options,
                        },
                        Value::String(text),
                        preview,
                    )
                    .await
                    .map_err(|e| anyhow!("Attempt {n} couldn't start: {e}"))?;
                let session_id = live.id.clone();
                made[n - 1].session_id = session_id.clone();
                started.push(session_id);
            }
            Ok(())
        }
        .await;
        if let Err(e) = result {
            for s in &started {
                self.sessions.stop(s).await;
            }
            let cleanup: Result<()> = async {
                let _guard = engine.reserve_attempts(&made)?;
                check_trees(&top, &made, false).await?;
                for attempt in &made {
                    engine.check_attempt_owners(&made, false)?;
                    remove_worktree(&top, Path::new(&attempt.worktree), &attempt.branch).await?;
                }
                remove_empty_group(&dir)
            }
            .await;
            if let Err(cleanup) = cleanup {
                bail!("{e}. Cleanup incomplete in {}: {cleanup}", dir.display());
            }
            return Err(e);
        }

        let group = AttemptGroup {
            id: id.clone(),
            repo: top.display().to_string(),
            prompt: req.text.clone(),
            base: base.chars().take(10).collect(),
            created_at: now_ms(),
            status: "open".into(),
            kept: None,
            attempts: made,
        };
        let g = group.clone();
        let full_base = base.clone();
        self.db
            .call(move |c| {
                let tx = c.transaction()?;
                tx.execute(
                    "INSERT INTO attempt_groups(id, repo, base, prompt, created_at, status) VALUES (?1, ?2, ?3, ?4, ?5, 'open')",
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
        Ok(group)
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
        if group.status == "open" {
            for a in &mut group.attempts {
                if let Ok(files) = changes(Path::new(&a.worktree), &base).await {
                    a.added = files.iter().map(|f| f.added).sum();
                    a.removed = files.iter().map(|f| f.removed).sum();
                    a.files = files;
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
                    c.prepare("SELECT id FROM attempt_groups ORDER BY created_at DESC LIMIT ?1")?;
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
    pub async fn diff(&self, id: &str, n: u32) -> Result<String> {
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
        let mut diff = patch(Path::new(&a.worktree), &base, false).await?;
        if diff.len() > DIFF_MAX_BYTES {
            let cut = (0..=DIFF_MAX_BYTES)
                .rev()
                .find(|i| diff.is_char_boundary(*i))
                .unwrap_or(0);
            diff.truncate(cut);
            diff.push_str("\n… (diff cut here; open the attempt's session to see everything)\n");
        }
        Ok(diff)
    }

    async fn mark_kept(&self, id: &str, n: Option<u32>) -> Result<()> {
        let id = id.to_owned();
        self.db
            .call(move |c| {
                let updated = c.execute(
                    "UPDATE attempt_groups SET kept = ?2 WHERE id = ?1 AND status = 'open'",
                    params![id, n],
                )?;
                if updated != 1 {
                    return Err(rusqlite::Error::QueryReturnedNoRows);
                }
                Ok(())
            })
            .await
    }

    async fn finish(&self, group: &AttemptGroup, kept: Option<u32>) -> Result<()> {
        remove_empty_group(&self.root.join(&group.id))?;
        let status = if kept.is_some() { "kept" } else { "discarded" };
        let (id, status) = (group.id.clone(), status.to_owned());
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

    fn check_attempt_owners(&self, attempts: &[Attempt], allow_attempt_chat: bool) -> Result<()> {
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
        if self.external_sessions().iter().any(|e| {
            owns(&e.session_id)
                || e.cwd
                    .as_deref()
                    .is_some_and(|cwd| uses_attempt(attempts, Path::new(cwd)))
        }) {
            bail!("An attempt is open in another Codex process. Close it first.");
        }
        if self.sessions.statuses().iter().any(|s| {
            s.state != RunState::Exited
                && if owns(&s.session_id) {
                    !allow_attempt_chat
                } else {
                    uses_attempt(attempts, Path::new(&s.cwd))
                }
        }) {
            bail!("Another chat is using an attempt. Stop it before continuing.");
        }
        Ok(())
    }

    fn reserve_attempts<'a>(&'a self, attempts: &'a [Attempt]) -> Result<Reservations<'a>> {
        let mut guard = Reservations {
            engine: self,
            ids: Vec::new(),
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
        self.check_attempt_owners(attempts, false)?;
        Ok(guard)
    }

    pub async fn keep_attempt(&self, id: &str, n: u32) -> Result<()> {
        self.finish_attempts(id, Some(n)).await
    }

    pub async fn discard_attempts(&self, id: &str) -> Result<()> {
        self.finish_attempts(id, None).await
    }

    async fn finish_attempts(&self, id: &str, choice: Option<u32>) -> Result<()> {
        let (group, base) = self
            .attempts
            .load(id)
            .await?
            .ok_or_else(|| anyhow!("No such attempt."))?;
        if group.status != "open" {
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
        check_trees(repo, attempts, cleanup_only).await?;
        self.check_attempt_owners(attempts, true)?;
        // The discard confirmation explicitly promises to stop these chats. Keep
        // must never interrupt work, including a pending approval or queued turn.
        if choice.is_some()
            && attempts
                .iter()
                .filter_map(|a| self.sessions.get(&a.session_id))
                .any(|live| {
                    let s = live.snapshot();
                    !matches!(s.state, RunState::Idle | RunState::Exited)
                        || !s.queue.is_empty()
                        || !s.pending.is_empty()
                })
        {
            bail!(
                "Some attempts are still working or need input. Stop them first, or wait until they finish."
            );
        }
        for a in attempts {
            self.sessions.stop(&a.session_id).await;
        }
        let _guard = self.reserve_attempts(attempts)?;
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
            let diff = patch(Path::new(&a.worktree), &base, true).await?;
            if diff.trim().is_empty() {
                bail!("Attempt {} didn't change anything.", a.n);
            }
            check_trees(repo, attempts, false).await?;
            self.check_attempt_owners(attempts, false)?;
            // Three-way application can write conflict markers even on failure. A
            // normal apply checks every hunk and leaves the user's index untouched.
            git(
                repo,
                &["apply", "--check", "--whitespace=nowarn", "-"],
                Some(diff.as_bytes().to_vec()),
            )
            .await
            .context("These changes conflict with the working tree. The attempts are preserved.")?;
            // Keep the marker on interruption or ambiguous failure. A retry must
            // never silently apply the same change twice.
            self.attempts.mark_kept(id, Some(0)).await?;
            git(
                repo,
                &["apply", "--whitespace=nowarn", "-"],
                Some(diff.into_bytes()),
            )
            .await
            .context("Applying stopped. Inspect the working tree before removing the attempts.")?;
            kept = Some(a.n);
            self.attempts
                .mark_kept(id, kept)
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
                self.check_attempt_owners(attempts, false)?;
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

/// What a worktree changed against `base`, untracked files included (marked intent-to-add).
async fn changes(worktree: &Path, base: &str) -> Result<Vec<FileStat>> {
    git(worktree, &["add", "--all", "--intent-to-add"], None).await?;
    Ok(parse_numstat(
        &git(worktree, &["diff", "--numstat", base], None).await?,
    ))
}

/// The worktree's changes against `base` as a patch (`binary` for applying: images and the like).
async fn patch(worktree: &Path, base: &str, binary: bool) -> Result<String> {
    git(worktree, &["add", "--all", "--intent-to-add"], None).await?;
    let mut args = vec!["diff"];
    if binary {
        args.push("--binary");
    }
    args.push(base);
    git(worktree, &args, None).await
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
        let stats = parse_numstat("3\t1\tsrc/a.ts\n-\t-\tlogo.png\n0\t5\tdocs/old file.md\n");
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
                .keep_attempt("test", 1)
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

        let owner = LockOwner::Pty("terminal".into());
        engine.locks.acquire("chat2", owner.clone()).unwrap();
        assert!(engine.keep_attempt("test", 1).await.is_err());
        assert!(engine.discard_attempts("test").await.is_err());
        assert!(!repo.join("sentinel").exists());
        assert!(engine.locks.owner("chat1").is_none());
        engine.locks.release("chat2", &owner);

        let extra = group.join("user-file");
        std::fs::write(&extra, "keep me").unwrap();
        let err = engine.keep_attempt("test", 1).await.unwrap_err();
        assert!(err.to_string().contains("Cleanup incomplete"), "{err}");
        assert_eq!(
            std::fs::read_to_string(repo.join("sentinel")).unwrap(),
            "attempt 1"
        );
        assert_eq!(std::fs::read_to_string(&extra).unwrap(), "keep me");
        assert!(engine.keep_attempt("test", 2).await.is_err());
        std::fs::rename(extra, root.join("saved-file")).unwrap();
        std::fs::write(repo.join("sentinel"), "my subsequent edit").unwrap();
        engine.keep_attempt("test", 1).await.unwrap();
        assert_eq!(
            std::fs::read_to_string(repo.join("sentinel")).unwrap(),
            "my subsequent edit"
        );
        let result = engine.attempts.get("test").await.unwrap().unwrap();
        assert_eq!(result.status, "kept");
        assert_eq!(result.kept, Some(1));
        engine.shutdown(Duration::ZERO).await;
    }

    /// The git side end to end: worktrees from HEAD, changes seen (new files too), the kept one
    /// applied to the working tree uncommitted, everything cleaned up.
    #[tokio::test]
    async fn worktrees_diff_and_apply() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("app");
        std::fs::create_dir_all(&repo).unwrap();
        let run = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(args)
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        };
        run(&["init", "-q"]);
        std::fs::write(repo.join("a.txt"), "one\n").unwrap();
        run(&["add", "."]);
        run(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "init",
        ]);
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

        let files = changes(&wt, &base).await.unwrap();
        let mut paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        paths.sort_unstable();
        assert_eq!(paths, vec!["a.txt", "new.txt"]);

        let p = patch(&wt, &base, true).await.unwrap();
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
