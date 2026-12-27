//! Real terminals (xterm.js on the client): the interactive `codex` TUI for full CLI parity,
//! `codex login`, or a login shell. Output is kept in a 1 MB replay buffer so a reconnecting
//! client can redraw.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use bytes::Bytes;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, broadcast, watch};
use ts_rs::TS;

use crate::locks::{LockOwner, SessionLocks};

const REPLAY_BYTES: usize = 1024 * 1024;
const MAX_PTYS: usize = 16;
/// Input chunks waiting for the program to read them. Typing never comes close; a program that
/// stops reading while you paste a lot fills it, and further input is refused instead of blocking.
const WRITE_QUEUE: usize = 1024;
const INPUT_UNIT: usize = 8192;
const EXIT_DRAIN: Duration = Duration::from_secs(1);
const REPLAY_RETENTION: Duration = Duration::from_secs(30);

// One queue item per frame. Reserving the entire byte budget first prevents
// partial pastes, including a second tab inserting Return between chunks.
struct InputFrame {
    bytes: Vec<u8>,
    _budget: OwnedSemaphorePermit,
}

fn input_units(data: &[u8]) -> Result<u32> {
    let units = data.len().div_ceil(INPUT_UNIT).max(1);
    anyhow::ensure!(
        units <= WRITE_QUEUE,
        "The paste is too large. Send it in smaller parts."
    );
    Ok(units as u32)
}

#[derive(Debug, Clone, Serialize, Deserialize, TS, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export)]
pub enum PtyKind {
    /// Interactive Codex; resumes `session_id` when given.
    Codex { session_id: Option<String> },
    /// `codex login`.
    Login,
    /// Interactive Antigravity sign-in without launching a browser on the server.
    AgyLogin,
    /// The user's login shell.
    Shell,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PtyInfo {
    pub id: String,
    #[serde(flatten)]
    pub kind: PtyKind,
    pub cwd: String,
    pub exit_code: Option<i32>,
}

pub struct PtySession {
    pub id: String,
    pub kind: PtyKind,
    pub cwd: PathBuf,
    /// Process id of the program running in the terminal.
    pub pid: Option<i32>,
    /// Input goes to a writer thread: a blocking PTY write must never stall the async runtime
    /// (the master isn't non-blocking, and a busy program doesn't read stdin).
    writer: mpsc::Sender<InputFrame>,
    input_budget: Arc<Semaphore>,
    finished_at: std::sync::OnceLock<Instant>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    shutdown: mpsc::SyncSender<()>,
    failed: watch::Sender<bool>,
    ended: AtomicBool,
    replay: Mutex<VecDeque<u8>>,
    out: broadcast::Sender<Bytes>,
    exit: watch::Sender<Option<i32>>,
}

impl PtySession {
    pub fn info(&self) -> PtyInfo {
        PtyInfo {
            id: self.id.clone(),
            kind: self.kind.clone(),
            cwd: self.cwd.display().to_string(),
            exit_code: *self.exit.borrow(),
        }
    }

    /// Current screen history plus a live receiver, taken atomically (no gap, no duplicates).
    pub fn subscribe(
        &self,
    ) -> (
        Vec<u8>,
        broadcast::Receiver<Bytes>,
        watch::Receiver<Option<i32>>,
    ) {
        let replay = self.replay.lock().unwrap_or_else(|p| p.into_inner());
        let rx = self.out.subscribe();
        (replay.iter().copied().collect(), rx, self.exit.subscribe())
    }

    /// Queues input for the program (never blocks).
    pub fn write(&self, data: &[u8]) -> Result<()> {
        let budget = self
            .input_budget
            .clone()
            .try_acquire_many_owned(input_units(data)?)
            .map_err(|_| anyhow!("The terminal is not accepting input."))?;
        self.enqueue(data, budget)
    }

    fn enqueue(&self, data: &[u8], budget: OwnedSemaphorePermit) -> Result<()> {
        anyhow::ensure!(
            !self.ended.load(Ordering::Acquire),
            "The terminal has closed."
        );
        self.writer
            .send(InputFrame {
                bytes: data.to_vec(),
                _budget: budget,
            })
            .map_err(|_| anyhow!("The terminal has stopped reading input."))
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        let size = PtySize {
            rows: rows.clamp(2, 500),
            cols: cols.clamp(2, 1000),
            pixel_width: 0,
            pixel_height: 0,
        };
        self.master
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .resize(size)
            .map_err(|e| anyhow!("{e}"))
    }

