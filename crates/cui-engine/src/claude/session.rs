//! One live Codex app-server process, driven by an actor task.
//!
//! The actor exclusively owns the child's stdin/stdout/stderr. Clients talk to it through
//! `LiveSession` (a cheap handle): commands go over an mpsc channel, events come back through a
//! per-session event log with monotonically increasing `seq` numbers and a bounded ring buffer,
//! so a reconnecting client can replay what it missed (or get a full snapshot if too far behind).
//!
//! `seq` restarts at 1 for every process, so an event is identified by (`epoch`, `seq`), where
//! the epoch is the process start time (`SessionSnapshot::started_at`). A client resuming with a
//! `since` from an earlier process gets a snapshot instead of a replay with a hole in it.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cui_protocol::outbound::{self, Priority};
use cui_protocol::{CliKind, parse_line, unrecognized};
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, ChildStdin};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_util::codec::{FramedRead, LinesCodec, LinesCodecError};

use super::types::*;
use crate::procutil;
use crate::store::now_ms;

/// A single stdout line may carry a large tool result; beyond this it's skipped, not fatal.
pub const MAX_LINE_BYTES: usize = 128 * 1024 * 1024;
const RING_MAX_EVENTS: usize = 10_000;
const RING_MAX_BYTES: usize = 32 * 1024 * 1024;
const STDERR_TAIL_BYTES: usize = 64 * 1024;
const HOST_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const STOP_STDIN_GRACE: Duration = Duration::from_secs(5);
const STOP_TERM_GRACE: Duration = Duration::from_secs(3);
const INTERRUPT_GRACE: Duration = Duration::from_secs(2);
/// A session's name before Codex titles it: the start of its first message.
const FALLBACK_TITLE_CHARS: usize = 80;
/// The longest `stop()` can take: interrupt, close stdin, SIGTERM, then SIGKILL.
pub const STOP_WORST_CASE: Duration = INTERRUPT_GRACE
    .saturating_add(STOP_STDIN_GRACE)
    .saturating_add(STOP_TERM_GRACE);

pub type EventFrame = (u64, Arc<str>);

/// Result of subscribing to a session.
pub enum Subscription {
    /// Events after `since`, then live events (skip any with seq ≤ the last replayed one).
    Replay {
        backlog: Vec<EventFrame>,
        rx: broadcast::Receiver<EventFrame>,
    },
    /// `since` is older than the ring: start from this snapshot.
    Resync {
        snapshot: Box<SessionSnapshot>,
        rx: broadcast::Receiver<EventFrame>,
    },
}

struct EventLog {
    next_seq: u64,
    ring: VecDeque<EventFrame>,
    /// References into the bounded event log, without duplicating message data.
    records: VecDeque<EventFrame>,
    signals: VecDeque<EventFrame>,
    subagent_steps: VecDeque<(String, u32)>,
    bytes: usize,
    tx: broadcast::Sender<EventFrame>,
}

impl EventLog {
    fn remember(&mut self, seq: u64, event: &SessionEvent, payload: &Arc<str>) {
        match event {
            SessionEvent::Cli { message }
                if message["parent_tool_use_id"].is_null()
                    && matches!(message["type"].as_str(), Some("user" | "assistant")) =>
            {
                self.records.push_back((seq, payload.clone()));
            }
            SessionEvent::Cli { message }
                if matches!(message["type"].as_str(), Some("user" | "assistant")) =>
            {
                if let Some(id) = message["parent_tool_use_id"].as_str()
                    && (1..=256).contains(&id.len())
                {
                    // Keep just the count. A quick worker can finish before the
                    // browser's first snapshot, or well before it reconnects.
                    let prior = self
                        .subagent_steps
                        .iter()
                        .position(|(key, _)| key == id)
                        .and_then(|i| self.subagent_steps.remove(i))
                        .map_or(0, |(_, count)| count);
                    self.subagent_steps
                        .push_back((id.to_owned(), prior.saturating_add(1)));
                    if self.subagent_steps.len() > 256 {
                        self.subagent_steps.pop_front();
                    }
                }
            }
            SessionEvent::TurnResult { .. } | SessionEvent::Exited { .. } => self.records.clear(),
            SessionEvent::Cli { message }
                if message["type"] == "command_lifecycle"
                    && matches!(message["state"].as_str(), Some("cancelled" | "started")) =>
            {
                self.signals.push_back((seq, payload.clone()));
            }
            SessionEvent::Notice { level, .. } if level != "debug" => {
                self.signals.push_back((seq, payload.clone()));
            }
            _ => {}
        }
        let oldest = self.ring.front().map_or(self.next_seq, |f| f.0);
        for queue in [&mut self.records, &mut self.signals] {
            while queue.front().is_some_and(|f| f.0 < oldest) {
                queue.pop_front();
            }
        }
        while self.signals.len() > 64 {
            self.signals.pop_front();
        }
    }

    fn view(&self, mut snapshot: SessionSnapshot) -> (SessionSnapshot, Vec<EventFrame>) {
        if !self.subagent_steps.is_empty() {
            snapshot.subagent_steps = Some(self.subagent_steps.iter().cloned().collect());
        }
        (
            snapshot,
            self.records.iter().chain(&self.signals).cloned().collect(),
        )
    }
}

fn with_recent(mut snap: SessionSnapshot, frames: Vec<EventFrame>) -> SessionSnapshot {
    // Parse outside the log lock so rendering a large completed tool cannot
    // interrupt the actor's event publication.
    snap.recent = Some(
        frames
            .iter()
            .filter_map(|(seq, payload)| {
                let mut event: Value = serde_json::from_str(payload).ok()?;
                event["seq"] = json!(seq);
                Some(event)
            })
            .collect(),
    );
    snap
}

pub(crate) struct Shared {
    log: Mutex<EventLog>,
    snapshot: Mutex<SessionSnapshot>,
    /// Accepted by the server but not yet visible in snapshot.queue.
    mailbox_sends: AtomicUsize,
    pending_mode: AtomicBool,
    /// Serializes acceptance, including reserved sends, with conditional shutdown.
    activity: Mutex<u64>,
    bridge_busy: AtomicBool,
    subscribers: AtomicUsize,
    last_activity: AtomicI64,
}

impl Shared {
    fn idle(&self, cutoff: Option<i64>) -> bool {
        cutoff.is_none_or(|limit| {
            self.subscribers.load(Ordering::Acquire) == 0
                && self.last_activity.load(Ordering::Acquire) < limit
        }) && self.snapshot.lock().is_ok_and(|s| {
            self.mailbox_sends.load(Ordering::Acquire) == 0
                && !self.bridge_busy.load(Ordering::Acquire)
                && s.state == RunState::Idle
                && s.turn_started_at.is_none()
                && s.queue.is_empty()
                && s.pending.is_empty()
                && s.inflight.is_empty()
        })
    }

    fn close_commands(&self, inbox: &mut mpsc::Receiver<Cmd>, check: Option<IdleCheck>) -> bool {
        let activity = self.activity.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(check) = check
            && (check.activity != *activity || !inbox.is_empty() || !self.idle(check.cutoff))
        {
            return false;
        }
        inbox.close();
        true
    }

    /// Mutates the snapshot and appends the event atomically (log lock → snapshot lock), so a
    /// resync snapshot always matches the log position it is paired with.
    fn emit(&self, event: SessionEvent, mutate: impl FnOnce(&mut SessionSnapshot)) {
        let payload: Arc<str> = match serde_json::to_string(&event) {
            Ok(s) => s.into(),
            Err(e) => {
                tracing::error!(error = %e, "failed to serialize session event");
                return;
            }
        };
        let mut log = self.log.lock().unwrap_or_else(|p| p.into_inner());
        let seq = log.next_seq;
        log.next_seq += 1;
        {
            let mut snap = self.snapshot.lock().unwrap_or_else(|p| p.into_inner());
            mutate(&mut snap);
            snap.last_seq = seq;
        }
        log.bytes += payload.len();
        log.ring.push_back((seq, payload.clone()));
        while log.ring.len() > RING_MAX_EVENTS || log.bytes > RING_MAX_BYTES {
            match log.ring.pop_front() {
                Some((_, p)) => log.bytes -= p.len(),
                None => break,
            }
        }
        log.remember(seq, &event, &payload);
        let _ = log.tx.send((seq, payload));
        self.last_activity.store(now_ms(), Ordering::Relaxed);
    }

