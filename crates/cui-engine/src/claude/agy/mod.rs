//! Native Google Antigravity (`agy acp --stdio`) persistent session runtime.
//!
//! Runs `agy` as a first-class peer to `codex app-server --stdio` over JSON-RPC 2.0:
//! - Persistent process & ACP session per chat (`session/new` / `session/load`)
//! - Live token-by-token streaming (`agent_message_chunk`, `agent_thought_chunk`)
//! - Native workspace tools (`run_command`, `read_file`, `edit_file`, `write_file`, search, MCP, skills)
//! - Native inline base64 images
//! - Interactive permission prompts (`session/request_permission` <-> ExUI Allow / Always / Deny)
//! - Instant in-session Gemini <-> Claude switching (`session/set_model`) with full native history
//! - Exact file diff capture for ExUI's Changes panel and Rewind checkpoints

pub mod diff;
pub mod standalone;
pub mod transcript;
pub mod translate;

use crate::claude::continuity::{CommandSummary, FileChangeSummary};
use crate::claude::rewind::WorkspaceEdits;
use crate::claude::session::MAX_LINE_BYTES;
use crate::team::ImageAttachment;
use anyhow::{Context, Result, bail, ensure};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::task::JoinHandle;
use tokio_util::codec::{FramedRead, LinesCodec};
use translate::{
    PendingPermission, extract_command_summary, extract_edits, extract_tool_output,
    map_mode_to_acp, normalize_tool, tool_result_frame, tool_use_frame, translate_permission,
};

const ACP_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(45);
// A stuck stdin blocks the session actor, including Stop. A partially
// written JSON-RPC frame cannot safely be retried on this transport.
const ACP_WRITE_TIMEOUT: Duration = Duration::from_secs(3);
const ACP_CONTROL_TIMEOUT: Duration = Duration::from_secs(20);
const STDERR_TAIL_LIMIT: usize = 16 * 1024;

#[derive(Debug)]
pub enum AgyEvent {
    /// Normalized ExUI UI frame (`stream_event`, `assistant`, `user`, `control_request`, `system`).
    Ui(Value),
    /// Commit both halves before publishing the completed operation.
    Tools {
        turn: String,
        records: Vec<Value>,
        edits: Option<WorkspaceEdits>,
    },
    /// Context / token usage update from ACP `usage_update`.
    UsageUpdated(Value),
    /// Session title emitted by ACP `session_info_update`.
    TitleChanged(String),
    /// Active `session/prompt` finished (normally, cancelled, or errored).
    TurnCompleted(Box<AgyTurnOutcome>),
    /// Underlying `agy acp` process exited or stdout closed.
    Exited { error: Option<String> },
}

#[derive(Debug, Clone)]
pub struct AgyTurnOutcome {
    pub turn_id: String,
    pub message_id: String,
    pub model: String,
    pub answer_text: String,
    pub final_message: Option<Value>,
    pub failed: bool,
    pub stopped: bool,
    pub steered: bool,
    pub error: Option<String>,
    pub edits: Vec<FileChangeSummary>,
    pub workspace: WorkspaceEdits,
    pub commands: Vec<CommandSummary>,
    pub command_exits: Vec<Value>,
    pub usage: Option<Value>,
    pub duration_ms: u64,
}

struct ActiveTurn {
    rpc_id: u64,
    turn_id: String,
    model: String,
    message_id: String,
    started_at: std::time::Instant,
    text_buf: String,
    thought_buf: String,
    stream_open: Option<&'static str>,
    tools: HashMap<String, Value>,
    finished_tools: HashSet<String>,
    workspace: WorkspaceEdits,
    edits: Vec<FileChangeSummary>,
    commands: Vec<CommandSummary>,
    command_exits: Vec<Value>,
    usage: Option<Value>,
    cancel_deadline: Option<tokio::time::Instant>,
    steered: bool,
}

impl ActiveTurn {
    fn new(rpc_id: u64, turn_id: String, model: String) -> Self {
        let message_id = format!("msg_exui_a_{turn_id}");
        Self {
            rpc_id,
            turn_id,
            model,
            message_id,
            started_at: std::time::Instant::now(),
            text_buf: String::new(),
            thought_buf: String::new(),
            stream_open: None,
            tools: HashMap::new(),
            finished_tools: HashSet::new(),
            workspace: WorkspaceEdits::default(),
            edits: Vec::new(),
            commands: Vec::new(),
            command_exits: Vec::new(),
            usage: None,
            cancel_deadline: None,
            steered: false,
        }
    }

    fn close_stream(&mut self, events: &mut Vec<AgyEvent>) {
        if self.stream_open.take().is_some() {
            events.push(AgyEvent::Ui(json!({
                "type": "stream_event",
                "event": {"type": "message_stop"}
            })));
        }
    }
}

pub struct AgyConnectOptions<'a> {
    pub bin: &'a Path,
    pub env: &'a BTreeMap<String, String>,
    pub cwd: &'a Path,
    pub model: &'a str,
    pub mode: &'a str,
    pub add_dirs: &'a [String],
    pub resume_session_id: Option<&'a str>,
}

pub struct AgyRuntime {
    child: Child,
    stdin: ChildStdin,
    write_pending: bool,
    stdout: FramedRead<ChildStdout, LinesCodec>,
    stderr_tail: Arc<Mutex<String>>,
    _stderr_task: JoinHandle<()>,
    pub session_id: String,
    pub loaded_existing: bool,
    pub cwd: PathBuf,
    pub model: String,
    pub mode: String,
    pub version: String,
    pub available_models: Vec<Value>,
    pub commands: Vec<Value>,
    next_rpc: u64,
    pending_permissions: HashMap<String, PendingPermission>,
    active: Option<ActiveTurn>,
    pending_events: std::collections::VecDeque<AgyEvent>,
}