    /// Flow control on WebSocket input. Never consume further frames after a
    /// refused write. The client must decide what to resend after reconnect.
    pub async fn write_wait(&self, data: &[u8]) -> Result<()> {
        let budget = tokio::time::timeout(
            Duration::from_secs(5),
            self.input_budget
                .clone()
                .acquire_many_owned(input_units(data)?),
        )
        .await
        .context("The terminal is not reading input. Check the last command before retrying.")?
        .context("The terminal has stopped reading input.")?;
        self.enqueue(data, budget)
    }

    pub async fn input_failed(&self) {
        let mut failed = self.failed.subscribe();
        let _ = failed.wait_for(|failed| *failed).await;
    }

    pub async fn wait_for_exit(&self) {
        let mut exit = self.exit.subscribe();
        let _ = exit.wait_for(Option::is_some).await;
    }

    pub fn exited(&self) -> bool {
        self.exit.borrow().is_some()
    }
}

/// Until the waiter has taken ownership, even a failed thread spawn must reap
/// the child. portable-pty starts the child in its own session and process group.
struct UnclaimedChild(Option<Box<dyn Child + Send + Sync>>);

impl UnclaimedChild {
    fn take(&mut self) -> Box<dyn Child + Send + Sync> {
        self.0
            .take()
            .expect("the waiter takes the process exactly once")
    }
}
impl Drop for UnclaimedChild {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            if let Some(pid) = child.process_id() {
                crate::procutil::signal_group(pid as i32, libc::SIGKILL);
                crate::procutil::signal(pid as i32, libc::SIGKILL);
            } else {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
    }
}

/// Only this thread can reap the child. Its PID cannot be reused during the
/// signal sequence. Processes outside its group are identified by start time.
fn end_program(child: &mut dyn Child) {
    use crate::procutil::{descendants, signal, signal_group, start_time_us};
    let Some(pid) = child
        .process_id()
        .and_then(|p| i32::try_from(p).ok())
        .filter(|p| *p > 1)
    else {
        let _ = child.kill();
        return;
    };
    let mut known = HashMap::new();
    for (sig, grace) in [
        (libc::SIGHUP, 150),
        (libc::SIGTERM, 350),
        (libc::SIGKILL, 0),
    ] {
        for p in descendants(pid) {
            if let Some(start) = start_time_us(p) {
                known.entry(p).or_insert(start);
            }
        }
        signal_group(pid, sig);
        for (&p, &start) in &known {
            if start_time_us(p) == Some(start) {
                signal(p, sig);
            }
        }
        if grace != 0 {
            std::thread::sleep(Duration::from_millis(grace));
        }
    }
}

fn wait_for_program(mut child: Box<dyn Child + Send + Sync>, close: mpsc::Receiver<()>) -> i32 {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.exit_code() as i32,
            Err(e) if e.raw_os_error() == Some(libc::ECHILD) => return -1,
            Err(e) => tracing::warn!(error = %e, "waiting for terminal"),
            Ok(None) => {}
        }
        match close.recv_timeout(Duration::from_millis(150)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => end_program(child.as_mut()),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Wait for the next readable chunk. A descendant may have inherited a slave
/// handle, so waiting for EOF alone can strand a dead terminal indefinitely.
fn readable(fd: std::os::fd::RawFd, ended: &AtomicBool, drain: &mut Option<Instant>) -> bool {
    let mut descriptor = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        if ended.load(Ordering::Acquire)
            && drain.get_or_insert_with(Instant::now).elapsed() >= EXIT_DRAIN
        {
            return false;
        }
        // SAFETY: the PTY master remains open for the reader's entire lifetime.
        let n = unsafe { libc::poll(&mut descriptor, 1, 150) };
        if n > 0 {
            return true;
        }
        if n < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return false;
        }
        if ended.load(Ordering::Acquire) {
            return false;
        }
    }
}

pub struct PtySpec {
    pub kind: PtyKind,
    pub cwd: PathBuf,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Clone)]
pub struct PtyManager {
    spawning: Arc<Mutex<()>>,
    slots: Arc<Semaphore>,
    ptys: Arc<Mutex<HashMap<String, Arc<PtySession>>>>,
    locks: SessionLocks,
}