    fn snapshot(&self) -> SessionSnapshot {
        self.snapshot
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn update_snapshot(&self, f: impl FnOnce(&mut SessionSnapshot)) {
        let mut snap = self.snapshot.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut snap);
    }

    fn queue_message(&self, message: QueuedMessage) {
        self.update_snapshot(|s| s.queue.push(message));
        self.mailbox_sends.fetch_sub(1, Ordering::Release);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct IdleCheck {
    activity: u64,
    // The idle reaper also needs an unwatched session older than its cutoff.
    cutoff: Option<i64>,
}

enum Cmd {
    Send {
        uuid: String,
        team: Option<crate::team::TeamOptions>,
        content: Value,
        priority: Option<Priority>,
        preview: String,
    },
    Request {
        subtype: String,
        body: Value,
        reply: oneshot::Sender<Result<Value, String>>,
    },
    Answer {
        id: String,
        response: Value,
        by: Option<String>,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Stop {
        idle: Option<IdleCheck>,
        reply: oneshot::Sender<bool>,
    },
}

/// Handle to a live session. Cloning is cheap.
#[derive(Clone)]
pub struct LiveSession {
    pub id: String,
    pub pid: i32,
    /// Start time of this process (ms); `seq` numbers are only comparable within one epoch.
    pub epoch: i64,
    native: bool,
    has_codex: bool,
    cmd: mpsc::Sender<Cmd>,
    shared: Arc<Shared>,
}

/// RAII subscriber count (used by the idle reaper).
pub struct SubscriberGuard(Arc<Shared>);
impl Drop for SubscriberGuard {
    fn drop(&mut self) {
        self.0.subscribers.fetch_sub(1, Ordering::Relaxed);
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("the session process has exited")]
    Exited,
    #[error("{0}")]
    Cli(String),
    #[error("timed out waiting for the CLI")]
    Timeout,
}

impl LiveSession {
    pub(super) fn idle_for_update(&self) -> bool {
        self.shared.idle(None)
    }

    pub(crate) fn idle_check(&self, cutoff: Option<i64>) -> Option<IdleCheck> {
        let activity = self.shared.activity.lock().ok()?;
        (!self.cmd.is_closed() && self.shared.idle(cutoff)).then_some(IdleCheck {
            activity: *activity,
            cutoff,
        })
    }

    /// Account for detached tools and subagents owned by this private
    /// app-server process. Never guess that a truncated or invalid reply is idle.
    pub(super) async fn background_idle_for_update(&self) -> bool {
        if !self.has_codex {
            return true; // Standalone Antigravity and the offline fixture have no Codex app-server.
        }
        let Ok(loaded) = self.request("update_loaded_threads", json!({})).await else {
            return false;
        };
        let Some(ids) = loaded["data"].as_array() else {
            return false;
        };
        if loaded.get("nextCursor") != Some(&Value::Null) || !ids.iter().any(|id| id == &self.id) {
            return false;
        }
        for id in ids {
            if id.as_str().is_none_or(str::is_empty) {
                return false;
            }
            let params = json!({"threadId":id});
            let Ok(state) = self.request("update_thread_state", params.clone()).await else {
                return false;
            };
            if &state["thread"]["id"] != id || state["thread"]["status"]["type"] != "idle" {
                return false;
            }
            let Ok(terms) = self.request("update_terminals", params).await else {
                return false;
            };
            if terms.get("nextCursor") != Some(&Value::Null)
                || !terms["data"].as_array().is_some_and(Vec::is_empty)
            {
                return false;
            }
        }
        true
    }

    pub(crate) fn standalone_agy(&self) -> bool {
        self.native && !self.has_codex
    }

    /// Only hand off if no new work arrived while checking background activity.
    pub async fn hand_off_to_terminal(&self) -> bool {
        if self.standalone_agy() {
            return false;
        }
        self.release_if_idle().await
    }

    pub async fn release_if_idle(&self) -> bool {
        let Some(check) = self.idle_check(None) else {
            return false;
        };
        self.stop_if_idle(check).await
    }

    pub fn snapshot(&self) -> SessionSnapshot {
        self.shared.snapshot()
    }

    pub(super) fn cwd(&self) -> String {
        self.shared
            .snapshot
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .cwd
            .clone()
    }

    /// The ordinary snapshot is also used by status, idle and update checks.
    /// Only a chat view needs the active turn's records.
    pub fn view_snapshot(&self) -> SessionSnapshot {
        let (snap, frames) = {
            let log = self.shared.log.lock().unwrap_or_else(|p| p.into_inner());
            log.view(self.shared.snapshot())
        };
        with_recent(snap, frames)
    }

    pub fn subscribers(&self) -> usize {
        self.shared.subscribers.load(Ordering::Relaxed)
    }

    pub fn last_activity_ms(&self) -> i64 {
        self.shared.last_activity.load(Ordering::Relaxed)
    }

    /// `since`: the last `seq` the client has, from `epoch`. `Some(0)` means "from this
    /// process's first event" and needs no epoch; any other `since` from another (or an unknown)
    /// epoch gets a snapshot.
    pub fn subscribe(
        &self,
        since: Option<u64>,
        epoch: Option<i64>,
    ) -> (Subscription, SubscriberGuard) {
        self.subscribe_inner(since, epoch, false)
    }

    /// Transcript pages and event streams are separate reads. If events
    /// arrived during the read, a view needs a new cut at the live tail.
    /// Replaying the old prefix could append rows older than the page.
    pub fn subscribe_view(
        &self,
        since: Option<u64>,
        epoch: Option<i64>,
    ) -> (Subscription, SubscriberGuard) {
        self.subscribe_inner(since, epoch, true)
    }

    fn subscribe_inner(
        &self,
        since: Option<u64>,
        epoch: Option<i64>,
        view: bool,
    ) -> (Subscription, SubscriberGuard) {
        {
            let mut generation = self
                .shared
                .activity
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            *generation = generation.wrapping_add(1);
            self.shared.subscribers.fetch_add(1, Ordering::Release);
        }
        let guard = SubscriberGuard(self.shared.clone());
        let log = self.shared.log.lock().unwrap_or_else(|p| p.into_inner());
        let rx = log.tx.subscribe();
        let oldest = log.ring.front().map(|(s, _)| *s).unwrap_or(log.next_seq);
        let same_process = since == Some(0) || epoch == Some(self.epoch);
        let sub = match since {
            // Everything after `since` is still in the ring.
            Some(s)
                if same_process
                    && s.saturating_add(1) >= oldest
                    && s < log.next_seq
                    && (!view || (epoch == Some(self.epoch) && s + 1 == log.next_seq)) =>
            {
                let backlog = log
                    .ring
                    .iter()
                    .filter(|(seq, _)| *seq > s)
                    .cloned()
                    .collect();
                Subscription::Replay { backlog, rx }
            }
            _ => {
                let (snapshot, frames) = log.view(self.shared.snapshot());
                drop(log);
                return (
                    Subscription::Resync {
                        snapshot: Box::new(with_recent(snapshot, frames)),
                        rx,
                    },
                    guard,
                );
            }
        };
        drop(log);
        (sub, guard)
    }

    /// Sends a user message. `uuid` is chosen by the caller and echoed by the CLI.
    pub async fn send(
        &self,
        uuid: String,
        content: Value,
        priority: Option<Priority>,
        preview: String,
    ) -> Result<(), SessionError> {
        self.send_with_team(uuid, content, priority, preview, None)
            .await
    }

    pub async fn send_with_team(
        &self,
        uuid: String,
        content: Value,
        priority: Option<Priority>,
        preview: String,
        team: Option<crate::team::TeamOptions>,
    ) -> Result<(), SessionError> {
        if let Some(options) = &team {
            if !self.native {
                return Err(SessionError::Cli(
                    "Agent teams require the native Codex CLI.".into(),
                ));
            }
            options
                .validate()
                .map_err(|e| SessionError::Cli(e.to_string()))?;
        }
        self.submit(Cmd::Send {
            uuid,
            team,
            content,
            priority,
            preview,
        })
        .await
    }

    async fn submit(&self, cmd: Cmd) -> Result<(), SessionError> {
        let permit = self.cmd.reserve().await.map_err(|_| SessionError::Exited)?;
        let mut generation = self
            .shared
            .activity
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        // Closing an mpsc receiver does not invalidate outstanding permits.
        if self.cmd.is_closed() {
            return Err(SessionError::Exited);
        }
        if !matches!(&cmd, Cmd::Request {subtype,..}
            if matches!(subtype.as_str(), "update_loaded_threads"|"update_thread_state"|"update_terminals"))
        {
            *generation = generation.wrapping_add(1);
        }
        // Standalone mode changes wait inside the actor. A prompt must
        // not sit in that mailbox and silently inherit the previous mode.
        if self.native
            && !self.has_codex
            && matches!(&cmd,Cmd::Request{subtype,..} if subtype=="set_permission_mode")
            && self.shared.pending_mode.swap(true, Ordering::AcqRel)
        {
            return Err(SessionError::Cli(
                "Wait for the current permission change.".into(),
            ));
        }
        if matches!(cmd, Cmd::Send { .. }) {
            if self.shared.pending_mode.load(Ordering::Acquire) {
                return Err(SessionError::Cli(
                    "Wait for the permission change before sending.".into(),
                ));
            }
            self.shared.mailbox_sends.fetch_add(1, Ordering::Release);
        }
        permit.send(cmd);
        Ok(())
    }

    /// Sends a host control request (`interrupt`, `set_permission_mode`, …) and awaits the reply.
    pub async fn request(&self, subtype: &str, body: Value) -> Result<Value, SessionError> {
        let (tx, rx) = oneshot::channel();
        self.submit(Cmd::Request {
            subtype: subtype.to_owned(),
            body,
            reply: tx,
        })
        .await?;
        match rx.await {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(e)) if e == "timeout" => Err(SessionError::Timeout),
            Ok(Err(e)) => Err(SessionError::Cli(e)),
            Err(_) => Err(SessionError::Exited),
        }
    }

    /// Answers a pending input (permission/question/plan) with the `can_use_tool` reply body.
    pub async fn answer(
        &self,
        id: &str,
        response: Value,
        by: Option<String>,
    ) -> Result<(), SessionError> {
        let (tx, rx) = oneshot::channel();
        self.submit(Cmd::Answer {
            id: id.to_owned(),
            response,
            by,
            reply: tx,
        })
        .await?;
        rx.await
            .map_err(|_| SessionError::Exited)?
            .map_err(SessionError::Cli)
    }

    /// Graceful stop: interrupt, close stdin, then terminate the process tree.
    pub async fn stop(&self) {
        let (tx, rx) = oneshot::channel();
        if self
            .cmd
            .send(Cmd::Stop {
                idle: None,
                reply: tx,
            })
            .await
            .is_ok()
        {
            let _ = rx.await;
        }
    }

    /// Stop only the same actor, in the same idle interval observed by the caller.
    pub(crate) async fn stop_if_idle(&self, check: IdleCheck) -> bool {
        if !matches!(
            tokio::time::timeout(Duration::from_secs(4), self.background_idle_for_update()).await,
            Ok(true)
        ) {
            return false;
        }
        let (tx, rx) = oneshot::channel();
        self.cmd
            .send(Cmd::Stop {
                idle: Some(check),
                reply: tx,
            })
            .await
            .is_ok()
            && rx.await.unwrap_or(false)
    }

    pub fn is_closed(&self) -> bool {
        self.cmd.is_closed()
    }
}

/// Callbacks from the actor to its owner (the manager).
pub(crate) trait SessionObserver: Send + Sync + 'static {
    fn status_changed(&self, status: LiveStatus);
    fn exited(&self, session_id: &str, pid: i32);
}

pub(crate) enum EngineBridge {
    Codex(Box<super::codex::Bridge>),
    Agy(Box<super::agy::standalone::StandaloneBridge>),
}

impl EngineBridge {
    fn is_codex(&self) -> bool {
        matches!(self, Self::Codex(_))
    }