impl Drop for AgyRuntime {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

impl AgyRuntime {
    /// Spawns `agy acp --stdio --sandbox` and completes `initialize` + `session/load` (or `session/new`).
    pub async fn connect(opts: AgyConnectOptions<'_>) -> Result<Self> {
        let mut cmd = Command::new(opts.bin);
        cmd.args(["acp", "--stdio", "--sandbox"]);
        for dir in opts.add_dirs {
            cmd.args(["--add-dir", dir]);
        }
        cmd.current_dir(opts.cwd)
            .env_clear()
            .env("CI", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true);
        // Keep agy's own sign-in clean: never leak Codex tokens or EXUI internals.
        for key in [
            "HOME", "USER", "LOGNAME", "PATH", "SHELL", "LANG", "LC_ALL", "TMPDIR",
        ] {
            if let Some(val) = opts.env.get(key) {
                cmd.env(key, val);
            }
        }
        let mut child = cmd
            .spawn()
            .with_context(|| format!("failed to start {}", opts.bin.display()))?;
        let stdin = child.stdin.take().context("Antigravity stdin missing")?;
        let stdout = FramedRead::new(
            child.stdout.take().context("Antigravity stdout missing")?,
            LinesCodec::new_with_max_length(MAX_LINE_BYTES),
        );
        let stderr = child.stderr.take().context("Antigravity stderr missing")?;
        let stderr_tail = Arc::new(Mutex::new(String::new()));
        let tail_ref = stderr_tail.clone();
        let stderr_task = tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(mut buf) = tail_ref.lock() {
                    buf.push_str(&line);
                    buf.push('\n');
                    if buf.len() > STDERR_TAIL_LIMIT {
                        let cut = buf.ceil_char_boundary(buf.len() - STDERR_TAIL_LIMIT);
                        buf.drain(..cut);
                    }
                }
            }
        });

        let mut rt = Self {
            child,
            stdin,
            write_pending: false,
            stdout,
            stderr_tail,
            _stderr_task: stderr_task,
            session_id: String::new(),
            loaded_existing: false,
            cwd: opts.cwd.to_owned(),
            model: String::new(),
            mode: opts.mode.to_owned(),
            version: "Antigravity".into(),
            available_models: Vec::new(),
            commands: Vec::new(),
            next_rpc: 0,
            pending_permissions: HashMap::new(),
            active: None,
            pending_events: std::collections::VecDeque::new(),
        };

        tokio::time::timeout(ACP_HANDSHAKE_TIMEOUT, rt.handshake(opts))
            .await
            .context("Antigravity ACP did not initialize within 45 seconds")??;
        Ok(rt)
    }

    async fn handshake(&mut self, opts: AgyConnectOptions<'_>) -> Result<()> {
        let init = self
            .call_sync(
                "initialize",
                json!({
                    "protocolVersion": 1,
                    "clientCapabilities": {}
                }),
            )
            .await
            .context("Antigravity ACP initialize failed")?;
        if let Some(ver) = init
            .pointer("/agentInfo/version")
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
        {
            self.version = format!("Antigravity {ver}");
        }

        let mut loaded = false;
        let session_res = if let Some(existing_id) = opts.resume_session_id {
            match self
                .call_sync(
                    "session/load",
                    json!({
                        "sessionId": existing_id,
                        "cwd": opts.cwd,
                        "mcpServers": []
                    }),
                )
                .await
            {
                Ok(res) => {
                    loaded = true;
                    res
                }
                Err(e) => {
                    tracing::debug!(error = %e, "Antigravity session/load unavailable, creating fresh session");
                    self.call_sync("session/new", json!({"cwd": opts.cwd, "mcpServers": []}))
                        .await
                        .context("Antigravity ACP session/new failed")?
                }
            }
        } else {
            self.call_sync("session/new", json!({"cwd": opts.cwd, "mcpServers": []}))
                .await
                .context("Antigravity ACP session/new failed")?
        };

        let sid = session_res["sessionId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("Antigravity ACP did not return a sessionId")?
            .to_owned();
        self.session_id = sid;
        self.loaded_existing = loaded;

        self.available_models = parse_acp_models(&session_res);
        let current_model = session_res
            .pointer("/models/currentModelId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        self.model = current_model;

        let target_model = if opts.model.is_empty() || opts.model == "default" {
            if self.model.is_empty() {
                crate::team::NEON.to_owned()
            } else {
                self.model.clone()
            }
        } else {
            opts.model.to_owned()
        };
        if target_model != self.model {
            self.set_model(&target_model).await?;
        }

        let target_acp_mode = map_mode_to_acp(opts.mode);
        let current_acp_mode = session_res
            .pointer("/modes/currentModeId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if target_acp_mode != current_acp_mode {
            self.set_mode(opts.mode).await?;
        }
        Ok(())
    }

    pub fn is_busy(&self) -> bool {
        self.active.is_some() || !self.pending_permissions.is_empty()
    }

    pub fn pid(&self) -> i32 {
        self.child.id().map_or(-1, |p| p as i32)
    }

    pub fn stderr_tail(&self) -> String {
        self.stderr_tail
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    pub fn has_pending_permission(&self, request_id: &str) -> bool {
        self.pending_permissions.contains_key(request_id)
    }

    pub async fn set_model(&mut self, model: &str) -> Result<()> {
        ensure!(
            self.active.is_none(),
            "Wait until the current Antigravity turn finishes before switching models."
        );
        if self.model == model {
            return Ok(());
        }
        self.switch(
            "session/set_model",
            json!({"sessionId": self.session_id, "modelId": model}),
        )
        .await?;
        self.model = model.to_owned();
        Ok(())
    }

    pub async fn set_mode(&mut self, exui_mode: &str) -> Result<()> {
        ensure!(
            !self.is_busy(),
            "Wait until the current Antigravity turn finishes before changing permissions."
        );
        self.switch(
            "session/set_mode",
            json!({"sessionId": self.session_id, "modeId": map_mode_to_acp(exui_mode)}),
        )
        .await?;
        self.mode = exui_mode.to_owned();
        Ok(())
    }

    async fn switch(&mut self, method: &str, params: Value) -> Result<()> {
        match tokio::time::timeout(ACP_CONTROL_TIMEOUT, self.call_sync(method, params)).await {
            Ok(Ok(response)) if response.is_object() => Ok(()),
            Ok(Err(e)) => {
                self.abort_transport();
                Err(e)
            }
            _ => {
                // The response was lost or invalid. We cannot assume the old
                // permissions or model still apply on this session.
                self.abort_transport();
                bail!("Antigravity did not confirm {method}. Please reconnect.");
            }
        }
    }

    pub(crate) fn disconnected(&mut self) -> bool {
        self.write_pending || !matches!(self.child.try_wait(), Ok(None))
    }

    pub(crate) async fn prepare_prompt(&mut self, model: &str, exui_mode: &str) -> Result<()> {
        ensure!(!self.is_busy(), "An Antigravity turn is already running.");
        ensure!(
            !self.disconnected(),
            "Antigravity disconnected. Please reconnect."
        );
        if !model.is_empty() && model != self.model {
            self.set_model(model).await?;
        }
        if exui_mode != self.mode {
            self.set_mode(exui_mode).await?;
        }
        Ok(())
    }

    /// Starts a live streaming turn on this persistent `agy acp` session.
    /// Does NOT wait for completion — stream notifications arrive via `next_event()`.
    #[allow(clippy::too_many_arguments)]
    pub async fn start_prompt(
        &mut self,
        turn_id: String,
        model: &str,
        exui_mode: &str,
        preamble: Option<String>,
        user_text: &str,
        images: &[ImageAttachment],
    ) -> Result<()> {
        self.prepare_prompt(model, exui_mode).await?;

        let mut prompt = Vec::new();
        if let Some(pre) = preamble.filter(|p| !p.trim().is_empty()) {
            prompt.push(json!({"type": "text", "text": pre}));
        }
        if !user_text.is_empty() || images.is_empty() {
            prompt.push(json!({"type": "text", "text": user_text}));
        }
        for img in images {
            prompt.push(json!({
                "type": "image",
                "data": img.data,
                "mimeType": img.media_type
            }));
        }

        self.next_rpc += 1;
        let rpc_id = self.next_rpc;
        self.write_json(json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "method": "session/prompt",
            "params": {
                "sessionId": self.session_id,
                "prompt": prompt
            }
        }))
        .await?;

        self.active = Some(ActiveTurn::new(rpc_id, turn_id, self.model.clone()));
        Ok(())
    }

    /// Answers an interactive ACP permission prompt (`agy:<rpc_id>`).
    pub async fn answer_permission(
        &mut self,
        request_id: &str,
        allow: bool,
        always: bool,
        denial_note: Option<&str>,
    ) -> Result<()> {
        ensure!(
            self.active
                .as_ref()
                .is_some_and(|turn| turn.cancel_deadline.is_none()),
            "This Antigravity turn is no longer active."
        );
        let perm = self
            .pending_permissions
            .get(request_id)
            .context("This Antigravity permission request is no longer pending.")?;
        let chosen = if allow {
            Some(if always {
                perm.allow_always
                    .as_deref()
                    .context("Antigravity did not offer ongoing permission.")?
            } else {
                perm.allow_once
                    .as_deref()
                    .context("Antigravity did not offer one-time permission.")?
            })
        } else {
            perm.reject_once.as_deref()
        };
        let outcome = match chosen {
            Some(opt_id) => json!({"outcome": "selected", "optionId": opt_id}),
            None => json!({"outcome": "cancelled"}),
        };
        self.write_json(json!({
            "jsonrpc": "2.0",
            "id": perm.rpc_id,
            "result": {"outcome": outcome}
        }))
        .await?;
        self.pending_permissions.remove(request_id);
        if correction(allow, denial_note).is_some()
            && let Some(turn) = &mut self.active
        {
            turn.steered = true;
        }
        Ok(())
    }

    /// Cancels the currently running ACP turn without killing the warm session.
    pub async fn cancel_turn(&mut self) -> Vec<AgyEvent> {
        let mut events = Vec::new();
        // A completed prompt may still be queued behind its last UI frame.
        for event in &mut self.pending_events {
            if let AgyEvent::TurnCompleted(outcome) = event {
                outcome.stopped = true;
            }
        }
        let Some(turn) = &mut self.active else {
            return events;
        };
        turn.cancel_deadline
            .get_or_insert_with(|| tokio::time::Instant::now() + Duration::from_secs(3));
        // Unblock any pending permission prompts first so `agy` handles cancel immediately.
        let pending: Vec<_> = self.pending_permissions.drain().collect();
        for (key, perm) in pending {
            let _ = self
                .write_json(json!({
                    "jsonrpc": "2.0",
                    "id": perm.rpc_id,
                    "result": {"outcome": {"outcome": "cancelled"}}
                }))
                .await;
            events.push(AgyEvent::Ui(json!({
                "type": "control_cancel_request",
                "request_id": key
            })));
        }
        if !self.session_id.is_empty() {
            let _ = self
                .write_json(json!({
                    "jsonrpc": "2.0",
                    "method": "session/cancel",
                    "params": {"sessionId": self.session_id}
                }))
                .await;
        }
        events
    }

    /// Stopping the session ends the actor's normal event loop. Drain already
    /// completed operations and the last reply within the interrupt grace
    /// period, without accepting more prompts, permissions or team work.
    pub(in crate::claude) async fn finish_for_stop(&mut self) -> Vec<AgyEvent> {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
        if self
            .active
            .as_ref()
            .is_some_and(|t| t.cancel_deadline.is_none())
        {
            let _ = tokio::time::timeout_at(deadline, self.cancel_turn()).await;
        }
        let mut events = Vec::new();
        loop {
            let event = if let Some(event) = self.pending_events.pop_front() {
                event
            } else if self.active.is_none() {
                break;
            } else if tokio::time::Instant::now() >= deadline {
                self.abort_transport();
                if let Some(turn) = self.active.take() {
                    events.push(AgyEvent::TurnCompleted(Box::new(finalize_turn(
                        turn, false, true, None,
                    ))));
                }
                break;
            } else {
                let Ok(event) = tokio::time::timeout_at(deadline, self.next_event()).await else {
                    continue;
                };
                event
            };
            match event {
                AgyEvent::Tools { turn, records, .. } => {
                    // The terminal outcome carries the cumulative checkpoint.
                    events.push(AgyEvent::Tools {
                        turn,
                        records,
                        edits: None,
                    });
                }
                AgyEvent::TurnCompleted(mut outcome) => {
                    outcome.stopped = true;
                    if let Some(row) = &mut outcome.final_message {
                        row["incomplete"] = json!(true);
                    }
                    events.push(AgyEvent::TurnCompleted(outcome));
                    break;
                }
                AgyEvent::Exited { .. } => break,
                _ => {}
            }
        }
        events
    }

    /// Gracefully closes the ACP session and stops the child process.
    pub async fn close(mut self) {
        if !self.session_id.is_empty() {
            self.next_rpc += 1;
            let _ = self
                .write_json(json!({
                    "jsonrpc": "2.0",
                    "id": self.next_rpc,
                    "method": "session/close",
                    "params": {"sessionId": self.session_id}
                }))
                .await;
        }
        let _ = self.stdin.shutdown().await;
        if tokio::time::timeout(Duration::from_secs(2), self.child.wait())
            .await
            .is_err()
        {
            let _ = self.child.kill().await;
        }
    }

    /// Cancel-safe event stream for `tokio::select!`.
    pub async fn next_event(&mut self) -> AgyEvent {
        loop {
            if let Some(ev) = self.pending_events.pop_front() {
                return ev;
            }
            if self.write_pending {
                self.abort_transport();
                return self.on_disconnect(Some("Antigravity disconnected during a write.".into()));
            }
            let line = if let Some(deadline) =
                self.active.as_ref().and_then(|turn| turn.cancel_deadline)
            {
                // This absolute deadline also survives select! cancellation
                // and a provider that keeps writing after session/cancel.
                if tokio::time::Instant::now() >= deadline {
                    self.abort_transport();
                    return self.on_disconnect(Some(
                        "Antigravity did not confirm cancellation. The process was stopped.".into(),
                    ));
                }
                match tokio::time::timeout_at(deadline, self.stdout.next()).await {
                    Ok(v) => v,
                    Err(_) => continue,
                }
            } else {
                self.stdout.next().await
            };
            match line {
                Some(Ok(line)) => {
                    if line.trim().is_empty() {
                        continue;
                    }
                    let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    self.handle_incoming(msg).await;
                }
                Some(Err(e)) => {
                    return self.on_disconnect(Some(format!("Antigravity stream error: {e}")));
                }
                None => {
                    return self.on_disconnect(None);
                }
            }
        }
    }

    fn on_disconnect(&mut self, reason: Option<String>) -> AgyEvent {
        for (key, _) in self.pending_permissions.drain() {
            self.pending_events.push_back(AgyEvent::Ui(json!({
                "type": "control_cancel_request",
                "request_id": key
            })));
        }
        if let Some(mut turn) = self.active.take() {
            let mut evs = Vec::new();
            turn.close_stream(&mut evs);
            self.pending_events.extend(evs);
            let err_msg = reason.or_else(|| {
                let tail = self.stderr_tail();
                let last = tail.lines().rev().find(|l| !l.trim().is_empty());
                Some(match last {
                    Some(l) => format!("Antigravity exited unexpectedly: {}", l.trim()),
                    None => "Antigravity process exited during this turn.".into(),
                })
            });
            let cancelled = turn.cancel_deadline.is_some();
            let outcome = finalize_turn(turn, !cancelled, cancelled, err_msg.clone());
            self.pending_events
                .push_back(AgyEvent::TurnCompleted(Box::new(outcome)));
            return self
                .pending_events
                .pop_front()
                .unwrap_or(AgyEvent::Exited { error: err_msg });
        }
        AgyEvent::Exited { error: reason }
    }

    async fn handle_incoming(&mut self, msg: Value) {
        // 1. Server-initiated JSON-RPC request (has both `method` and `id`).
        if let Some(method) = msg["method"].as_str()
            && msg.get("id").is_some()
        {
            self.handle_server_request(method, msg["id"].clone(), &msg["params"])
                .await;
            return;
        }

        // 2. Notification (`method` without `id`).
        if let Some(method) = msg["method"].as_str() {
            if method == "session/update"
                && msg["params"]["sessionId"]
                    .as_str()
                    .is_none_or(|s| s == self.session_id)
            {
                self.handle_session_update(&msg["params"]["update"]);
            }
            return;
        }

        // 3. Response (`id` matching active `session/prompt`).
        let Some(turn_rpc_id) = self.active.as_ref().map(|t| t.rpc_id) else {
            return;
        };
        if msg["id"].as_u64() != Some(turn_rpc_id) {
            return;
        }
        let mut turn = self.active.take().unwrap();
        let mut evs = Vec::new();
        turn.close_stream(&mut evs);
        for (key, _) in self.pending_permissions.drain() {
            evs.push(AgyEvent::Ui(json!({
                "type": "control_cancel_request",
                "request_id": key
            })));
        }

        let (failed, stopped, error) = if let Some(err) = msg.get("error").filter(|v| !v.is_null())
        {
            let err_text = err["message"]
                .as_str()
                .unwrap_or("Antigravity turn failed.")
                .to_owned();
            if turn.cancel_deadline.is_some() {
                (false, true, None)
            } else {
                (true, false, Some(err_text))
            }
        } else {
            let stop_reason = msg
                .pointer("/result/stopReason")
                .and_then(Value::as_str)
                .unwrap_or("missing stop reason");
            if let Some(usage) = msg.pointer("/result/usage").filter(|v| v.is_object()) {
                let total = usage["totalTokens"].as_u64().unwrap_or(0);
                let existing_window = turn
                    .usage
                    .as_ref()
                    .and_then(|u| u.get("modelContextWindow"))
                    .cloned()
                    .unwrap_or_else(|| json!(1_048_576));
                let used = turn
                    .usage
                    .as_ref()
                    .and_then(|u| u.pointer("/last/totalTokens"))
                    .and_then(Value::as_u64)
                    .unwrap_or(total);
                let normalized_usage = json!({
                    "last": {"totalTokens": used},
                    "total": usage,
                    "modelContextWindow": existing_window
                });
                turn.usage = Some(normalized_usage.clone());
                evs.push(AgyEvent::UsageUpdated(normalized_usage));
            }
            let cancelled = turn.cancel_deadline.is_some() || stop_reason == "cancelled";
            if cancelled {
                (false, true, None)
            } else if stop_reason != "end_turn"
                || crate::team::ensure_complete(&msg["result"]).is_err()
            {
                (
                    true,
                    false,
                    Some(format!(
                        "Antigravity returned an incomplete reply ({stop_reason}). Check the partial result before continuing."
                    )),
                )
            } else {
                (false, false, None)
            }
        };

        let outcome = finalize_turn(turn, failed, stopped, error);
        if let Some(final_msg) = &outcome.final_message {
            evs.push(AgyEvent::Ui(final_msg.clone()));
        }
        evs.push(AgyEvent::TurnCompleted(Box::new(outcome)));
        self.pending_events.extend(evs);
    }

    async fn handle_server_request(&mut self, method: &str, rpc_id: Value, params: &Value) {
        if method != "session/request_permission" {
            let _ = self
                .write_json(json!({
                    "jsonrpc": "2.0",
                    "id": rpc_id,
                    "error": {"code": -32601, "message": format!("Unsupported client method: {method}")}
                }))
                .await;
            return;
        }
        let call = params["toolCall"]["toolCallId"]
            .as_str()
            .filter(|v| !v.is_empty());
        let Some((turn, call)) = self.active.as_mut().zip(call).filter(|(turn, _)| {
            turn.cancel_deadline.is_none()
                && params["sessionId"] == self.session_id
                && params["options"].is_array()
                && !self
                    .pending_permissions
                    .contains_key(&format!("agy:{rpc_id}"))
        }) else {
            let _ = self.write_json(json!({"jsonrpc":"2.0","id":rpc_id,"result":{"outcome":{"outcome":"cancelled"}}})).await;
            return;
        };
        let tool = turn
            .tools
            .entry(call.to_owned())
            .or_insert_with(|| json!({}));
        translate::apply_tool_update(tool, &params["toolCall"]);
        let mut combined = params.clone();
        combined["toolCall"] = tool.clone();
        let (key, pending, mut frame) = translate_permission(rpc_id.clone(), &combined, &self.cwd);
        frame["request"]["tool_use_id"] = json!(translate::tool_id(&turn.turn_id, call));
        // Handle non-interactive permission modes immediately.
        if self.mode == "bypassPermissions" {
            let opt = pending.allow_once;
            let outcome = match opt {
                Some(id) => json!({"outcome": "selected", "optionId": id}),
                None => json!({"outcome": "cancelled"}),
            };
            let _ = self
                .write_json(json!({"jsonrpc": "2.0", "id": rpc_id, "result": {"outcome": outcome}}))
                .await;
            return;
        }
        if self.mode == "dontAsk" {
            let opt = pending.reject_once;
            let outcome = match opt {
                Some(id) => json!({"outcome": "selected", "optionId": id}),
                None => json!({"outcome": "cancelled"}),
            };
            let _ = self
                .write_json(json!({"jsonrpc": "2.0", "id": rpc_id, "result": {"outcome": outcome}}))
                .await;
            return;
        }
        self.pending_permissions.insert(key, pending);
        self.pending_events.push_back(AgyEvent::Ui(frame));
    }

    fn handle_session_update(&mut self, update: &Value) {
        let kind = update["sessionUpdate"].as_str().unwrap_or_default();
        match kind {
            "available_commands_update" => {
                if let Some(cmds) = update["availableCommands"].as_array() {
                    self.commands = cmds
                        .iter()
                        .filter_map(|c| {
                            let name = c["name"].as_str()?;
                            Some(json!({
                                "name": name,
                                "description": c["description"].as_str().unwrap_or_default()
                            }))
                        })
                        .collect();
                }
                return;
            }
            "session_info_update" => {
                if let Some(title) = update["title"].as_str().filter(|t| !t.trim().is_empty()) {
                    self.pending_events
                        .push_back(AgyEvent::TitleChanged(title.trim().to_owned()));
                    self.pending_events.push_back(AgyEvent::Ui(json!({
                        "type": "system",
                        "subtype": "session_title_changed",
                        "title": title.trim()
                    })));
                }
                return;
            }
            "usage_update" => {
                let used = update["used"].as_u64().unwrap_or(0);
                let size = update["size"].as_u64().unwrap_or(1_048_576);
                let turn_usage = update
                    .pointer("/_meta/antigravity/turnUsage")
                    .cloned()
                    .unwrap_or_else(|| json!({"totalTokens": used}));
                let normalized = json!({
                    "last": {"totalTokens": used},
                    "total": turn_usage,
                    "modelContextWindow": size
                });
                if let Some(turn) = &mut self.active {
                    turn.usage = Some(normalized.clone());
                }
                self.pending_events
                    .push_back(AgyEvent::UsageUpdated(normalized));
                return;
            }
            _ => {}
        }

        let Some(turn) = &mut self.active else {
            return;
        };
        let mut evs = Vec::new();
        match kind {
            "agent_message_chunk" => {
                let text = update
                    .pointer("/content/text")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if text.is_empty() {
                    return;
                }
                turn.text_buf.push_str(text);
                if turn.stream_open != Some("text") {
                    turn.close_stream(&mut evs);
                    turn.stream_open = Some("text");
                    evs.push(AgyEvent::Ui(json!({
                        "type": "stream_event",
                        "event": {"type": "message_start", "message": {"id": turn.message_id}}
                    })));
                    evs.push(AgyEvent::Ui(json!({
                        "type": "stream_event",
                        "event": {"type": "content_block_start", "index": 0, "content_block": {"type": "text"}}
                    })));
                }
                evs.push(AgyEvent::Ui(json!({
                    "type": "stream_event",
                    "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}
                })));
            }
            "agent_thought_chunk" => {
                let thought = update
                    .pointer("/content/text")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if thought.is_empty() {
                    return;
                }
                turn.thought_buf.push_str(thought);
                if turn.stream_open != Some("thinking") {
                    turn.close_stream(&mut evs);
                    turn.stream_open = Some("thinking");
                    evs.push(AgyEvent::Ui(json!({
                        "type": "stream_event",
                        "event": {"type": "message_start", "message": {"id": format!("{}-thought", turn.message_id)}}
                    })));
                    evs.push(AgyEvent::Ui(json!({
                        "type": "stream_event",
                        "event": {"type": "content_block_start", "index": 0, "content_block": {"type": "thinking"}}
                    })));
                }
                evs.push(AgyEvent::Ui(json!({
                    "type": "stream_event",
                    "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": thought}}
                })));
            }
            "tool_call" | "tool_call_update" => {
                let Some(call_id) = update["toolCallId"].as_str().filter(|s| !s.is_empty()) else {
                    return;
                };
                if turn.finished_tools.contains(call_id) {
                    return;
                }
                turn.close_stream(&mut evs);
                let merged = turn
                    .tools
                    .entry(call_id.to_owned())
                    .or_insert_with(|| json!({}));
                translate::apply_tool_update(merged, update);
                let (name, input) = normalize_tool(merged, &self.cwd);
                let use_frame = tool_use_frame(call_id, &turn.turn_id, &turn.model, &name, input);
                let status = update["status"].as_str().unwrap_or_default();
                if !matches!(
                    status,
                    "completed" | "failed" | "cancelled" | "canceled" | "denied" | "declined"
                ) {
                    evs.push(AgyEvent::Ui(use_frame));
                    self.pending_events.extend(evs);
                    return;
                }
                let combined = turn.tools.remove(call_id).expect("inserted above");
                let update = &combined;
                let tool_id = translate::tool_id(&turn.turn_id, call_id);
                turn.finished_tools.insert(call_id.to_owned());
                let (output, is_error) = extract_tool_output(update);
                let mut res_frame = tool_result_frame(call_id, &turn.turn_id, &output, is_error);
                if name == "Bash" {
                    let result = &mut res_frame["message"]["content"][0];
                    result["status"] = json!(status);
                    result["exitCode"] =
                        json!(crate::history::codex::command_exit(&update["rawOutput"]));
                }

                let mut additional = Vec::new();
                let before = turn.edits.len();
                if !is_error && translate::conflicting_diffs(update) {
                    turn.workspace.blocked = true;
                } else if !is_error {
                    let edits = extract_edits(update, &self.cwd);
                    let has_primary = matches!(name.as_str(), "Edit" | "Write" | "MultiEdit");
                    for (n, edit) in edits.into_iter().enumerate() {
                        let idx = n + usize::from(!has_primary);
                        let item_id = if idx == 0 {
                            tool_id.clone()
                        } else {
                            format!("{tool_id}-file-{idx}")
                        };
                        let change = edit.as_file_change_item(&item_id);
                        if idx > 0 {
                            // A raw ACP tool frame describes only its first file.
                            // Keep the remaining edits in the standalone history too.
                            let line = json!({"payload":change});
                            for (key, result) in [
                                (item_id.clone(), false),
                                (format!("{item_id}-result"), true),
                            ] {
                                if let Some(mut frame) = crate::history::codex::render(
                                    &line,
                                    &key,
                                    Some(&turn.turn_id),
                                    Some(&turn.model),
                                    result,
                                ) {
                                    frame["agyCallId"] = json!(call_id);
                                    additional.push(frame);
                                }
                            }
                        }
                        turn.workspace.push(change, &edit.patch);
                        turn.edits.push(edit.as_ledger_summary());
                    }
                }
                if let Some(cmd) = extract_command_summary(update) {
                    if turn.command_exits.len() < 100 {
                        turn.command_exits.push(json!({
                            "id": tool_id,
                            "exitCode": cmd.exit_code,
                            "status": status
                        }));
                    }
                    turn.commands.push(cmd);
                }

                let mut records = vec![use_frame, res_frame];
                records.extend(additional);
                evs.push(AgyEvent::Tools {
                    turn: turn.turn_id.clone(),
                    records,
                    edits: (before != turn.edits.len() || turn.workspace.blocked)
                        .then(|| turn.workspace.clone()),
                });
            }
            "plan" => {
                if let Some(entries) = update["entries"].as_array() {
                    let todos: Vec<Value> = entries
                        .iter()
                        .map(|e| {
                            json!({
                                "content": e["content"].as_str().unwrap_or_default(),
                                "status": e["status"].as_str().unwrap_or("pending")
                            })
                        })
                        .collect();
                    let id = format!("tasks-{}", turn.turn_id);
                    evs.push(AgyEvent::Ui(tool_use_frame(
                        &id,
                        &turn.turn_id,
                        &turn.model,
                        "TodoWrite",
                        json!({"todos": todos}),
                    )));
                    evs.push(AgyEvent::Ui(tool_result_frame(
                        &id,
                        &turn.turn_id,
                        "",
                        false,
                    )));
                }
            }
            _ => {}
        }
        self.pending_events.extend(evs);
    }

    async fn call_sync(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next_rpc += 1;
        let id = self.next_rpc;
        self.write_json(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        }))
        .await?;
        loop {
            let line = self
                .stdout
                .next()
                .await
                .context("Antigravity ACP exited during control request")??;
            if line.trim().is_empty() {
                continue;
            }
            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if let Some(req_method) = msg["method"].as_str() {
                if msg.get("id").is_some() {
                    let _ = self
                        .write_json(json!({
                            "jsonrpc": "2.0",
                            "id": msg["id"],
                            "error": {"code": -32601, "message": format!("Cannot handle {req_method} during handshake")}
                        }))
                        .await;
                } else if req_method == "session/update"
                    && msg["params"]["update"]["sessionUpdate"] == "available_commands_update"
                {
                    self.handle_session_update(&msg["params"]["update"]);
                }
                continue;
            }
            if msg["id"].as_u64() != Some(id) {
                continue;
            }
            if let Some(err) = msg.get("error").filter(|v| !v.is_null()) {
                bail!(
                    "{method}: {}",
                    err["message"].as_str().unwrap_or("ACP error")
                );
            }
            return msg
                .get("result")
                .cloned()
                .context("Antigravity ACP returned no result");
        }
    }

    fn abort_transport(&mut self) {
        self.write_pending = true;
        if let Some(pid) = self.child.id() {
            crate::procutil::signal_group(pid as i32, libc::SIGKILL);
            let _ = self.child.start_kill();
        }
    }

    async fn write_json(&mut self, v: Value) -> Result<()> {
        if self.write_pending {
            self.abort_transport();
            bail!("Antigravity disconnected during a previous write.");
        }
        let mut line = serde_json::to_vec(&v)?;
        line.push(b'\n');
        // Leave the flag set even if the future is dropped by select!.
        self.write_pending = true;
        let result = tokio::time::timeout(ACP_WRITE_TIMEOUT, async {
            self.stdin.write_all(&line).await?;
            self.stdin.flush().await
        })
        .await
        .context("Timed out writing to Antigravity")
        .and_then(|r| r.context("Failed to write to Antigravity"));
        if result.is_ok() {
            self.write_pending = false;
        } else {
            self.abort_transport();
        }
        result
    }
}

