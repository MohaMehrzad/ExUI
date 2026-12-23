//! Real terminals (xterm.js on the client): the interactive `codex` TUI for full CLI parity,
//! `codex login`, or a login shell. Output is kept in a 1 MB replay buffer so a reconnecting
//! client can redraw.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};

use anyhow::{Context, Result, anyhow};
use bytes::Bytes;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, watch};
use ts_rs::TS;

use crate::locks::{LockOwner, SessionLocks};

const REPLAY_BYTES: usize = 1024 * 1024;
const MAX_PTYS: usize = 16;
/// Input chunks waiting for the program to read them. Typing never comes close; a program that
/// stops reading while you paste a lot fills it, and further input is refused instead of blocking.
const WRITE_QUEUE: usize = 1024;

#[derive(Debug, Clone, Serialize, Deserialize, TS, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export)]
pub enum PtyKind {
    /// Interactive Codex; resumes `session_id` when given.
    Codex { session_id: Option<String> },
    /// `codex login`.
    Login,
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
    writer: mpsc::SyncSender<Vec<u8>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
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
        match self.writer.try_send(data.to_vec()) {
            Ok(()) => Ok(()),
            Err(mpsc::TrySendError::Full(_)) => Err(anyhow!(
                "The terminal isn't reading input right now; some input was dropped."
            )),
            Err(mpsc::TrySendError::Disconnected(_)) => Err(anyhow!("The terminal has closed.")),
        }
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

    pub fn kill(&self) {
        let _ = self.killer.lock().unwrap_or_else(|p| p.into_inner()).kill();
    }

    pub fn exited(&self) -> bool {
        self.exit.borrow().is_some()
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
    ptys: Arc<Mutex<HashMap<String, Arc<PtySession>>>>,
    locks: SessionLocks,
}

impl PtyManager {
    pub fn new(locks: SessionLocks) -> Self {
        Self {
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
        claude_bin: Option<PathBuf>,
        env: Vec<(String, String)>,
    ) -> Result<Arc<PtySession>> {
        {
            let ptys = self.ptys.lock().unwrap_or_else(|p| p.into_inner());
            if ptys.values().filter(|p| !p.exited()).count() >= MAX_PTYS {
                anyhow::bail!("Too many open terminals ({MAX_PTYS}). Close one first.");
            }
        }
        let id = uuid::Uuid::new_v4().to_string();
        let locked_session = match &spec.kind {
            PtyKind::Codex {
                session_id: Some(s),
            } => {
                self.locks
                    .acquire(s, LockOwner::Pty(id.clone()))
                    .map_err(|owner| match owner {
                        LockOwner::Chat => {
                            anyhow!("This session is running in the chat view. Stop it first.")
                        }
                        LockOwner::Pty(_) => anyhow!("This session is already open in a terminal."),
                    })?;
                Some(s.clone())
            }
            _ => None,
        };
        let result = self.spawn_inner(&id, spec, claude_bin, env);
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
        spec: PtySpec,
        claude_bin: Option<PathBuf>,
        env: Vec<(String, String)>,
    ) -> Result<Arc<PtySession>> {
        let size = PtySize {
            rows: spec.rows.clamp(2, 500),
            cols: spec.cols.clamp(2, 1000),
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = native_pty_system().openpty(size).context("open pty")?;
        let mut cmd = match &spec.kind {
            PtyKind::Codex { session_id } => {
                let bin = claude_bin.ok_or_else(|| anyhow!("The Codex CLI was not found."))?;
                let mut c = CommandBuilder::new(bin);
                if let Some(s) = session_id {
                    c.args(["resume", s.as_str()]);
                }
                c
            }
            PtyKind::Login => {
                let bin = claude_bin.ok_or_else(|| anyhow!("The Codex CLI was not found."))?;
                let mut c = CommandBuilder::new(bin);
                c.args(["login"]);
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
        let mut child = pair.slave.spawn_command(cmd).map_err(|e| anyhow!("{e}"))?;
        let pid = child.process_id().map(|p| p as i32);
        drop(pair.slave);
        let killer = child.clone_killer();
        let mut reader = pair.master.try_clone_reader().map_err(|e| anyhow!("{e}"))?;
        let mut writer = pair.master.take_writer().map_err(|e| anyhow!("{e}"))?;
        // Writer thread: queued input → PTY. Ends when the session (the sender) is dropped or the
        // program's side closes.
        let (write_tx, write_rx) = mpsc::sync_channel::<Vec<u8>>(WRITE_QUEUE);
        std::thread::Builder::new()
            .name(format!("pty-write-{id}"))
            .spawn(move || {
                while let Ok(chunk) = write_rx.recv() {
                    if writer
                        .write_all(&chunk)
                        .and_then(|()| writer.flush())
                        .is_err()
                    {
                        break;
                    }
                }
            })?;
        let (out, _) = broadcast::channel(1024);
        let (exit_tx, _) = watch::channel(None);
        let session = Arc::new(PtySession {
            id: id.to_owned(),
            kind: spec.kind.clone(),
            cwd: spec.cwd.clone(),
            pid,
            writer: write_tx,
            master: Mutex::new(pair.master),
            killer: Mutex::new(killer),
            replay: Mutex::new(VecDeque::with_capacity(64 * 1024)),
            out,
            exit: exit_tx,
        });
        self.ptys
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(id.to_owned(), session.clone());

        // Reader thread: PTY output → replay buffer + subscribers.
        let s = session.clone();
        std::thread::Builder::new()
            .name(format!("pty-read-{id}"))
            .spawn(move || {
                let mut buf = [0u8; 16 * 1024];
                loop {
                    match reader.read(&mut buf) {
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

        // Waiter thread: exit status, then release the session lock.
        let s = session.clone();
        let locks = self.locks.clone();
        std::thread::Builder::new()
            .name(format!("pty-wait-{id}"))
            .spawn(move || {
                let code = child.wait().map(|st| st.exit_code() as i32).unwrap_or(-1);
                s.exit.send_replace(Some(code));
                if let PtyKind::Codex {
                    session_id: Some(sid),
                } = &s.kind
                {
                    locks.release(sid, &LockOwner::Pty(s.id.clone()));
                }
            })?;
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

    pub fn close(&self, id: &str) {
        if let Some(p) = self
            .ptys
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(id)
        {
            p.kill();
        }
    }

    pub fn close_all(&self) {
        let all: Vec<Arc<PtySession>> = self
            .ptys
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .drain()
            .map(|(_, v)| v)
            .collect();
        for p in all {
            p.kill();
        }
    }

    /// Drops exited terminals nobody is attached to.
    pub fn prune(&self) {
        self.ptys
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|_, p| !p.exited() || p.out.receiver_count() > 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let (_, _, exit) = shell.subscribe();
        assert_eq!(*exit.borrow(), Some(7));
        manager.prune();
        assert!(manager.get(&shell.id).is_none());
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