    fn busy_for_update(&self) -> bool {
        match self {
            Self::Codex(b) => b.busy_for_update(),
            Self::Agy(b) => b.busy_for_update(),
        }
    }

    async fn client(&mut self, line: &str) -> Vec<super::codex::Effect> {
        match self {
            Self::Codex(b) => b.client(line).await,
            Self::Agy(b) => b.client(line).await,
        }
    }

    async fn receive(&mut self, line: &str) -> anyhow::Result<Vec<super::codex::Effect>> {
        match self {
            Self::Codex(b) => b.receive(line).await,
            Self::Agy(_) => Ok(vec![]),
        }
    }

    async fn team_update(&mut self, update: crate::team::Update) -> Vec<super::codex::Effect> {
        match self {
            Self::Codex(b) => b.team_update(update).await,
            Self::Agy(b) => b.team_update(update).await,
        }
    }

    async fn agy_event(&mut self, event: super::agy::AgyEvent) -> Vec<super::codex::Effect> {
        match self {
            Self::Codex(b) => b.agy_event(event).await,
            Self::Agy(b) => b.handle_agy_event(event).await,
        }
    }

    fn cancel_team_job(&mut self) {
        match self {
            Self::Codex(b) => b.cancel_team_job(),
            Self::Agy(b) => b.cancel_team_job(),
        }
    }

    async fn team_exit(&mut self, stopping: bool) -> Vec<super::codex::Effect> {
        match self {
            Self::Codex(b) => b.team_exit(stopping).await,
            Self::Agy(b) => {
                b.shutdown().await;
                vec![]
            }
        }
    }

    fn expire(&mut self, id: &str) -> bool {
        match self {
            Self::Codex(b) => b.expire(id),
            Self::Agy(_) => false,
        }
    }

