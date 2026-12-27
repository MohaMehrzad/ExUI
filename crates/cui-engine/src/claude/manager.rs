//! Owns all live chat sessions: spawning, lookup, exclusivity, idle reaping, orphan cleanup.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::sync::broadcast;

use super::session::{EngineBridge, LiveSession, SessionObserver, SpawnedChild, start_actor};
use super::types::{LaunchOptions, LiveStatus, RunState};
use crate::control::usage::UsageFeed;
use crate::env::EnvSnapshot;
use crate::locks::{LockOwner, SessionLocks};
use crate::procutil;
use crate::sleep::SleepGuard;
use crate::store::{Db, now_ms};

pub const DEFAULT_MAX_LIVE: usize = 8;
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone)]
pub enum Target {
    New {
        session_id: String,
    },
    Resume {
        session_id: String,
    },
    /// Fork `from` into a new session `session_id`, optionally cut at message `at`.
    Fork {
        from: String,
        session_id: String,
        at: Option<String>,
    },
}

impl Target {
    pub fn session_id(&self) -> &str {
        match self {
            Target::New { session_id }
            | Target::Resume { session_id }
            | Target::Fork { session_id, .. } => session_id,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StartSpec {
    pub cwd: PathBuf,
    pub target: Target,
    pub options: LaunchOptions,
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error(
        "Neither Codex CLI nor Antigravity CLI (agy) was found. Install at least one, then reload."
    )]
    CliMissing,
    #[error("This session is open in the terminal. Close the terminal first.")]
    LockedByTerminal,
    #[error("Wait for the original conversation to finish saving before copying the whole chat.")]
    ParentBusy,
    #[error("Too many live sessions ({0}). Stop one first.")]
    TooMany(usize),
    #[error("The folder {0} doesn't exist.")]
    MissingFolder(String),
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

struct Inner {
    live: Mutex<HashMap<String, LiveSession>>,
    statuses: Mutex<HashMap<String, LiveStatus>>,
    claude_bin: RwLock<Option<PathBuf>>,
    env: RwLock<EnvSnapshot>,
    app_db: Db,
    agy_sessions_dir: RwLock<PathBuf>,
    sleep: SleepGuard,
    locks: SessionLocks,
    status_tx: broadcast::Sender<LiveStatus>,
    max_live: usize,
    launching: tokio::sync::Mutex<()>,
}

#[derive(Clone)]
pub struct SessionManager {
    inner: Arc<Inner>,
    workspaces: Option<crate::Workspaces>,
    indexer: Option<crate::history::Indexer>,
    pub(crate) usage: Arc<UsageFeed>,
}

struct Observer(std::sync::Weak<Inner>);

impl SessionObserver for Observer {
    fn status_changed(&self, mut status: LiveStatus) {
        if let Some(inner) = self.0.upgrade() {
            inner.sleep.set(&status.session_id, status.state.is_busy());
            let mut statuses = inner.statuses.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(previous) = statuses.get(&status.session_id)
                && previous.epoch == status.epoch
                && previous.state == status.state
                && previous.first_request == status.first_request
            {
                status.transition = previous.transition;
            }
            statuses.insert(status.session_id.clone(), status.clone());
            let _ = inner.status_tx.send(status);
        }
    }

    fn exited(&self, session_id: &str, pid: i32) {
        if let Some(inner) = self.0.upgrade() {
            inner.sleep.set(session_id, false);
            inner
                .live
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(session_id);
            inner
                .statuses
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(session_id);
            inner.locks.release(session_id, &LockOwner::Chat);
            let db = inner.app_db.clone();
            tokio::spawn(async move {
                let _ = db
                    .call(move |c| c.execute("DELETE FROM child_processes WHERE pid = ?1", [pid]))
                    .await;
            });
        }
    }
}

// A cancelled HTTP request can drop a future at any await, including midway through
// thread/start. Provisional IDs and native IDs must both be released in that case.
struct Reservation(SessionLocks, Option<String>);
impl Drop for Reservation {
    fn drop(&mut self) {
        if let Some(id) = &self.1 {
            self.0.release(id, &LockOwner::Chat);
        }
    }
}

impl SessionManager {
    pub fn new(
        app_db: Db,
        env: EnvSnapshot,
        claude_bin: Option<PathBuf>,
        locks: SessionLocks,
    ) -> Self {
        let (status_tx, _) = broadcast::channel(1024);
        let default_agy_dir = app_db
            .path()
            .parent()
            .map(|p| p.join("agy-sessions"))
            .unwrap_or_else(|| PathBuf::from("/tmp/exui-agy-sessions"));
        let inner = Arc::new(Inner {
            live: Mutex::new(HashMap::new()),
            statuses: Mutex::new(HashMap::new()),
            claude_bin: RwLock::new(claude_bin),
            env: RwLock::new(env),
            app_db,
            agy_sessions_dir: RwLock::new(default_agy_dir),
            sleep: SleepGuard::new(),
            locks,
            status_tx,
            max_live: DEFAULT_MAX_LIVE,
            launching: tokio::sync::Mutex::new(()),
        });
        Self {
            inner,
            workspaces: None,
            indexer: None,
            usage: Arc::default(),
        }
    }

    pub(crate) fn with_indexer(mut self, indexer: crate::history::Indexer) -> Self {
        self.indexer = Some(indexer);
        self
    }

    pub(crate) fn with_workspaces(mut self, workspaces: crate::Workspaces) -> Self {
        self.workspaces = Some(workspaces);
        self
    }

    pub(crate) fn with_agy_sessions_dir(self, dir: PathBuf) -> Self {
        *self
            .inner
            .agy_sessions_dir
            .write()
            .unwrap_or_else(|p| p.into_inner()) = dir;
        self
    }

    pub fn agy_sessions_dir(&self) -> PathBuf {
        self.inner
            .agy_sessions_dir
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    async fn standalone_owner(&self, id: &str) -> anyhow::Result<bool> {
        if uuid::Uuid::parse_str(id).is_err() {
            return Ok(false);
        }
        let path = self
            .agy_sessions_dir()
            .join("exui")
            .join(format!("{id}.jsonl"));
        if !path.is_file() {
            return Ok(false);
        }
        if let Some(indexer) = &self.indexer {
            // A restored rollout or a cold scan can race an older shadow row.
            // Recheck the source files before deciding which provider receives a prompt.
            let index = indexer.clone();
            let session = id.to_owned();
            let source =
                tokio::task::spawn_blocking(move || index.find_transcript(&session)).await?;
            if let Some(source) = source
                && crate::history::codex::thread_id(&source).is_some()
            {
                indexer.update(source).await?;
                return Ok(false);
            }
            if let Some(summary) = indexer.get_fresh(id).await? {
                return Ok(
                    !summary.is_codex() && summary.path.canonicalize()? == path.canonicalize()?
                );
            }
        }
        Ok(true)
    }

    pub async fn terminal_unavailable(&self, id: &str) -> Option<&'static str> {
        use std::os::unix::fs::PermissionsExt;
        // A Codex thread can temporarily use a Gemini or Claude executor.
        // Only the owner of its transcript determines whether it can resume.
        let standalone = match self.get(id) {
            Some(live) => live.standalone_agy(),
            None => match self.standalone_owner(id).await {
                Ok(value) => value,
                Err(_) => return Some("Unable to check which CLI owns this chat. Try again."),
            },
        };
        if standalone {
            return Some(
                "This Antigravity chat has no Codex thread to open in a terminal. Continue in chat.",
            );
        }
        if !self.claude_bin().is_some_and(|bin| {
            bin.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        }) {
            return Some("The Codex CLI is unavailable. Continue in chat or install Codex.");
        }
        None
    }

    pub fn agy_bin(&self) -> Option<PathBuf> {
        self.providers().antigravity_bin().map(Path::to_owned)
    }

    pub fn claude_bin(&self) -> Option<PathBuf> {
        self.inner
            .claude_bin
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn set_environment(&self, env: EnvSnapshot, claude_bin: Option<PathBuf>) {
        *self.inner.env.write().unwrap_or_else(|p| p.into_inner()) = env;
        *self
            .inner
            .claude_bin
            .write()
            .unwrap_or_else(|p| p.into_inner()) = claude_bin;
    }

    pub fn environment(&self) -> EnvSnapshot {
        self.inner
            .env
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn providers(&self) -> crate::team::Providers {
        crate::team::Providers::new(
            self.claude_bin(),
            &self.environment(),
            self.workspaces.clone(),
        )
    }

    pub async fn antigravity(&self) -> crate::team::AntigravityCatalog {
        self.providers().catalog().await
    }

    pub fn subscribe_status(&self) -> broadcast::Receiver<LiveStatus> {
        self.inner.status_tx.subscribe()
    }

    pub fn statuses(&self) -> Vec<LiveStatus> {
        self.inner
            .statuses
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values()
            .cloned()
            .collect()
    }

    /// Includes starting and draining actors even before their first public status.
    pub(crate) fn live_folders(&self) -> Vec<(String, String)> {
        self.inner
            .live
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values()
            .map(|s| (s.id.clone(), s.cwd()))
            .collect()
    }

    pub fn get(&self, session_id: &str) -> Option<LiveSession> {
        let live = self.inner.live.lock().unwrap_or_else(|p| p.into_inner());
        live.get(session_id).filter(|s| !s.is_closed()).cloned()
    }

    /// Consult the live registry, not the status feed. A session may not have
    /// published its initial status yet, and statuses omit queued messages.
    pub fn idle_for_update(&self) -> bool {
        self.inner
            .live
            .lock()
            .is_ok_and(|live| live.values().all(LiveSession::idle_for_update))
    }

    pub async fn background_idle_for_update(&self) -> bool {
        let sessions: Vec<_> = match self.inner.live.lock() {
            Ok(live) => live.values().cloned().collect(),
            Err(_) => return false,
        };
        futures_util::future::join_all(sessions.iter().map(LiveSession::background_idle_for_update))
            .await
            .into_iter()
            .all(|idle| idle)
    }

    /// Pids of processes ExUI spawned (excluded from "running elsewhere" detection).
    pub fn own_pids(&self) -> HashSet<i32> {
        self.inner
            .live
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values()
            .map(|s| s.pid)
            .collect()
    }

    /// The offline UI harness consumes the normalized protocol directly.
    fn fixture_args(spec: &StartSpec) -> Vec<String> {
        let mut args: Vec<String> = [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--replay-user-messages",
            "--permission-prompt-tool",
            "stdio",
            "--permission-prompts",
            "host",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        match &spec.target {
            Target::New { session_id } => args.extend(["--session-id".into(), session_id.clone()]),
            Target::Resume { session_id } => args.extend(["--resume".into(), session_id.clone()]),
            Target::Fork {
                from,
                session_id,
                at,
            } => {
                args.extend([
                    "--resume".into(),
                    from.clone(),
                    "--fork-session".into(),
                    "--session-id".into(),
                    session_id.clone(),
                ]);
                if let Some(at) = at {
                    args.extend(["--resume-session-at".into(), at.clone()]);
                }
            }
        }
        let o = &spec.options;
        if let Some(m) = &o.model {
            args.extend(["--model".into(), m.clone()]);
        }
        if let Some(m) = &o.permission_mode {
            args.extend(["--permission-mode".into(), m.clone()]);
        }
        if let Some(e) = &o.effort {
            args.extend(["--effort".into(), e.clone()]);
        }
        for d in &o.add_dirs {
            args.extend(["--add-dir".into(), d.clone()]);
        }
        if let Some(n) = &o.name {
            args.extend(["--name".into(), n.clone()]);
        }
        args
    }

    /// Starts a session and sends its first message: what a new chat and each "Try N ways"
    /// attempt do. Returns the session and the message's uuid.
    pub async fn start_with_message(
        &self,
        spec: StartSpec,
        content: serde_json::Value,
        preview: String,
    ) -> Result<(LiveSession, String), StartError> {
        self.start_with_team(spec, content, preview, None).await
    }

    pub async fn start_with_team(
        &self,
        spec: StartSpec,
        content: serde_json::Value,
        preview: String,
        team: Option<crate::team::TeamOptions>,
    ) -> Result<(LiveSession, String), StartError> {
        let new_session = !matches!(&spec.target, Target::Resume { .. })
            && self.get(spec.target.session_id()).is_none();
        let live = self.start(spec).await?;
        let uuid = uuid::Uuid::new_v4().to_string();
        if let Err(e) = live
            .send_with_team(uuid.clone(), content, None, preview, team)
            .await
        {
            if new_session {
                live.stop().await;
            }
            return Err(StartError::Other(anyhow::anyhow!(
                "couldn't send the first message: {e}"
            )));
        }
        Ok((live, uuid))
    }

    pub async fn start(&self, spec: StartSpec) -> Result<LiveSession, StartError> {
        spec.options.validate().map_err(StartError::Invalid)?;
        let session_id = spec.target.session_id().to_owned();
        if uuid::Uuid::parse_str(&session_id).is_err() {
            return Err(StartError::Invalid("session id must be a UUID".into()));
        }
        if let Some(existing) = self.get(&session_id) {
            return Ok(existing);
        }
        if !spec.cwd.is_dir() {
            return Err(StartError::MissingFolder(spec.cwd.display().to_string()));
        }
        let _launch = self.inner.launching.lock().await;
        if let Some(existing) = self.get(&session_id) {
            return Ok(existing);
        }
        let _folder = self
            .inner
            .locks
            .launching(&spec.cwd)
            .map_err(StartError::Other)?;
        let live_count = self
            .inner
            .live
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .len();
        if live_count >= self.inner.max_live {
            return Err(StartError::TooMany(self.inner.max_live));
        }
        match self.inner.locks.acquire(&session_id, LockOwner::Chat) {
            Ok(()) => {}
            Err(LockOwner::Pty(_)) => return Err(StartError::LockedByTerminal),
            Err(LockOwner::Maintenance) => {
                return Err(StartError::Invalid(
                    "This session is being archived or removed.".into(),
                ));
            }
            Err(LockOwner::Chat) => {
                // A concurrent start of the same session: return it once it's registered.
                for _ in 0..50 {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    if let Some(s) = self.get(&session_id) {
                        return Ok(s);
                    }
                }
                return Err(StartError::Other(anyhow::anyhow!("session is starting")));
            }
        }
        let mut reservation = Reservation(self.inner.locks.clone(), Some(session_id.clone()));
        let observer: Arc<dyn SessionObserver> = Arc::new(Observer(Arc::downgrade(&self.inner)));
        let cwd = &spec.cwd;
        let agy_dir = self.agy_sessions_dir();
        if let Target::Fork { from, at: None, .. } = &spec.target
            && let Some(parent) = self.get(from)
            && parent.standalone_agy()
            && parent.idle_check(None).is_none()
        {
            return Err(StartError::ParentBusy);
        }
        let use_standalone_agy = match &spec.target {
            Target::Resume { session_id } => self.standalone_owner(session_id).await?,
            Target::Fork { from, .. } => self.standalone_owner(from).await?,
            Target::New { .. } => self.claude_bin().is_none(),
        };
        if !use_standalone_agy && self.claude_bin().is_none() {
            return Err(StartError::Invalid(
                "This chat requires the Codex CLI. Install Codex or start a new Antigravity chat."
                    .into(),
            ));
        }

        if use_standalone_agy {
            if self.agy_bin().is_none() {
                return Err(StartError::CliMissing);
            }
            let standalone = tokio::time::timeout(
                Duration::from_secs(45),
                super::agy::standalone::StandaloneBridge::connect(
                    self.providers(),
                    &spec,
                    self.inner.app_db.clone(),
                    agy_dir,
                ),
            )
            .await
            .map_err(|_| {
                StartError::Invalid("Antigravity did not initialize in 45 seconds".into())
            })??;
            let pid = standalone.pid();
            let session_id = standalone.id.clone();
            tracing::info!(
                session = session_id,
                pid,
                "started native Antigravity session"
            );
            if pid > 0
                && let Some(start) = procutil::start_time_us(pid)
            {
                let sid = session_id.to_owned();
                let _ = self
                    .inner
                    .app_db
                    .call(move |c| {
                        c.execute(
                            "INSERT OR REPLACE INTO child_processes(pid, start_time_us, session_id, started_at) VALUES (?1, ?2, ?3, ?4)",
                            rusqlite::params![pid, start as i64, sid, now_ms()],
                        )
                    })
                    .await;
            }
            let mut registry = self.inner.live.lock().unwrap_or_else(|p| p.into_inner());
            let live = start_actor(
                SpawnedChild {
                    resumed: matches!(spec.target, Target::Resume { .. }),
                    child: None,
                    stdout: None,
                    bridge: Some(EngineBridge::Agy(Box::new(standalone))),
                    pid,
                    session_id: session_id.to_owned(),
                    cwd: cwd.display().to_string(),
                },
                observer,
            )?;
            registry.insert(session_id, live.clone());
            reservation.1.take();
            return Ok(live);
        }

        let bin = self.claude_bin().ok_or(StartError::CliMissing)?;
        let env = self.environment().child_env();
        let mut cmd = tokio::process::Command::new(&bin);
        let fixture = bin
            .canonicalize()
            .ok()
            .is_some_and(|p| p.file_name().is_some_and(|f| f == "fake-claude"));
        if fixture {
            cmd.args(Self::fixture_args(&spec));
        } else {
            cmd.args(["app-server", "--stdio"]);
        }
        cmd.current_dir(cwd)
            .env_clear()
            .envs(&env)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .process_group(0)
            .kill_on_drop(true);
        let mut child = cmd
            .spawn()
            .with_context(|| format!("failed to start {}", bin.display()))?;
        let pid = child.id().map(|p| p as i32).unwrap_or(-1);
        let mut stdout = super::codex::output(&mut child)?;
        let bridge = if fixture {
            None
        } else {
            let connected = tokio::time::timeout(
                Duration::from_secs(45),
                super::codex::Bridge::connect(
                    self.usage.stream(),
                    self.providers(),
                    &mut child,
                    &mut stdout,
                    &spec,
                    self.inner.app_db.clone(),
                ),
            )
            .await
            .map_err(|_| StartError::Invalid("Codex did not initialize in 45 seconds".into()))??;
            Some(EngineBridge::Codex(Box::new(connected)))
        };
        let native_id = match bridge.as_ref() {
            Some(EngineBridge::Codex(b)) => b.id.clone(),
            Some(EngineBridge::Agy(b)) => b.id.clone(),
            None => session_id.clone(),
        };
        if native_id != session_id {
            self.inner
                .locks
                .acquire(&native_id, LockOwner::Chat)
                .map_err(|_| StartError::Invalid("This Codex thread is already open".into()))?;
            drop(reservation);
            reservation = Reservation(self.inner.locks.clone(), Some(native_id.clone()));
        }
        let session_id = native_id;
        tracing::info!(session = session_id, pid, "started Codex");
        if let Some(start) = procutil::start_time_us(pid) {
            let sid = session_id.to_owned();
            let _ = self
                .inner
                .app_db
                .call(move |c| {
                    c.execute(
                        "INSERT OR REPLACE INTO child_processes(pid, start_time_us, session_id, started_at) VALUES (?1, ?2, ?3, ?4)",
                        rusqlite::params![pid, start as i64, sid, now_ms()],
                    )
                })
                .await;
        }
        let mut registry = self.inner.live.lock().unwrap_or_else(|p| p.into_inner());
        let live = start_actor(
            SpawnedChild {
                resumed: matches!(spec.target, Target::Resume { .. }),
                child: Some(child),
                stdout: Some(stdout),
                bridge,
                pid,
                session_id: session_id.to_owned(),
                cwd: cwd.display().to_string(),
            },
            observer,
        )?;
        registry.insert(session_id, live.clone());
        reservation.1.take();
        Ok(live)
    }

    pub async fn stop(&self, session_id: &str) {
        if let Some(s) = self.get(session_id) {
            s.stop().await;
        }
    }

    /// Stops every live session, waiting at most `grace` for running turns to finish first.
    /// Lets running turns finish for up to `grace`, then stops every session. Only turns that are
    /// actually working are waited for: a prompt waiting for an answer can't get one while the
    /// server is going away.
    pub async fn shutdown(&self, grace: Duration) {
        let deadline = tokio::time::Instant::now() + grace;
        loop {
            let working = self
                .statuses()
                .iter()
                .any(|s| matches!(s.state, RunState::Running | RunState::Starting));
            if !working || tokio::time::Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let sessions: Vec<LiveSession> = self
            .inner
            .live
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values()
            .cloned()
            .collect();
        futures_util::future::join_all(sessions.iter().map(|s| s.stop())).await;
        self.inner.sleep.release_all();
    }

    /// Stops sessions nobody is watching that have been idle longer than `timeout`.
    pub fn spawn_idle_reaper(&self, timeout: Duration) {
        let this = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            loop {
                tick.tick().await;
                let cutoff = now_ms() - timeout.as_millis() as i64;
                let idle: Vec<_> = {
                    let live = this.inner.live.lock().unwrap_or_else(|p| p.into_inner());
                    live.values()
                        .filter_map(|s| Some((s.clone(), s.idle_check(Some(cutoff))?)))
                        .collect()
                };
                for (s, check) in idle {
                    if s.stop_if_idle(check).await {
                        tracing::info!(session = %s.id, "stopped idle session");
                    }
                }
            }
        });
    }

    /// Kills `claude` processes left behind by a previous crash of ExUI.
    pub async fn sweep_orphans(&self) -> Result<usize> {
        let rows: Vec<(i32, i64)> = self
            .inner
            .app_db
            .call(|c| {
                let mut st = c.prepare("SELECT pid, start_time_us FROM child_processes")?;
                st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
            })
            .await?;
        let mut killed = 0;
        for (pid, start) in rows {
            // Only if it's the very same process (pid reuse check).
            if procutil::start_time_us(pid).map(|s| s as i64) == Some(start) {
                let descendants = procutil::descendants(pid);
                procutil::terminate_tree(pid, &descendants, Duration::from_secs(3)).await;
                killed += 1;
            }
        }
        self.inner
            .app_db
            .call(|c| c.execute("DELETE FROM child_processes", []))
            .await?;
        Ok(killed)
    }
}

/// Validates a folder for a new session.
pub fn check_folder(path: &Path) -> Result<PathBuf> {
    let canonical =
        std::fs::canonicalize(path).with_context(|| format!("{} doesn't exist", path.display()))?;
    if !canonical.is_dir() {
        bail!("{} is not a folder", canonical.display());
    }
    Ok(canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_fork_args_cut_and_rename() {
        let spec = StartSpec {
            cwd: "/tmp".into(),
            target: Target::Fork {
                from: "a".into(),
                session_id: "b".into(),
                at: Some("m1".into()),
            },
            options: LaunchOptions {
                model: Some("haiku".into()),
                permission_mode: Some("plan".into()),
                ..Default::default()
            },
        };
        let args = SessionManager::fixture_args(&spec).join(" ");
        assert!(args.contains("--resume a --fork-session --session-id b --resume-session-at m1"));
        assert!(args.contains("--permission-prompt-tool stdio"));
        assert!(args.contains("--model haiku"));
        assert!(args.contains("--permission-mode plan"));
    }

    #[test]
    fn rejects_flag_injection_through_options() {
        let o = LaunchOptions {
            model: Some("--dangerously-skip-permissions".into()),
            ..Default::default()
        };
        assert!(o.validate().is_err());
        let o = LaunchOptions {
            permission_mode: Some("yolo".into()),
            ..Default::default()
        };
        assert!(o.validate().is_err());
    }
}