pub(crate) fn correction(allow: bool, note: Option<&str>) -> Option<&str> {
    note.map(str::trim).filter(|s| {
        !allow
            && !matches!(
                *s,
                "" | "The user declined this action." | "The user chose not to answer."
            )
    })
}

/// ACP accepts only a decision. The card explicitly offers to queue any
/// correction as the next user turn, on the same executor.
pub(crate) fn correction_message(reason: &str, route: Option<&crate::team::TeamOptions>) -> Value {
    let mut message = json!({
        "type":"user", "uuid":uuid::Uuid::new_v4().to_string(), "priority":"now",
        "message":{"role":"user","content":reason}
    });
    if let Some(options) = route {
        message["team"] = json!(options.direct_followup());
        message["soloOrigin"] = json!(options.direct_chat == Some(true));
    }
    message
}

fn finalize_turn(
    turn: ActiveTurn,
    failed: bool,
    stopped: bool,
    error: Option<String>,
) -> AgyTurnOutcome {
    let mut blocks = Vec::new();
    if !turn.thought_buf.trim().is_empty() {
        blocks.push(json!({"type": "thinking", "thinking": turn.thought_buf.trim()}));
    }
    if !turn.text_buf.trim().is_empty() {
        blocks.push(json!({"type": "text", "text": turn.text_buf}));
    }
    let final_message = (!blocks.is_empty()).then(|| {
        json!({
            "type": "assistant",
            "uuid": turn.message_id,
            "turnId": turn.turn_id,
            "incomplete": failed || stopped || turn.workspace.blocked,
            "message": {
                "role": "assistant",
                "id": turn.message_id,
                "model": turn.model,
                "content": blocks
            }
        })
    });
    let (failed, error) = if turn.workspace.blocked {
        let warning = "Conflicting or unsupported file changes prevented a reliable Rewind checkpoint. Inspect the workspace before continuing.";
        (
            true,
            Some(error.map_or_else(|| warning.to_owned(), |e| format!("{e} {warning}"))),
        )
    } else {
        (failed, error)
    };

    AgyTurnOutcome {
        turn_id: turn.turn_id,
        message_id: turn.message_id,
        model: turn.model,
        answer_text: turn.text_buf,
        final_message,
        failed,
        stopped,
        steered: turn.steered,
        error,
        edits: turn.edits,
        workspace: turn.workspace,
        commands: turn.commands,
        command_exits: turn.command_exits,
        usage: turn.usage,
        duration_ms: turn.started_at.elapsed().as_millis() as u64,
    }
}