    async fn shutdown(&mut self) {
        match self {
            Self::Codex(b) => b.shutdown().await,
            Self::Agy(b) => b.shutdown().await,
        }
    }
}

async fn next_bridge_event(bridge: &mut Option<EngineBridge>) -> super::codex::BridgeEvent {
    match bridge.as_mut() {
        Some(EngineBridge::Codex(b)) => super::codex::next_event(b).await,
        Some(EngineBridge::Agy(b)) => b.next_event().await,
        None => std::future::pending().await,
    }
}

pub(crate) struct SpawnedChild {
    pub resumed: bool,
    pub child: Option<Child>,
    pub stdout: Option<super::codex::Output>,
    pub bridge: Option<EngineBridge>,
    pub pid: i32,
    pub session_id: String,
    pub cwd: String,
}

fn initial_shared(session_id: &str, cwd: &str, now: i64) -> Arc<Shared> {
    let (tx, _) = broadcast::channel(4096);
    Arc::new(Shared {
        log: Mutex::new(EventLog {
            next_seq: 1,
            ring: VecDeque::new(),
            records: VecDeque::new(),
            signals: VecDeque::new(),
            subagent_steps: VecDeque::new(),
            bytes: 0,
            tx,
        }),
        snapshot: Mutex::new(SessionSnapshot {
            session_id: session_id.to_owned(),
            team: None,
            cwd: cwd.to_owned(),
            state: RunState::Starting,
            permission_mode: None,
            model: None,
            title: None,
            pending: Vec::new(),
            queue: Vec::new(),
            inflight: Vec::new(),
            recent: None,
            subagent_steps: None,
            init: None,
            capabilities: None,
            cli_version: None,
            last_result: None,
            last_seq: 0,
            started_at: now,
            turn_started_at: None,
            exit: None,
        }),
        mailbox_sends: AtomicUsize::new(0),
        pending_mode: AtomicBool::new(false),
        activity: Mutex::new(0),
        bridge_busy: AtomicBool::new(false),
        subscribers: AtomicUsize::new(0),
        last_activity: AtomicI64::new(now),
    })
}

/// Starts the actor for an already spawned child. Returns the handle.
pub(crate) fn start_actor(
    spawned: SpawnedChild,
    observer: Arc<dyn SessionObserver>,
) -> anyhow::Result<LiveSession> {
    let SpawnedChild {
        resumed,
        mut child,
        stdout,
        bridge,
        pid,
        session_id,
        cwd,
    } = spawned;
    let stdin = match child.as_mut() {
        Some(c) => Some(
            c.stdin
                .take()
                .ok_or_else(|| anyhow::anyhow!("child has no stdin"))?,
        ),
        None => None,
    };
    let stderr = match child.as_mut() {
        Some(c) => Some(FramedRead::new(
            c.stderr
                .take()
                .ok_or_else(|| anyhow::anyhow!("child has no stderr"))?,
            LinesCodec::new_with_max_length(64 * 1024),
        )),
        None => None,
    };
    let now = now_ms();
    let shared = initial_shared(&session_id, &cwd, now);
    let native = bridge.is_some();
    let has_codex = bridge.as_ref().is_some_and(EngineBridge::is_codex);
    let (cmd_tx, cmd_rx) = mpsc::channel(256);
    let actor = Actor {
        session_id: session_id.clone(),
        cwd,
        pid,
        shared: shared.clone(),
        observer,
        stdin,
        bridge,
        child,
        host_requests: HashMap::new(),
        request_tokens: HashMap::new(),
        next_request: 0,
        turn_active: false,
        initialized: false,
        stopping: false,
        stop_waiters: Vec::new(),
        stderr_tail: VecDeque::new(),
        stderr_bytes: 0,
        first_prompt: None,
        resumed,
    };
    tokio::spawn(actor.run(cmd_rx, stdout, stderr));
    Ok(LiveSession {
        id: session_id,
        pid,
        native,
        has_codex,
        // Same value as `SessionSnapshot::started_at`.
        epoch: now,
        cmd: cmd_tx,
        shared,
    })
}

struct Actor {
    session_id: String,
    cwd: String,
    pid: i32,
    shared: Arc<Shared>,
    observer: Arc<dyn SessionObserver>,
    stdin: Option<ChildStdin>,
    bridge: Option<EngineBridge>,
    child: Option<Child>,
    host_requests: HashMap<String, (oneshot::Sender<Result<Value, String>>, tokio::time::Instant)>,
    /// Raw provider IDs can repeat on later turns and after reconnection.
    /// Only the fresh per-card token is accepted from a browser.
    request_tokens: HashMap<String, String>,
    next_request: u64,
    turn_active: bool,
    initialized: bool,
    stopping: bool,
    stop_waiters: Vec<oneshot::Sender<bool>>,
    stderr_tail: VecDeque<String>,
    stderr_bytes: usize,
    /// A resumed session already has its original title in the history index.
    resumed: bool,
    /// The first message sent here, as a name until Codex titles the session.
    first_prompt: Option<String>,
}

impl Actor {
    async fn run(
        mut self,
        mut cmd_rx: mpsc::Receiver<Cmd>,
        mut stdout: Option<FramedRead<tokio::process::ChildStdout, LinesCodec>>,
        mut stderr: Option<FramedRead<tokio::process::ChildStderr, LinesCodec>>,
    ) {
        // Ask for commands/models/account right away.
        self.host_request("initialize", json!({}), None).await;
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        let mut stdout_done = stdout.is_none();
        let mut stderr_done = stderr.is_none();
        let has_child = self.child.is_some();
        let mut exit_status: Option<std::process::ExitStatus> = None;
        let mut stop_deadline: Option<(tokio::time::Instant, Vec<i32>)> = None;
        let mut cmds_open = true;

        loop {
            if exit_status.is_some() && stdout_done {
                break;
            }
            tokio::select! {
                event = next_bridge_event(&mut self.bridge), if !self.stopping && exit_status.is_none() => {
                    if let Some(bridge) = &mut self.bridge {
                        let effects = match event {
                            super::codex::BridgeEvent::Team(update) => {
                                bridge.team_update(*update).await
                            }
                            super::codex::BridgeEvent::Agy(ev) => bridge.agy_event(ev).await,
                        };
                        self.dispatch(effects).await;
                    }
                }
                line = async { stdout.as_mut().unwrap().next().await }, if !stdout_done => match line {
                    Some(Ok(line)) => self.on_stdout(&line).await,
                    Some(Err(LinesCodecError::MaxLineLengthExceeded)) => {
                        self.notice("error", "Codex sent an oversized message. Stopping to avoid losing an approval.");
                        if let Some(c) = &mut self.child {
                            let _ = c.start_kill();
                        }
                    }
                    Some(Err(LinesCodecError::Io(e))) => {
                        tracing::warn!(session = %self.session_id, error = %e, "stdout read error");
                        stdout_done = true;
                    }
                    None => stdout_done = true,
                },
                line = async { stderr.as_mut().unwrap().next().await }, if !stderr_done => match line {
                    Some(Ok(line)) => self.on_stderr(line),
                    Some(Err(_)) => {}
                    None => stderr_done = true,
                },
                cmd = cmd_rx.recv(), if cmds_open => match cmd {
                    Some(Cmd::Stop { reply, idle }) => {
                        if (idle.is_some() && (self.turn_active || !self.host_requests.is_empty()
                            || self.bridge.as_ref().is_some_and(EngineBridge::busy_for_update)))
                            || !self.shared.close_commands(&mut cmd_rx, idle)
                        {
                            let _ = reply.send(false);
                            continue;
                        }
                        self.stop_waiters.push(reply);
                        cmds_open=false;
                        if stop_deadline.is_none() {
                            stop_deadline = Some(self.begin_stop(stdout.as_mut()).await);
                            if !has_child {
                                if let Some(b) = &mut self.bridge {
                                    b.shutdown().await;
                                }
                                exit_status = Some(std::os::unix::process::ExitStatusExt::from_raw(0));
                            }
                        }
                    }
                    Some(cmd) => self.on_cmd(cmd).await,
                    None => {
                        // Every handle was dropped: shut down.
                        cmds_open = false;
                        if stop_deadline.is_none() {
                            stop_deadline = Some(self.begin_stop(stdout.as_mut()).await);
                            if !has_child {
                                if let Some(b) = &mut self.bridge {
                                    b.shutdown().await;
                                }
                                exit_status = Some(std::os::unix::process::ExitStatusExt::from_raw(0));
                            }
                        }
                    }
                },
                status = async { self.child.as_mut().unwrap().wait().await }, if has_child && exit_status.is_none() => {
                    self.shared.close_commands(&mut cmd_rx, None);
                    cmds_open=false;
                    if let Some(bridge) = &mut self.bridge {
                        bridge.cancel_team_job();
                    }
                    exit_status = Some(status.unwrap_or_else(|_| std::os::unix::process::ExitStatusExt::from_raw(1)));
                    // Give stdout a moment to drain after exit.
                    if !stdout_done && let Some(out) = &mut stdout {
                        let drain = tokio::time::timeout(Duration::from_secs(2), async {
                            while let Some(Ok(line)) = out.next().await {
                                self.on_stdout(&line).await;
                            }
                        });
                        let _ = drain.await;
                        stdout_done = true;
                    }
                }
                _ = tick.tick() => {
                    self.expire_host_requests();
                    if let Some(EngineBridge::Codex(bridge)) = &mut self.bridge {
                        let mut effects=bridge.expire_workspace_save(false).await;
                        effects.extend(bridge.settle_steering(false).await);
                        if !effects.is_empty() {
                            self.dispatch(effects).await;
                        }
                    }
                    if let Some(EngineBridge::Agy(bridge)) = &mut self.bridge
                        && bridge.retry_history()
                    {
                        self.shared.bridge_busy.store(bridge.busy_for_update(), Ordering::Release);
                        self.notice("info", "Conversation history saved.");
                    }
                    if has_child
                        && let Some((deadline, descendants)) = &stop_deadline
                        && tokio::time::Instant::now() >= *deadline
                        && exit_status.is_none()
                    {
                        let descendants = descendants.clone();
                        let pid = self.pid;
                        // Escalate without blocking the loop.
                        tokio::spawn(async move { procutil::terminate_tree(pid, &descendants, STOP_TERM_GRACE).await });
                        stop_deadline = Some((tokio::time::Instant::now() + Duration::from_secs(3600), Vec::new()));
                    }
                }
            }
        }

        // Codex is gone: refuse new commands now (their senders get `Exited`, so the server can
        // resume the session instead of queueing into a dead actor), and answer the ones already
        // queued rather than dropping them silently.
        self.shared.close_commands(&mut cmd_rx, None);
        if let Some(bridge) = &mut self.bridge {
            let effects = bridge.team_exit(self.stopping).await;
            self.dispatch(effects).await;
        }
        let mut undelivered: Vec<String> = self
            .shared
            .snapshot()
            .queue
            .into_iter()
            .map(|m| m.preview)
            .collect();
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                Cmd::Send { preview, .. } => undelivered.push(preview),
                Cmd::Request { reply, .. } => {
                    let _ = reply.send(Err("the session process has exited".into()));
                }
                Cmd::Answer { reply, .. } => {
                    let _ = reply.send(Err("the session process has exited".into()));
                }
                Cmd::Stop { reply, .. } => self.stop_waiters.push(reply),
            }
        }
        if !undelivered.is_empty() {
            let quoted: Vec<String> = undelivered.iter().map(|p| format!("“{p}”")).collect();
            self.notice(
                "warning",
                &format!(
                    "Codex stopped with unconfirmed messages {}. Check the transcript before resending.",
                    quoted.join(", ")
                ),
            );
        }

