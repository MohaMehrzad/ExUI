//! Types shared by the driver and the API (exported to TypeScript).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

/// Options for starting or resuming a session (map to CLI flags).
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct LaunchOptions {
    pub model: Option<String>,
    /// default | acceptEdits | plan | dontAsk | bypassPermissions
    pub permission_mode: Option<String>,
    /// Identifier from the selected Codex model’s supportedReasoningEfforts.
    pub effort: Option<String>,
    pub add_dirs: Vec<String>,
    pub name: Option<String>,
}

pub const PERMISSION_MODES: &[&str] = &[
    "default",
    "acceptEdits",
    "plan",
    "dontAsk",
    "bypassPermissions",
];
// Model-specific support is checked against the connected Codex instance.
pub(crate) fn valid_effort_id(value: &str) -> bool {
    value.len() <= 64
        && value.starts_with(|c: char| c.is_ascii_lowercase())
        && value
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-'))
}

impl LaunchOptions {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(m) = &self.permission_mode
            && !PERMISSION_MODES.contains(&m.as_str())
        {
            return Err(format!("unknown permission mode: {m}"));
        }
        if let Some(e) = &self.effort
            && !valid_effort_id(e)
        {
            return Err("Invalid reasoning effort".into());
        }
        if let Some(m) = &self.model
            && (m.is_empty() || m.len() > 200 || m.starts_with('-'))
        {
            return Err("invalid model".into());
        }
        if self.add_dirs.len() > 16
            || self.add_dirs.iter().any(|name| {
                let p = std::path::Path::new(name);
                !p.is_absolute() || !p.is_dir() || p.canonicalize().ok().as_deref() != Some(p)
            })
        {
            return Err("Choose existing absolute folders for additional access.".into());
        }
        if let Some(n) = &self.name
            && n.len() > 200
        {
            return Err("name too long".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize, TS, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RunState {
    Starting,
    Idle,
    Running,
    AwaitingInput,
    Stopping,
    Exited,
}

impl RunState {
    pub fn is_busy(self) -> bool {
        matches!(self, RunState::Running | RunState::AwaitingInput)
    }
}

#[derive(Debug, Clone, Copy, Serialize, TS, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum InputKind {
    Permission,
    Question,
    Plan,
}

/// Something Codex is waiting on: a permission, an AskUserQuestion, or a plan approval.
#[derive(Debug, Clone, Serialize, TS, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PendingInput {
    /// The CLI's control request id; answering uses it.
    pub id: String,
    pub kind: InputKind,
    pub tool_name: String,
    pub display_name: Option<String>,
    pub description: Option<String>,
    #[ts(type = "unknown")]
    pub input: Value,
    pub tool_use_id: Option<String>,
    #[ts(type = "unknown[]")]
    pub suggestions: Vec<Value>,
    /// False when the provider does not offer a one-time approval.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub allow_once: Option<bool>,
    pub blocked_path: Option<String>,
    pub decision_reason: Option<String>,
    pub agent_id: Option<String>,
    #[ts(type = "number")]
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, TS, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct QueuedMessage {
    pub uuid: String,
    pub preview: String,
    /// sending | queued
    pub state: String,
}

#[derive(Debug, Clone, Default, Serialize, TS, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TurnResult {
    pub subtype: String,
    pub is_error: bool,
    pub total_cost_usd: Option<f64>,
    #[ts(type = "number | null")]
    pub duration_ms: Option<u64>,
    #[ts(type = "number | null")]
    pub num_turns: Option<u64>,
}

#[derive(Debug, Clone, Serialize, TS, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExitInfo {
    pub code: Option<i32>,
    pub signal: Option<i32>,
    /// True when ExUI asked the process to stop.
    pub expected: bool,
    pub stderr_tail: String,
}

/// Complete state of a live session; sent on (re)subscribe so a client can render without
/// replaying history.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionSnapshot {
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub team: Option<crate::team::TeamRun>,
    pub cwd: String,
    pub state: RunState,
    pub permission_mode: Option<String>,
    pub model: Option<String>,
    pub title: Option<String>,
    pub pending: Vec<PendingInput>,
    pub queue: Vec<QueuedMessage>,
    /// Current-turn records and recent delivery failures not represented
    /// in the saved transcript. They precede the live stream at lastSeq.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "unknown[]")]
    pub recent: Option<Vec<Value>>,
    /// Cumulative progress for recent agent calls at lastSeq. Their nested
    /// messages are intentionally absent from the chat transcript.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "Record<string, number>")]
    pub subagent_steps: Option<std::collections::HashMap<String, u32>>,
    /// `stream_event` messages of the assistant message currently being streamed.
    #[ts(type = "unknown[]")]
    pub inflight: Vec<Value>,
    /// Latest `system/init` message.
    #[ts(type = "unknown")]
    pub init: Option<Value>,
    /// `initialize` reply: commands (with descriptions), models, account, …
    #[ts(type = "unknown")]
    pub capabilities: Option<Value>,
    pub cli_version: Option<String>,
    pub last_result: Option<TurnResult>,
    #[ts(type = "number")]
    pub last_seq: u64,
    /// When this process started (ms); also the epoch of its `seq` numbers.
    #[ts(type = "number")]
    pub started_at: i64,
    #[ts(type = "number | null")]
    pub turn_started_at: Option<i64>,
    pub exit: Option<ExitInfo>,
}

/// Events streamed to clients, in `seq` order per session.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum SessionEvent {
    Team {
        run: Box<crate::team::TeamRun>,
    },
    /// A CLI stdout message, forwarded unchanged.
    Cli {
        #[ts(type = "unknown")]
        message: Value,
    },
    State {
        state: RunState,
        permission_mode: Option<String>,
        model: Option<String>,
        title: Option<String>,
        #[ts(type = "number | null")]
        turn_started_at: Option<i64>,
    },
    Capabilities {
        #[ts(type = "unknown")]
        capabilities: Value,
    },
    InputRequested {
        input: Box<PendingInput>,
    },
    InputResolved {
        id: String,
        outcome: String,
        by: Option<String>,
    },
    Queue {
        queue: Vec<QueuedMessage>,
    },
    TurnResult {
        result: TurnResult,
    },
    Notice {
        level: String,
        message: String,
    },
    Exited {
        exit: ExitInfo,
    },
}

/// Compact live status for the sidebar of every client.
#[derive(Debug, Clone, Serialize, TS, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LiveStatus {
    pub session_id: String,
    pub cwd: String,
    pub state: RunState,
    pub title: Option<String>,
    pub pending: usize,
    pub kind: String,
    /// Server-only notification identity. Metadata changes must not restart timers.
    #[serde(skip)]
    #[ts(skip)]
    pub epoch: i64,
    #[serde(skip)]
    #[ts(skip)]
    pub first_request: Option<(String, i64)>,
    #[serde(skip)]
    #[ts(skip)]
    pub transition: u64,
}