/// A handoff can wait for an idle actor without giving up the last PTY
/// slot or racing worktree cleanup. Dropping a cancelled launch releases both.
pub struct PtyLaunch<'a> {
    manager: &'a PtyManager,
    spec: PtySpec,
    pair: portable_pty::PtyPair,
    slot: OwnedSemaphorePermit,
    _folder: crate::locks::FolderGuard,
}

impl PtyLaunch<'_> {
    pub fn spawn(
        self,
        program: Option<PathBuf>,
        env: Vec<(String, String)>,
    ) -> Result<Arc<PtySession>> {
        self.manager.publish(self, program, env)
    }
}

impl PtyManager {
    pub fn new(locks: SessionLocks) -> Self {
        Self {
            spawning: Arc::default(),
            slots: Arc::new(Semaphore::new(MAX_PTYS)),
            ptys: Arc::new(Mutex::new(HashMap::new())),
            locks,
        }
    }

    pub fn get(&self, id: &str) -> Option<Arc<PtySession>> {
        self.ptys
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(id)
            .cloned()
    }

    pub fn list(&self) -> Vec<PtyInfo> {
        self.ptys
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values()
            .map(|p| p.info())
            .collect()
    }

    /// The live terminal that runs `session_id`, if any.
    pub fn for_session(&self, session_id: &str) -> Option<Arc<PtySession>> {
        self.ptys
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values()
            .find(|p| {
                matches!(&p.kind, PtyKind::Codex { session_id: Some(s) } if s == session_id)
                    && !p.exited()
            })
            .cloned()
    }

    pub fn spawn(
        &self,
        spec: PtySpec,
        program: Option<PathBuf>,
        env: Vec<(String, String)>,
    ) -> Result<Arc<PtySession>> {
        self.reserve(spec)?.spawn(program, env)
    }