        // The crash reason is usually the last thing written to stderr: drain it before reporting.
        if !stderr_done && let Some(err_stream) = &mut stderr {
            let _ = tokio::time::timeout(Duration::from_millis(500), async {
                while let Some(Ok(line)) = err_stream.next().await {
                    self.on_stderr(line);
                }
            })
            .await;
        }
        // Kill stragglers that left the process group (background shells, MCP servers).
        if self.pid > 0 {
            let leftovers = procutil::descendants(self.pid);
            if !leftovers.is_empty() {
                procutil::terminate_tree(self.pid, &leftovers, STOP_TERM_GRACE).await;
            }
        }
        for (_, (reply, _)) in self.host_requests.drain() {
            let _ = reply.send(Err("the session process has exited".into()));
        }
        let status =
            exit_status.unwrap_or_else(|| std::os::unix::process::ExitStatusExt::from_raw(0));
        use std::os::unix::process::ExitStatusExt;
        let exit = ExitInfo {
            code: status.code(),
            signal: status.signal(),
            expected: self.stopping,
            stderr_tail: self
                .stderr_tail
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join("\n"),
        };
        if !self.stopping {
            tracing::warn!(session = %self.session_id, code = ?exit.code, signal = ?exit.signal, "Codex exited unexpectedly");
        }
        self.shared
            .emit(SessionEvent::Exited { exit: exit.clone() }, |s| {
                s.state = RunState::Exited;
                s.pending.clear();
                s.queue.clear();
                s.inflight.clear();
                s.exit = Some(exit);
            });
        self.publish_status();
        self.observer.exited(&self.session_id, self.pid);
        for w in self.stop_waiters.drain(..) {
            let _ = w.send(true);
        }
    }

    async fn write_line(&mut self, line: String) -> bool {
        if let Some(b) = &mut self.bridge {
            let effects = b.client(&line).await;
            self.dispatch(effects).await
        } else {
            self.write_wire(&line).await
        }
    }

    async fn dispatch(&mut self, effects: Vec<super::codex::Effect>) -> bool {
        use super::codex::Effect;
        for effect in effects {
            match effect {
                Effect::QueuedCorrection { uuid, preview } => {
                    self.shared.update_snapshot(|s| {
                        s.queue.insert(
                            0,
                            QueuedMessage {
                                uuid,
                                preview,
                                state: "queued".into(),
                            },
                        )
                    });
                    self.emit_queue();
                }
                Effect::Wire(message) => {
                    if !self.write_wire(&message.to_string()).await {
                        if let Some(c) = &mut self.child {
                            let _ = c.start_kill();
                        }
                        return false;
                    }
                }
                Effect::Ui(message) => Box::pin(self.normalized(&message.to_string())).await,
                Effect::Team(run) => {
                    let snapshot = (*run).clone();
                    self.shared
                        .emit(SessionEvent::Team { run }, |s| s.team = Some(snapshot));
                }
                Effect::Error(message) | Effect::AnswerRejected(message) => {
                    self.notice("error", &message)
                }
            }
        }
        self.shared.bridge_busy.store(
            self.bridge
                .as_ref()
                .is_some_and(EngineBridge::busy_for_update),
            Ordering::Release,
        );
        true
    }

    async fn write_wire(&mut self, line: &str) -> bool {
        let Some(stdin) = self.stdin.as_mut() else {
            return false;
        };
        let ok = tokio::time::timeout(Duration::from_secs(10), async {
            stdin.write_all(line.as_bytes()).await?;
            stdin.write_all(b"\n").await?;
            stdin.flush().await
        })
        .await
        .unwrap_or_else(|_| Err(std::io::ErrorKind::TimedOut.into()));
        if let Err(e) = ok {
            tracing::warn!(session = %self.session_id, error = %e, "write to Codex stdin failed");
            self.stdin = None;
            return false;
        }
        true
    }

    async fn host_request(
        &mut self,
        subtype: &str,
        body: Value,
        reply: Option<oneshot::Sender<Result<Value, String>>>,
    ) {
        self.next_request += 1;
        let id = format!("cui_{}", self.next_request);
        let line = outbound::control_request(&id, subtype, body);
        let (tx, rx) = oneshot::channel();
        self.host_requests.insert(
            id.clone(),
            (tx, tokio::time::Instant::now() + HOST_REQUEST_TIMEOUT),
        );
        if !self.write_line(line).await
            && let Some((tx, _)) = self.host_requests.remove(&id)
        {
            let _ = tx.send(Err("the session process has exited".into()));
        }
        match reply {
            Some(reply) => {
                tokio::spawn(async move {
                    let res = rx
                        .await
                        .unwrap_or_else(|_| Err("the session process has exited".into()));
                    let _ = reply.send(res);
                });
            }
            None if subtype == "initialize" => {
                // Handled when the response arrives (see on_control_response).
                drop(rx);
            }
            None => drop(rx),
        }
    }

    fn expire_host_requests(&mut self) {
        let now = tokio::time::Instant::now();
        let expired: Vec<String> = self
            .host_requests
            .iter()
            .filter(|(_, (_, d))| *d <= now)
            .map(|(k, _)| k.clone())
            .collect();
        for id in expired {
            if self.bridge.as_mut().is_some_and(|b| b.expire(&id)) {
                self.stdin = None;
                self.notice("error","Codex did not confirm the session settings change. The session has been stopped.");
                if let Some(c) = &mut self.child {
                    let _ = c.start_kill();
                }
            }
            if let Some((tx, _)) = self.host_requests.remove(&id) {
                let _ = tx.send(Err("timeout".into()));
            }
        }
    }

    async fn on_cmd(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Send {
                uuid,
                team,
                content,
                priority,
                preview,
            } => {
                if !self.resumed
                    && self.first_prompt.is_none()
                    && self.shared.snapshot().title.is_none()
                {
                    let line = preview
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("")
                        .trim();
                    if !line.is_empty() && !line.starts_with('/') {
                        self.first_prompt = Some(line.chars().take(FALLBACK_TITLE_CHARS).collect());
                        self.publish_status();
                    }
                }
                let queued = QueuedMessage {
                    uuid: uuid.clone(),
                    preview,
                    state: "sending".into(),
                };
                self.shared.queue_message(queued);
                self.emit_queue();
                let mut line = outbound::user_message(&uuid, content, priority);
                if let Some(options) = team {
                    let mut frame: Value =
                        serde_json::from_str(&line).expect("serialized user message");
                    frame["team"] = json!(options);
                    line = frame.to_string();
                }
                if !self.write_line(line).await {
                    self.notice(
                        "error",
                        "Could not send the message: the CLI is not running.",
                    );
                    self.shared
                        .update_snapshot(|s| s.queue.retain(|q| q.uuid != uuid));
                    self.emit_queue();
                }
            }
            Cmd::Request {
                subtype,
                body,
                reply,
            } => {
                self.host_request(&subtype, body, Some(reply)).await;
                if subtype == "set_permission_mode" {
                    self.shared.pending_mode.store(false, Ordering::Release);
                }
            }
            Cmd::Answer {
                id,
                response,
                by,
                reply,
            } => {
                let pending = self.shared.snapshot().pending.iter().any(|p| p.id == id);
                if !pending {
                    let _ =
                        reply.send(Err("This request was already answered or withdrawn.".into()));
                    return;
                }
                let outcome = response
                    .get("behavior")
                    .and_then(Value::as_str)
                    .unwrap_or("answered")
                    .to_owned();
                let provider_id = self
                    .request_tokens
                    .iter()
                    .find_map(|(raw, token)| (token == &id).then(|| raw.clone()))
                    .unwrap_or_else(|| id.clone());
                let line = outbound::control_success(&provider_id, response);
                let ok = if let Some(bridge) = &mut self.bridge {
                    let effects = bridge.client(&line).await;
                    if let Some(reason) = effects.iter().find_map(|e| match e {
                        super::codex::Effect::AnswerRejected(reason) => Some(reason.clone()),
                        _ => None,
                    }) {
                        let _ = reply.send(Err(reason));
                        return;
                    }
                    self.dispatch(effects).await
                } else {
                    self.write_wire(&line).await
                };
                if !ok {
                    let _ = reply.send(Err("the session process has exited".into()));
                    return;
                }
                self.request_tokens.remove(&provider_id);
                self.shared.emit(
                    SessionEvent::InputResolved {
                        id: id.clone(),
                        outcome,
                        by,
                    },
                    |s| s.pending.retain(|p| p.id != id),
                );
                self.refresh_state();
                let _ = reply.send(Ok(()));
            }
            Cmd::Stop { .. } => unreachable!("handled in run loop"),
        }
    }

    /// Starts the stop sequence; returns the escalation deadline and the descendants to kill.
    async fn begin_stop(
        &mut self,
        stdout: Option<&mut super::codex::Output>,
    ) -> (tokio::time::Instant, Vec<i32>) {
        let deadline = tokio::time::Instant::now() + INTERRUPT_GRACE;
        self.stopping = true;
        if let Some(bridge) = &mut self.bridge {
            bridge.cancel_team_job();
        }
        self.shared
            .update_snapshot(|s| s.state = RunState::Stopping);
        self.emit_state();
        let pending = |actor: &Self| matches!(&actor.bridge, Some(EngineBridge::Codex(b)) if b.workspace_save_pending());
        if self.turn_active && !pending(self) {
            self.host_request("interrupt", json!({"cancel_queued": true}), None)
                .await;
        }
        // Flush a mixed workspace while the native thread can still accept
        // its final history RPC. Standalone shutdown writes its own JSONL.
        if let Some(EngineBridge::Codex(bridge)) = &mut self.bridge
            && let Some(effects) = bridge.finish_agy_for_stop().await
        {
            self.dispatch(effects).await;
        } else if self.turn_active
            && !pending(self)
            && !matches!(self.bridge, Some(EngineBridge::Agy(_)))
        {
            tokio::time::sleep(INTERRUPT_GRACE.min(Duration::from_millis(500))).await;
        }
        // Codex can abandon a queued thread/inject_items on EOF. A successful
        // write to its pipe does not imply a committed rollout. Keep reading
        // acknowledgements within the existing interrupt grace period.
        if let Some(out) = stdout {
            while pending(self) && tokio::time::Instant::now() < deadline {
                let Ok(Some(Ok(line))) = tokio::time::timeout_at(deadline, out.next()).await else {
                    break;
                };
                self.on_stdout(&line).await;
            }
        }
        if let Some(EngineBridge::Codex(b)) = &mut self.bridge
            && b.workspace_save_pending()
        {
            let effects = b.expire_workspace_save(true).await;
            self.dispatch(effects).await;
        }
        let descendants = if self.pid > 0 {
            procutil::descendants(self.pid)
        } else {
            Vec::new()
        };
        // Closing stdin lets the CLI finish writing its transcript and exit on its own.
        self.stdin = None;
        (tokio::time::Instant::now() + STOP_STDIN_GRACE, descendants)
    }

    fn on_stderr(&mut self, line: String) {
        self.stderr_bytes += line.len();
        self.stderr_tail.push_back(line);
        while self.stderr_bytes > STDERR_TAIL_BYTES {
            match self.stderr_tail.pop_front() {
                Some(l) => self.stderr_bytes -= l.len(),
                None => break,
            }
        }
    }

    async fn on_stdout(&mut self, line: &str) {
        if let Some(b) = &mut self.bridge {
            match b.receive(line).await {
                Ok(effects) => {
                    self.dispatch(effects).await;
                }
                Err(e) => {
                    self.notice("error", &format!("Stopped an invalid Codex stream: {e}"));
                    if let Some(c) = &mut self.child {
                        let _ = c.start_kill();
                    }
                }
            }
        } else {
            self.normalized(line).await;
        }
    }

    async fn normalized(&mut self, line: &str) {
        if line.trim().is_empty() {
            return;
        }
        let parsed = match parse_line(line) {
            Ok(p) => p,
            Err(_) => {
                tracing::debug!(session = %self.session_id, "non-JSON stdout line");
                return;
            }
        };
        if let Some(kind) = unrecognized(&parsed.raw, &parsed.kind) {
            super::drift::record(kind);
        }
        match parsed.kind {
            CliKind::ControlRequest {
                request_id,
                subtype,
                request,
            } => self.on_cli_request(request_id, &subtype, request).await,
            CliKind::ControlResponse { request_id, result } => {
                // Unknown ids are the CLI echoing our own replies: ignore.
                if let Some((tx, _)) = self.host_requests.remove(&request_id) {
                    if !self.initialized {
                        if let Ok(caps) = &result {
                            if caps.get("commands").is_some() {
                                self.initialized = true;
                                let caps = caps.clone();
                                self.shared.emit(
                                    SessionEvent::Capabilities {
                                        capabilities: caps.clone(),
                                    },
                                    |s| s.capabilities = Some(caps),
                                );
                                self.refresh_state();
                            }
                        } else if let Err(e) = &result {
                            tracing::warn!(session = %self.session_id, error = %e, "initialize failed");
                            self.initialized = true;
                            self.refresh_state();
                        }
                    }
                    let _ = tx.send(result);
                }
            }
            CliKind::ControlCancel { request_id } => {
                let request_id = self
                    .request_tokens
                    .remove(&request_id)
                    .unwrap_or(request_id);
                let was_pending = self
                    .shared
                    .snapshot()
                    .pending
                    .iter()
                    .any(|p| p.id == request_id);
                if was_pending {
                    self.shared.emit(
                        SessionEvent::InputResolved {
                            id: request_id.clone(),
                            outcome: "withdrawn".into(),
                            by: None,
                        },
                        |s| s.pending.retain(|p| p.id != request_id),
                    );
                    self.refresh_state();
                }
            }
            CliKind::KeepAlive => {}
            kind => self.on_message(kind, parsed.raw),
        }
    }

    fn on_message(&mut self, kind: CliKind, raw: Value) {
        let mut state_changed = false;
        let mut queue_changed = false;
        let mut turn_result: Option<TurnResult> = None;
        match &kind {
            CliKind::SystemInit(init) => {
                let (model, mode, version) = (
                    init.model.clone(),
                    init.permission_mode.clone(),
                    init.claude_code_version.clone(),
                );
                let raw_init = raw.clone();
                self.shared.update_snapshot(|s| {
                    s.init = Some(raw_init);
                    if model.is_some() {
                        s.model = model;
                    }
                    if mode.is_some() {
                        s.permission_mode = mode;
                    }
                    if version.is_some() {
                        s.cli_version = version;
                    }
                });
                state_changed = true;
            }
            CliKind::Status {
                status,
                permission_mode,
            } => {
                if let Some(mode) = permission_mode.clone() {
                    self.shared
                        .update_snapshot(|s| s.permission_mode = Some(mode));
                    state_changed = true;
                }
                if status.as_deref() == Some("requesting") && !self.turn_active {
                    self.start_turn();
                    state_changed = true;
                }
            }
            CliKind::TitleChanged { title } => {
                let t = title.clone();
                self.shared.update_snapshot(|s| s.title = Some(t));
                state_changed = true;
            }
            CliKind::CommandLifecycle {
                command_uuid,
                state,
            } => {
                let id = command_uuid.clone();
                match state.as_str() {
                    "queued" => self.shared.update_snapshot(|s| {
                        if let Some(q) = s.queue.iter_mut().find(|q| q.uuid == id) {
                            q.state = "queued".into();
                        }
                    }),
                    "started" => {
                        // Expose the turn before removing the message, even
                        // between the actor's individual snapshot writes.
                        if !self.turn_active {
                            self.start_turn();
                            state_changed = true;
                        }
                        self.shared
                            .update_snapshot(|s| s.queue.retain(|q| q.uuid != id));
                    }
                    _ => self
                        .shared
                        .update_snapshot(|s| s.queue.retain(|q| q.uuid != id)),
                }
                queue_changed = true;
            }
            CliKind::Result(info) => {
                self.turn_active = false;
                turn_result = Some(TurnResult {
                    subtype: info.subtype.clone(),
                    is_error: info.is_error,
                    total_cost_usd: info.total_cost_usd,
                    duration_ms: info.duration_ms,
                    num_turns: info.num_turns,
                });
                state_changed = true;
            }
            _ => {}
        }
        // Track the assistant message being streamed so a reconnecting client can rebuild it.
        let is_stream = matches!(kind, CliKind::StreamEvent { .. });
        let stream_type = match &kind {
            CliKind::StreamEvent {
                event_type,
                parent_tool_use_id: None,
            } => Some(event_type.clone()),
            _ => None,
        };
        let raw_for_inflight = if is_stream { Some(raw.clone()) } else { None };
        self.shared.emit(SessionEvent::Cli { message: raw }, |s| {
            match stream_type.as_deref() {
                Some("message_start") => {
                    s.inflight.clear();
                    s.inflight.extend(raw_for_inflight);
                }
                Some("message_stop") => s.inflight.clear(),
                Some(_) => {
                    if !s.inflight.is_empty() {
                        s.inflight.extend(raw_for_inflight);
                    }
                }
                None => {}
            }
        });
        if let Some(result) = turn_result {
            let r = result.clone();
            self.shared.emit(SessionEvent::TurnResult { result }, |s| {
                s.last_result = Some(r);
                s.turn_started_at = None;
                s.inflight.clear();
            });
        }
        if queue_changed {
            self.emit_queue();
        }
        if state_changed {
            self.refresh_state();
        }
    }

    fn start_turn(&mut self) {
        self.turn_active = true;
        let now = now_ms();
        self.shared.update_snapshot(|s| {
            s.turn_started_at = Some(now);
            if s.team.as_ref().is_some_and(|r| r.finished_at.is_some()) {
                s.team = None;
            }
        });
    }

    async fn on_cli_request(&mut self, request_id: String, subtype: &str, request: Value) {
        match subtype {
            "can_use_tool" => {
                let request_id = if self.bridge.is_some()
                    && let Some((prefix, _)) = request_id.split_once(':')
                    && matches!(prefix, "agy" | "rpc" | "plan")
                {
                    let token = format!("{prefix}:{}", uuid::Uuid::new_v4());
                    if let Some(old) = self.request_tokens.insert(request_id, token.clone()) {
                        self.shared.emit(
                            SessionEvent::InputResolved {
                                id: old.clone(),
                                outcome: "withdrawn".into(),
                                by: None,
                            },
                            |s| s.pending.retain(|p| p.id != old),
                        );
                    }
                    token
                } else {
                    request_id
                };
                let tool_name = request
                    .get("tool_name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let kind = match tool_name.as_str() {
                    "AskUserQuestion" => InputKind::Question,
                    "ExitPlanMode" => InputKind::Plan,
                    _ => InputKind::Permission,
                };
                let s = |k: &str| request.get(k).and_then(Value::as_str).map(str::to_owned);
                let input = PendingInput {
                    id: request_id.clone(),
                    kind,
                    tool_name,
                    display_name: s("display_name"),
                    description: s("description").or_else(|| s("title")),
                    input: request.get("input").cloned().unwrap_or(Value::Null),
                    tool_use_id: s("tool_use_id"),
                    suggestions: request
                        .get("permission_suggestions")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default(),
                    allow_once: request.get("allow_once").and_then(Value::as_bool),
                    blocked_path: s("blocked_path"),
                    decision_reason: s("decision_reason").or_else(|| {
                        request
                            .get("decision_reason")
                            .filter(|v| !v.is_null())
                            .map(|v| v.to_string())
                    }),
                    agent_id: s("agent_id"),
                    created_at: now_ms(),
                };
                let p = input.clone();
                self.shared.emit(
                    SessionEvent::InputRequested {
                        input: Box::new(input),
                    },
                    |snap| {
                        snap.pending.retain(|x| x.id != p.id);
                        snap.pending.push(p);
                    },
                );
                self.refresh_state();
            }
            // MCP elicitation forms arrive in M2; decline so the server isn't left waiting.
            "elicitation" => {
                self.write_line(outbound::control_success(
                    &request_id,
                    json!({"action": "decline"}),
                ))
                .await;
                self.notice(
                    "info",
                    "An MCP server asked for input; ExUI declined it (not supported yet).",
                );
            }
            other => {
                tracing::debug!(session = %self.session_id, subtype = other, "unsupported CLI request");
                self.write_line(outbound::control_error(
                    &request_id,
                    &format!("ExUI does not support '{other}'"),
                ))
                .await;
            }
        }
    }

    fn compute_state(&self, s: &SessionSnapshot) -> RunState {
        if s.state == RunState::Exited {
            RunState::Exited
        } else if self.stopping {
            RunState::Stopping
        } else if !s.pending.is_empty() {
            RunState::AwaitingInput
        } else if self.turn_active {
            RunState::Running
        } else if self.initialized || s.init.is_some() {
            RunState::Idle
        } else {
            RunState::Starting
        }
    }

    fn refresh_state(&mut self) {
        let snap = self.shared.snapshot();
        let state = self.compute_state(&snap);
        self.shared.update_snapshot(|s| s.state = state);
        self.emit_state();
    }

    fn emit_state(&mut self) {
        let s = self.shared.snapshot();
        self.shared.emit(
            SessionEvent::State {
                state: s.state,
                permission_mode: s.permission_mode.clone(),
                model: s.model.clone(),
                title: s.title.clone(),
                turn_started_at: s.turn_started_at,
            },
            |_| {},
        );
        self.publish_status();
    }

    fn publish_status(&self) {
        let s = self.shared.snapshot();
        self.observer.status_changed(LiveStatus {
            session_id: self.session_id.clone(),
            cwd: self.cwd.clone(),
            state: s.state,
            title: s.title.or_else(|| self.first_prompt.clone()),
            pending: s.pending.len(),
            epoch: s.started_at,
            transition: s.last_seq,
            first_request: s.pending.first().map(|p| (p.id.clone(), p.created_at)),
            kind: "chat".into(),
        });
    }

    fn emit_queue(&mut self) {
        let queue = self.shared.snapshot().queue;
        self.shared.emit(SessionEvent::Queue { queue }, |_| {});
    }

    fn notice(&self, level: &str, message: &str) {
        self.shared.emit(
            SessionEvent::Notice {
                level: level.into(),
                message: message.into(),
            },
            |_| {},
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> (LiveSession, mpsc::Receiver<Cmd>) {
        let (cmd, inbox) = mpsc::channel(1);
        let live = LiveSession {
            id: "chat".into(),
            pid: 0,
            epoch: 1,
            native: true,
            has_codex: true,
            cmd,
            shared: initial_shared("chat", "/tmp", 1),
        };
        (live, inbox)
    }

    #[test]
    fn view_cuts_over_before_replaying_rows_older_than_the_transcript_page() {
        let (live, _) = session();
        let initial = live.view_snapshot();
        for i in 1..=151 {
            live.shared.emit(
                SessionEvent::Cli {
                    message: json!({"type":"user","uuid":format!("u{i}")}),
                },
                |_| {},
            );
        }
        let (Subscription::Resync { snapshot, mut rx }, _guard) =
            live.subscribe_view(Some(initial.last_seq), Some(initial.started_at))
        else {
            panic!()
        };
        assert_eq!(snapshot.last_seq, 151);
        let rows = snapshot.recent.unwrap();
        assert_eq!(rows[0]["seq"], 1);
        assert_eq!(rows[150]["message"]["uuid"], "u151");
        assert!(rx.try_recv().is_err());
        live.shared.emit(
            SessionEvent::Notice {
                level: "error".into(),
                message: "denied".into(),
            },
            |_| {},
        );
        assert_eq!(rx.try_recv().unwrap().0, 152);
        let snap = live.view_snapshot();
        assert_eq!(snap.recent.unwrap().last().unwrap()["seq"], 152);
        let (Subscription::Replay { backlog, .. }, _) =
            live.subscribe_view(Some(152), Some(live.epoch))
        else {
            panic!()
        };
        assert!(backlog.is_empty());
    }

    #[test]
    fn completed_worker_counts_survive_a_snapshot_without_exposing_nested_messages() {
        let (live, _) = session();
        let step = |id: &str, kind: &str| SessionEvent::Cli {
            message: json!({"type":kind, "parent_tool_use_id":id, "message":"private step"}),
        };
        for kind in [
            "assistant",
            "user",
            "stream_event",
            "assistant",
            "assistant",
        ] {
            live.shared.emit(step("parent", kind), |_| {});
        }
        live.shared.emit(
            SessionEvent::TurnResult {
                result: TurnResult {
                    subtype: "success".into(),
                    ..Default::default()
                },
            },
            |_| {},
        );
        let snap = live.view_snapshot();
        assert!(snap.recent.unwrap().is_empty());
        assert_eq!(snap.last_seq, 6);
        assert_eq!(snap.subagent_steps.as_ref().unwrap()["parent"], 4);
        let (Subscription::Resync { snapshot, .. }, _) = live.subscribe_view(None, None) else {
            panic!()
        };
        assert_eq!(snapshot.subagent_steps, snap.subagent_steps);
        assert!(live.snapshot().subagent_steps.is_none());
        for i in 0..256 {
            live.shared.emit(step(&i.to_string(), "assistant"), |_| {});
        }
        let recent = live.view_snapshot().subagent_steps.unwrap();
        assert_eq!(recent.len(), 256);
        assert!(!recent.contains_key("parent"));
    }

    #[test]
    fn resync_pairs_a_single_cursor_with_active_turn_rows_and_draft() {
        let (live, _) = session();
        let row = |id: &str| SessionEvent::Cli {
            message: json!({"type":"user","uuid":id}),
        };
        live.shared.emit(row("old"), |_| {});
        live.shared.emit(
            SessionEvent::TurnResult {
                result: TurnResult {
                    subtype: "success".into(),
                    ..Default::default()
                },
            },
            |_| {},
        );
        live.shared.emit(row("active"), |_| {});
        live.shared.emit(
            SessionEvent::Cli {
                message: json!({"type":"stream_event"}),
            },
            |s| s.inflight.push(json!({"event":"B"})),
        );
        let snap = live.view_snapshot();
        assert_eq!(snap.last_seq, 4);
        assert_eq!(snap.inflight.len(), 1);
        assert_eq!(snap.recent.as_ref().unwrap().len(), 1);
        assert_eq!(
            snap.recent.as_ref().unwrap()[0]["message"]["uuid"],
            "active"
        );
        let (Subscription::Resync { snapshot, .. }, _) = live.subscribe(None, None) else {
            panic!()
        };
        assert_eq!(snapshot.recent, snap.recent);
        live.shared.emit(row("later"), |_| {});
        let (Subscription::Replay { backlog, .. }, _) =
            live.subscribe(Some(snap.last_seq), Some(snap.started_at))
        else {
            panic!()
        };
        assert_eq!(backlog.len(), 1);
        assert_eq!(backlog[0].0, 5);
    }

    #[tokio::test]
    async fn mcp_reload_skips_standalone_busy_and_other_projects_and_reports_each_failure() {
        let (mut standalone, mut standalone_rx) = session();
        standalone.has_codex = false;
        let (busy, mut busy_rx) = session();
        let (outside, mut outside_rx) = session();
        let (mut broken, mut broken_rx) = session();
        let (ok, mut ok_rx) = session();
        broken.id = "first".into();
        for live in [&standalone, &broken, &outside, &ok] {
            live.shared.update_snapshot(|s| s.state = RunState::Idle);
        }
        outside
            .shared
            .update_snapshot(|s| s.cwd = "/elsewhere".into());
        busy.shared.update_snapshot(|s| s.state = RunState::Running);
        let reply = tokio::spawn(async move {
            let Some(Cmd::Request {
                subtype,
                reply: fail,
                ..
            }) = broken_rx.recv().await
            else {
                panic!()
            };
            assert_eq!(subtype, "mcp_reconnect");
            // Hold the first response until the second has actually started.
            let Some(Cmd::Request {
                subtype,
                reply: success,
                ..
            }) = ok_rx.recv().await
            else {
                panic!()
            };
            assert_eq!(subtype, "mcp_reconnect");
            success.send(Ok(json!({}))).unwrap();
            fail.send(Err("refused".into())).unwrap();
        });
        let report = tokio::time::timeout(
            Duration::from_secs(2),
            crate::control::mcp::reload_idle(
                vec![standalone, busy, outside, broken, ok],
                Some(std::path::Path::new("/tmp")),
            ),
        )
        .await
        .unwrap();
        reply.await.unwrap();
        assert_eq!(report.reloaded, 1);
        assert_eq!(report.failed, vec!["first"]);
        assert!(standalone_rx.try_recv().is_err());
        assert!(busy_rx.try_recv().is_err());
        assert!(outside_rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn update_checks_all_threads_and_requires_confirmed_empty_terminal_lists() {
        for (status, child_terminals, expected) in [
            ("idle", json!({"data": [],"nextCursor":null}), true),
            ("active", json!({"data":[],"nextCursor":null}), false),
            (
                "idle",
                json!({"data":[{"processId":"1"}],"nextCursor":null}),
                false,
            ),
            ("idle", json!({"data":[],"nextCursor":"more"}), false),
            ("idle", json!({}), false),
        ] {
            let (live, mut inbox) = session();
            let actor = tokio::spawn(async move {
                while let Some(Cmd::Request {
                    subtype,
                    body,
                    reply,
                }) = inbox.recv().await
                {
                    let child = body["threadId"] == "agent";
                    let value = match subtype.as_str() {
                        "update_loaded_threads" => {
                            json!({"data":["chat","agent"],"nextCursor":null})
                        }
                        "update_thread_state" => {
                            json!({"thread":{"id":body["threadId"],"status":{"type":if child {status} else {"idle"}}}})
                        }
                        "update_terminals" if child => child_terminals.clone(),
                        "update_terminals" => json!({"data":[],"nextCursor":null}),
                        _ => panic!("unexpected request"),
                    };
                    reply.send(Ok(value)).unwrap();
                }
            });
            assert_eq!(live.background_idle_for_update().await, expected);
            drop(live);
            actor.await.unwrap();
        }
    }

    #[tokio::test]
    async fn idle_cleanup_rechecks_subscribers_and_mailbox_before_closing() {
        let (live, mut inbox) = session();
        live.shared.update_snapshot(|s| s.state = RunState::Idle);
        let idle = live.idle_check(Some(2)).unwrap();
        let keep = live.idle_check(None).unwrap();
        let guard = live.subscribe(None, None);
        assert!(!live.shared.close_commands(&mut inbox, Some(idle)));
        assert!(!live.shared.close_commands(&mut inbox, Some(keep)));
        drop(guard);
        assert!(!live.shared.close_commands(&mut inbox, Some(idle)));
        let check = live.idle_check(None).unwrap();
        live.send("id".into(), json!("hello"), None, "hello".into())
            .await
            .unwrap();
        assert!(!live.shared.close_commands(&mut inbox, Some(check)));
        let Some(Cmd::Send { .. }) = inbox.recv().await else {
            panic!("lost accepted turn")
        };
        assert!(live.idle_check(None).is_none());
        live.shared.mailbox_sends.store(0, Ordering::Release);
        let idle = live.idle_check(Some(2)).unwrap();
        live.shared.last_activity.store(3, Ordering::Relaxed);
        assert!(!live.shared.close_commands(&mut inbox, Some(idle)));
        assert!(
            live.shared
                .close_commands(&mut inbox, live.idle_check(Some(4)))
        );
        assert!(
            live.send("late".into(), json!("late"), None, "late".into())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn update_waits_for_accepted_messages_even_before_actor_receives_them() {
        let (live, mut inbox) = session();
        for state in [
            RunState::Starting,
            RunState::Running,
            RunState::AwaitingInput,
            RunState::Stopping,
        ] {
            live.shared.update_snapshot(|s| s.state = state);
            assert!(!live.idle_for_update());
        }
        live.shared.update_snapshot(|s| s.state = RunState::Idle);
        assert!(live.idle_for_update());
        live.send("m".into(), json!("test"), None, "test".into())
            .await
            .unwrap();
        assert!(!live.idle_for_update());
        let Some(Cmd::Send { uuid, preview, .. }) = inbox.recv().await else {
            panic!("expected send")
        };
        assert!(!live.idle_for_update());
        live.shared.queue_message(QueuedMessage {
            uuid,
            preview,
            state: "sending".into(),
        });
        assert!(!live.idle_for_update());
        live.shared.update_snapshot(|s| {
            s.queue.clear();
            s.turn_started_at = Some(2);
        });
        assert!(!live.idle_for_update());
        live.shared.update_snapshot(|s| s.turn_started_at = None);
        assert!(live.idle_for_update());
        drop(inbox);
        assert!(
            live.send("m2".into(), json!("x"), None, "x".into())
                .await
                .is_err()
        );
        assert!(live.idle_for_update());
    }
}