fn parse_acp_models(session_res: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for entry in session_res
        .pointer("/models/availableModels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(id) = entry["modelId"].as_str() else {
            continue;
        };
        if !crate::team::is_direct_antigravity_model(id) || !seen.insert(id.to_owned()) {
            continue;
        }
        let name = entry["name"].as_str().unwrap_or(id);
        out.push(json!({
            "value": id,
            "displayName": name,
            "description": entry["description"].as_str().unwrap_or("")
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mock_agy_acp_script(dir: &Path) -> PathBuf {
        let exe = dir.join("mock-agy");
        std::fs::write(
            &exe,
            r#"#!/usr/bin/env python3
import sys, json, os

assert "acp" in sys.argv and "--stdio" in sys.argv and "--sandbox" in sys.argv
model = "gemini-4-neon-xhigh"
mode = "default"
sid = "acp-session-uuid-1"
turns = 0

def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

for line in sys.stdin:
    msg = json.loads(line)
    m = msg.get("method")
    rid = msg.get("id")
    if m == "initialize":
        emit({"jsonrpc":"2.0","id":rid,"result":{"protocolVersion":1,"agentInfo":{"version":"1.6.4-test"}}})
    elif m == "session/new":
        emit({"jsonrpc":"2.0","id":rid,"result":{
            "sessionId": sid,
            "models": {
                "currentModelId": model,
                "availableModels": [
                    {"modelId": "gemini-4-neon-xhigh", "name": "Gemini Neon (XHigh)"},
                    {"modelId": "claude-opus-5-5-high", "name": "Claude Opus 5.5 (High)"}
                ]
            },
            "modes": {"currentModeId": mode}
        }})
    elif m == "session/load":
        sid = msg["params"]["sessionId"]
        emit({"jsonrpc":"2.0","id":rid,"result":{
            "sessionId": sid,
            "models": {"currentModelId": model, "availableModels": [
                {"modelId": "gemini-4-neon-xhigh", "name": "Gemini Neon (XHigh)"},
                {"modelId": "claude-opus-5-5-high", "name": "Claude Opus 5.5 (High)"}
            ]},
            "modes": {"currentModeId": mode}
        }})
    elif m == "session/set_model":
        model = msg["params"]["modelId"]
        emit({"jsonrpc":"2.0","id":rid,"result":{}})
    elif m == "session/set_mode":
        mode = msg["params"]["modeId"]
        emit({"jsonrpc":"2.0","id":rid,"result":{}})
    elif m == "session/prompt":
        turns += 1
        blocks = msg["params"]["prompt"]
        text = "\n".join(b.get("text", "") for b in blocks if b.get("type") == "text")
        has_img = any(b.get("type") == "image" for b in blocks)
        if "ASK_PERM" in text:
            emit({"jsonrpc":"2.0","id":"perm-1","method":"session/request_permission","params":{
                "sessionId": sid,
                "toolCall": {
                    "toolCallId": "call_cmd",
                    "name": "run_command",
                    "kind": "execute",
                    "title": "echo hi",
                    "rawInput": {"CommandLine": "echo hi"}
                },
                "options": [
                    {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "deny", "name": "Deny", "kind": "reject_once"}
                ]
            }})
            ans = json.loads(sys.stdin.readline())
            chosen = ans["result"]["outcome"].get("optionId", "cancelled")
            emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{
                "sessionUpdate":"tool_call_update","toolCallId":"call_cmd","name":"run_command",
                "kind":"execute","status":"completed" if chosen=="allow" else "failed",
                "rawInput":{"CommandLine":"echo hi"},
                "rawOutput":{"output":f"perm={chosen}","exit_code":0 if chosen=="allow" else 1}
            }}})
            emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{
                "sessionUpdate":"agent_message_chunk","content":{"type":"text","text":f"perm:{chosen}:{model}"}
            }}})
        else:
            p = os.path.join(os.getcwd(), "created.txt")
            emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{
                "sessionUpdate":"tool_call","toolCallId":"call_edit","name":"write_file","kind":"edit",
                "status":"in_progress","rawInput":{"Path":p,"Content":"hello\n"}
            }}})
            emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{
                "sessionUpdate":"tool_call_update","toolCallId":"call_edit","name":"write_file","kind":"edit",
                "status":"completed","rawInput":{"Path":p,"Content":"hello\n"},
                "content":[{"type":"diff","path":p,"oldText":None,"newText":"hello\n"}]
            }}})
            emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{
                "sessionUpdate":"usage_update","used":1200,"size":1048576,
                "_meta":{"antigravity":{"turnUsage":{"inputTokens":1000,"outputTokens":200,"totalTokens":1200}}}
            }}})
            emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{
                "sessionUpdate":"agent_message_chunk","content":{"type":"text","text":f"ok:{model}:turn={turns}:img={has_img}"}
            }}})
        emit({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"end_turn","usage":{"totalTokens":1200}}})
    elif m == "session/close":
        emit({"jsonrpc":"2.0","id":rid,"result":{}})
        break