    pub fn reserve(&self, spec: PtySpec) -> Result<PtyLaunch<'_>> {
        let slot = self
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|e| match e {
                tokio::sync::TryAcquireError::Closed => anyhow!("The server is shutting down."),
                tokio::sync::TryAcquireError::NoPermits => {
                    anyhow!("Too many open terminals ({MAX_PTYS}). Close one first.")
                }
            })?;
        let folder = self.locks.launching(&spec.cwd)?;
        let size = PtySize {
            rows: spec.rows.clamp(2, 500),
            cols: spec.cols.clamp(2, 1000),
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = native_pty_system().openpty(size).context("open pty")?;
        Ok(PtyLaunch {
            manager: self,
            spec,
            pair,
            slot,
            _folder: folder,
        })
    }

    fn publish(
        &self,
        launch: PtyLaunch<'_>,
        program: Option<PathBuf>,
        env: Vec<(String, String)>,
    ) -> Result<Arc<PtySession>> {
        let _spawn = self.spawning.lock().unwrap_or_else(|p| p.into_inner());
        anyhow::ensure!(!self.slots.is_closed(), "The server is shutting down.");
        let id = uuid::Uuid::new_v4().to_string();
        let spec = &launch.spec;
        let locked_session = match &spec.kind {
            PtyKind::Codex {
                session_id: Some(s),
            } => {
                self.locks
                    .acquire(s, LockOwner::Pty(id.clone()))
                    .map_err(|owner| match owner {
                        LockOwner::Maintenance => {
                            anyhow!("This session is being archived or removed.")
                        }
                        LockOwner::Chat => {
                            anyhow!("This session is running in the chat view. Stop it first.")
                        }
                        LockOwner::Pty(_) => anyhow!("This session is already open in a terminal."),
                    })?;
                Some(s.clone())
            }
            _ => None,
        };
        let result = self.spawn_inner(&id, launch, program, env);
        if result.is_err()
            && let Some(s) = &locked_session
        {
            self.locks.release(s, &LockOwner::Pty(id.clone()));
        }
        result
    }

    fn spawn_inner(
        &self,
        id: &str,
        launch: PtyLaunch<'_>,
        program: Option<PathBuf>,
        env: Vec<(String, String)>,
    ) -> Result<Arc<PtySession>> {
        let PtyLaunch {
            spec,
            pair,
            slot,
            _folder,
            ..
        } = launch;
        let mut cmd = match &spec.kind {
            PtyKind::Codex { session_id } => {
                let bin = program.ok_or_else(|| anyhow!("The Codex CLI was not found."))?;
                let mut c = CommandBuilder::new(bin);
                if let Some(s) = session_id {
                    c.args(["resume", s.as_str()]);
                }
                c
            }
            PtyKind::Login => {
                let bin = program.ok_or_else(|| anyhow!("The Codex CLI was not found."))?;
                let mut c = CommandBuilder::new(bin);
                c.args(["login"]);
                c
            }
            PtyKind::AgyLogin => {
                let bin = program.ok_or_else(|| anyhow!("The Antigravity CLI was not found."))?;
                let mut c = CommandBuilder::new(bin);
                c.args(["login", "--no-browser"]);
                c
            }
            PtyKind::Shell => {
                let shell = env
                    .iter()
                    .find(|(k, _)| k == "SHELL")
                    .map(|(_, v)| v.clone())
                    .unwrap_or_else(|| "/bin/zsh".into());
                let mut c = CommandBuilder::new(shell);
                c.arg("-l");
                c
            }
        };
        cmd.env_clear();
        for (k, v) in &env {
            cmd.env(k, v);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        if !env.iter().any(|(k, _)| k == "LANG") {
            cmd.env("LANG", "en_US.UTF-8");
        }
        cmd.cwd(&spec.cwd);
        let mut reader = pair.master.try_clone_reader().map_err(|e| anyhow!("{e}"))?;
        let mut writer = pair.master.take_writer().map_err(|e| anyhow!("{e}"))?;
        let fd = pair
            .master
            .as_raw_fd()
            .ok_or_else(|| anyhow!("Terminal has no file descriptor."))?;
        let child = pair.slave.spawn_command(cmd).map_err(|e| anyhow!("{e}"))?;
        let pid = child.process_id().map(|p| p as i32);
        let mut child = UnclaimedChild(Some(child));
        drop(pair.slave);
        let (write_tx, write_rx) = mpsc::channel::<InputFrame>();
        let input_budget = Arc::new(Semaphore::new(WRITE_QUEUE));
        let budget = input_budget.clone();
        let (failed, _) = watch::channel(false);
        let failure = failed.clone();
        std::thread::Builder::new()
            .name(format!("pty-write-{id}"))
            .spawn(move || {
                while let Ok(frame) = write_rx.recv() {
                    if writer
                        .write_all(&frame.bytes)
                        .and_then(|()| writer.flush())
                        .is_err()
                    {
                        budget.close();
                        failure.send_replace(true);
                        break;
                    }
                }
            })?;
        let (out, _) = broadcast::channel(1024);
        let (exit_tx, _) = watch::channel(None);
        let (shutdown, close) = mpsc::sync_channel(1);
        let session = Arc::new(PtySession {
            id: id.to_owned(),
            kind: spec.kind.clone(),
            cwd: spec.cwd.clone(),
            pid,
            writer: write_tx,
            input_budget,
            finished_at: std::sync::OnceLock::new(),
            master: Mutex::new(pair.master),
            shutdown,
            failed,
            ended: AtomicBool::new(false),
            replay: Mutex::new(VecDeque::with_capacity(64 * 1024)),
            out,
            exit: exit_tx,
        });
        let s = session.clone();
        let output = std::thread::Builder::new()
            .name(format!("pty-read-{id}"))
            .spawn(move || {
                let mut buf = [0u8; 16 * 1024];
                let mut drain = None;
                while readable(fd, &s.ended, &mut drain) {
                    match reader.read(&mut buf) {
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let mut replay = s.replay.lock().unwrap_or_else(|p| p.into_inner());
                            replay.extend(&buf[..n]);
                            let overflow = replay.len().saturating_sub(REPLAY_BYTES);
                            replay.drain(..overflow);
                            let _ = s.out.send(Bytes::copy_from_slice(&buf[..n]));
                        }
                    }
                }
            })?;

        // Never signal exit (or release the lock) until the last chunk is in replay and broadcast.
        let s = session.clone();
        let locks = self.locks.clone();
        std::thread::Builder::new()
            .name(format!("pty-wait-{id}"))
            .spawn(move || {
                let code = wait_for_program(child.take(), close);
                s.ended.store(true, Ordering::Release);
                s.input_budget.close();
                if output.join().is_err() {
                    tracing::warn!(id = %s.id, "terminal output reader failed");
                }
                if let PtyKind::Codex {
                    session_id: Some(sid),
                } = &s.kind
                {
                    locks.release(sid, &LockOwner::Pty(s.id.clone()));
                }
                drop(slot);
                let _ = s.finished_at.set(Instant::now());
                s.exit.send_replace(Some(code));
            })?;
        self.ptys
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(id.to_owned(), session.clone());
        Ok(session)
    }

    /// Pids of live terminal programs (and their children), e.g. an interactive `codex`.
    pub fn own_pids(&self) -> std::collections::HashSet<i32> {
        let ptys = self.ptys.lock().unwrap_or_else(|p| p.into_inner());
        let mut out = std::collections::HashSet::new();
        for p in ptys.values().filter(|p| !p.exited()) {
            if let Some(pid) = p.pid {
                out.insert(pid);
                out.extend(crate::procutil::descendants(pid));
            }
        }
        out
    }

    pub async fn close(&self, id: &str) -> Result<()> {
        if let Some(session) = self.get(id) {
            let mut exit = session.exit.subscribe();
            // Concurrent closes share the same waiter and observe the same result.
            if !session.exited() {
                match session.shutdown.try_send(()) {
                    Ok(()) | Err(mpsc::TrySendError::Full(())) => {}
                    Err(mpsc::TrySendError::Disconnected(()))
                        if !session.ended.load(Ordering::Acquire) =>
                    {
                        anyhow::bail!(
                            "The terminal process could not be stopped. Try closing it again."
                        )
                    }
                    Err(_) => {}
                }
            }
            tokio::time::timeout(Duration::from_secs(4), exit.wait_for(Option::is_some))
                .await
                .context("The terminal hasn't finished closing. Try again.")?
                .context("The terminal did not confirm exit.")?;
            self.ptys
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(id);
        }
        Ok(())
    }

    pub fn running_count(&self) -> usize {
        self.ptys
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values()
            .filter(|p| !p.exited())
            .count()
    }

    pub async fn close_all(&self) {
        // A request may already have passed HTTP admission. Fence both new
        // reservations and in-flight launches before snapshotting the registry.
        {
            let _spawn = self.spawning.lock().unwrap_or_else(|p| p.into_inner());
            self.slots.close();
        }
        let ids: Vec<_> = self
            .ptys
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .keys()
            .cloned()
            .collect();
        futures_util::future::join_all(ids.into_iter().map(|id| async move {
            if let Err(e) = self.close(&id).await {
                tracing::warn!(%id,error=%e,"terminal did not confirm shutdown");
            }
        }))
        .await;
    }

    /// Retain a newly exited terminal long enough for its first attachment.
    pub fn prune(&self) {
        self.prune_at(Instant::now());
    }

    fn prune_at(&self, now: Instant) {
        self.ptys
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|_, p| {
                !p.exited()
                    || p.out.receiver_count() > 0
                    || p.finished_at
                        .get()
                        .is_none_or(|at| now.saturating_duration_since(*at) < REPLAY_RETENTION)
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn terminal_shutdown_fences_unpublished_launch() {
        let m = PtyManager::new(SessionLocks::default());
        let spec = || PtySpec {
            kind: PtyKind::Shell,
            cwd: std::env::temp_dir(),
            cols: 80,
            rows: 24,
        };
        let launch = m.reserve(spec()).unwrap();
        m.close_all().await;
        assert!(
            launch
                .spawn(None, vec![("SHELL".into(), "/usr/bin/false".into())])
                .is_err()
        );
        assert!(m.reserve(spec()).is_err());
        assert!(m.list().is_empty());
    }

    #[test]
    fn drain_stops_even_with_a_continuously_readable_fd() {
        use std::os::fd::AsRawFd;
        let (read, mut write) = std::os::unix::net::UnixStream::pair().unwrap();
        write.write_all(b"output").unwrap();
        let ended = AtomicBool::new(true);
        let mut drain = None;
        assert!(readable(read.as_raw_fd(), &ended, &mut drain));
        drain = Some(Instant::now() - EXIT_DRAIN);
        assert!(!readable(read.as_raw_fd(), &ended, &mut drain));
    }

    #[tokio::test]
    async fn shell_round_trip() {
        let m = PtyManager::new(SessionLocks::default());
        let env = vec![
            ("SHELL".to_owned(), "/bin/sh".to_owned()),
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
        ];
        let p = m
            .spawn(
                PtySpec {
                    kind: PtyKind::Shell,
                    cwd: std::env::temp_dir(),
                    cols: 80,
                    rows: 24,
                },
                None,
                env,
            )
            .unwrap();
        let (_, mut rx, mut exit) = p.subscribe();
        p.write(b"echo cui-$((40+2))\nexit\n").unwrap();
        let mut seen = String::new();
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        while !seen.contains("cui-42") && tokio::time::Instant::now() < deadline {
            if let Ok(Ok(chunk)) =
                tokio::time::timeout(std::time::Duration::from_millis(500), rx.recv()).await
            {
                seen.push_str(&String::from_utf8_lossy(&chunk));
            }
        }
        assert!(seen.contains("cui-42"), "output: {seen:?}");
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            exit.wait_for(|e| e.is_some()),
        )
        .await;
        assert!(p.exited());
    }

    #[tokio::test]
    async fn retains_exit_when_no_browser_is_attached() {
        let manager = PtyManager::new(SessionLocks::default());
        let shell = manager
            .spawn(
                PtySpec {
                    kind: PtyKind::Shell,
                    cwd: std::env::temp_dir(),
                    cols: 80,
                    rows: 24,
                },
                None,
                vec![
                    ("SHELL".into(), "/bin/sh".into()),
                    ("PATH".into(), "/usr/bin:/bin".into()),
                ],
            )
            .unwrap();
        shell.write(b"exit 7\n").unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(6), async {
            while !shell.exited() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        manager.prune();
        assert_eq!(manager.running_count(), 0);
        let (_, out, exit) = manager.get(&shell.id).unwrap().subscribe();
        assert_eq!(*exit.borrow(), Some(7));
        let later = Instant::now() + REPLAY_RETENTION;
        manager.prune_at(later);
        assert!(manager.get(&shell.id).is_some());
        drop(out);
        manager.prune_at(later);
        assert!(manager.get(&shell.id).is_none());
    }

    #[tokio::test]
    async fn closing_a_stubborn_process_waits_for_exit_output_and_session_release() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let cwd = root.path();
        let locks = SessionLocks::default();
        let manager = PtyManager::new(locks.clone());
        let exe = cwd.join("stubborn");
        std::fs::write(&exe,"#!/bin/sh\ntrap '' HUP TERM\nprintf ready > ready\n/bin/sleep 4\nprintf complete > finished\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
        let p = manager
            .spawn(
                PtySpec {
                    kind: PtyKind::Codex {
                        session_id: Some("temporary".into()),
                    },
                    cwd: cwd.to_owned(),
                    cols: 80,
                    rows: 24,
                },
                Some(exe),
                vec![
                    ("HOME".into(), cwd.display().to_string()),
                    ("PATH".into(), "/bin:/usr/bin".into()),
                ],
            )
            .unwrap();
        for _ in 0..160 {
            if cwd.join("ready").exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(cwd.join("ready").exists());
        let children = crate::procutil::descendants(p.pid.unwrap());
        let a = manager.close(&p.id);
        let b = async {
            tokio::time::sleep(Duration::from_millis(75)).await;
            assert!(manager.get(&p.id).is_some());
            assert!(locks.acquire("temporary", LockOwner::Chat).is_err());
            manager.close(&p.id).await
        };
        let (one, two) = tokio::join!(a, b);
        one.unwrap();
        two.unwrap();
        assert!(manager.get(&p.id).is_none());
        assert!(p.exited());
        assert!(!crate::procutil::is_alive(p.pid.unwrap()));
        assert!(!cwd.join("finished").exists());
        locks.acquire("temporary", LockOwner::Chat).unwrap();
        for pid in children {
            for _ in 0..100 {
                if !crate::procutil::is_alive(pid) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(!crate::procutil::is_alive(pid));
        }
    }

    #[test]
    fn terminal_and_chat_are_exclusive() {
        let locks = SessionLocks::default();
        locks.acquire("s1", LockOwner::Chat).unwrap();
        let m = PtyManager::new(locks);
        let err = m
            .spawn(
                PtySpec {
                    kind: PtyKind::Codex {
                        session_id: Some("s1".into()),
                    },
                    cwd: std::env::temp_dir(),
                    cols: 80,
                    rows: 24,
                },
                Some("/usr/bin/true".into()),
                vec![],
            )
            .err()
            .unwrap();
        assert!(err.to_string().contains("chat view"));
    }
}