"#,
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
        exe
    }

    #[tokio::test]
    async fn streams_edits_switches_models_and_handles_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let exe = mock_agy_acp_script(dir.path());
        let env = BTreeMap::from([
            ("HOME".into(), dir.path().display().to_string()),
            (
                "PATH".into(),
                std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()),
            ),
        ]);
        let mut rt = AgyRuntime::connect(AgyConnectOptions {
            bin: &exe,
            env: &env,
            cwd: dir.path(),
            model: "gemini-4-neon-xhigh",
            mode: "default",
            add_dirs: &[],
            resume_session_id: None,
        })
        .await
        .unwrap();
        assert_eq!(rt.session_id, "acp-session-uuid-1");
        assert_eq!(rt.available_models.len(), 2);

        // Turn 1: Gemini Neon with image + file creation diff
        rt.start_prompt(
            "t1".into(),
            "gemini-4-neon-xhigh",
            "default",
            None,
            "create file",
            &[ImageAttachment {
                media_type: "image/png".into(),
                data: "AAAA".into(),
            }],
        )
        .await
        .unwrap();
        let outcome = loop {
            if let AgyEvent::TurnCompleted(o) = rt.next_event().await {
                break *o;
            }
        };
        assert!(!outcome.failed);
        assert_eq!(
            outcome.answer_text,
            "ok:gemini-4-neon-xhigh:turn=1:img=True"
        );
        assert_eq!(outcome.edits.len(), 1);
        assert!(outcome.workspace.patch().unwrap().contains("+hello\n"));

        // Turn 2: Switch to Claude Opus on the SAME live ACP session + interactive permission
        rt.start_prompt(
            "t2".into(),
            "claude-opus-5-5-high",
            "default",
            None,
            "ASK_PERM",
            &[],
        )
        .await
        .unwrap();
        let outcome2 = loop {
            match rt.next_event().await {
                AgyEvent::Ui(v) if v["type"] == "control_request" => {
                    let req_id = v["request_id"].as_str().unwrap().to_owned();
                    assert_eq!(v["request"]["tool_name"], "Bash");
                    rt.answer_permission(&req_id, true, false, None)
                        .await
                        .unwrap();
                }
                AgyEvent::TurnCompleted(o) => break *o,
                _ => {}
            }
        };
        assert_eq!(outcome2.answer_text, "perm:allow:claude-opus-5-5-high");
        assert_eq!(outcome2.commands.len(), 1);
        assert_eq!(outcome2.commands[0].exit_code, Some(0));
        rt.close().await;
    }
}
