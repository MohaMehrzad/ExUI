//! Per-message orchestration with one workspace writer per team turn.
mod catalog;
mod lease;
pub(crate) use lease::Writer;
mod context;
mod dispatch;
pub mod memory;
mod orchestration;
mod providers;
mod receipts;
mod reports;
pub use receipts::{ReceiptState, TeamReceipt};
mod routing;
mod workforce;

pub use catalog::{AntigravityCatalog, GoogleModel, QuotaWindow};
pub(crate) use dispatch::{findings, reports};
pub(crate) use orchestration::{Job, ReviewContext, StageOutput, Update};
pub(crate) use providers::Providers;
pub use reports::{Performance, TeamRating, decorate, performance, rate};
pub(crate) use reports::{begin_workspace, interrupted, previous, save};
pub(crate) use routing::Catalog;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImageAttachment {
    pub media_type: String,
    pub data: String,
}

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub const ASTRA: &str = "gpt-6.3-astra";
pub const SOL: &str = "gpt-6.2-sol";
pub const NEON: &str = "gemini-4-neon-xhigh";
pub const MAX_WORKERS: usize = 6;

pub(crate) fn is_direct_antigravity_model(id: &str) -> bool {
    catalog::direct_google(id)
}

pub(crate) fn final_answer(item: &serde_json::Value) -> bool {
    item["phase"].is_null() || item["phase"] == "final_answer"
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TeamLead {
    Astra,
    #[default]
    Neon,
}

impl TeamLead {
    pub fn model(self) -> &'static str {
        match self {
            Self::Astra => ASTRA,
            Self::Neon => NEON,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export)]
pub struct TeamOptions {
    pub lead: TeamLead,
    pub limit: usize,
    /// Empty for automatic assignment, otherwise an exact selection.
    pub workers: Vec<String>,
    /// Share the text of explicitly mentioned project files.
    #[serde(default)]
    pub share_mentions: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub efforts: Option<std::collections::BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fallback: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub share_changes: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub max_calls: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub role_ids: Option<Vec<String>>,
    /// Per-message workspace choice, independent of the session's solo settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub workspace: Option<WorkspaceExecutor>,
    /// Workspace follow-up without planning, advisors, file sharing or review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub workspace_only: Option<bool>,
    /// An explicit solo composer submission. Automatic follow-ups never inherit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub direct_chat: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export)]
pub struct WorkspaceExecutor {
    pub model: String,
    pub effort: Option<String>,
}

impl WorkspaceExecutor {
    pub(crate) fn is_antigravity(&self) -> bool {
        catalog::direct_google(&self.model)
    }
}

/// Account used to run a model. Antigravity also hosts non-Gemini models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transport {
    Codex,
    Antigravity,
}

impl Transport {
    fn for_model(id: &str) -> Option<Self> {
        let (transport, suffix) = if let Some(rest) = id.strip_prefix("gpt-") {
            (Self::Codex, rest)
        } else {
            let rest = id
                .strip_prefix("gemini-")
                .or_else(|| id.strip_prefix("claude-opus-"))
                .or_else(|| id.strip_prefix("claude-sonnet-"))?;
            (Self::Antigravity, rest)
        };
        ((1..=120).contains(&suffix.len())
            && suffix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
        .then_some(transport)
    }
}

impl TeamOptions {
    pub(crate) fn direct_followup(&self) -> Self {
        Self {
            lead: self.lead,
            limit: 1,
            workspace_only: Some(true),
            workspace: self.workspace.clone().filter(|w| w.model != ASTRA),
            ..Default::default()
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.direct_chat == Some(true) {
            ensure!(
                self.workspace_only == Some(true) && self.workspace.is_some(),
                "Direct chat requires an explicit workspace model and no advisors."
            );
        }
        if self.workspace_only == Some(true) {
            let mut direct = self.direct_followup();
            direct.direct_chat = self.direct_chat;
            if self.direct_chat == Some(true) {
                // An explicit single message can request Astra. The effort
                // check below still applies and plan approvals still drop it.
                direct.workspace.clone_from(&self.workspace);
            }
            ensure!(
                self == &direct,
                "Direct follow-ups require a routine workspace executor and no advisor settings."
            );
        }
        if let Some(w) = &self.workspace {
            if w.is_antigravity() {
                ensure!(
                    w.effort.is_none(),
                    "Choose the exact Antigravity workspace variant without a separate effort."
                );
            } else {
                ensure!(
                    Transport::for_model(&w.model) == Some(Transport::Codex)
                        && w.effort
                            .as_deref()
                            .is_none_or(crate::claude::valid_effort_id),
                    "Choose a valid GPT model and effort or a direct Antigravity workspace model."
                );
            }
            ensure!(
                w.model != ASTRA
                    || matches!(
                        w.effort.as_deref(),
                        Some("xhigh" | "max" | "ultra" | "persistent")
                    ),
                "Reserve Astra 6.3 for complex tasks. Choose Extra high or above for this message."
            );
        }
        ensure!(
            (1..=MAX_WORKERS).contains(&self.limit),
            "Choose one to six specialists."
        );
        ensure!(
            self.workers.len() <= self.limit,
            "Too many selected specialists."
        );
        ensure!(
            self.max_calls
                .is_none_or(|n| (6..=32).contains(&n) && n as usize >= self.limit + 2),
            "Invalid advisor call budget."
        );
        ensure!(
            !self.fallback.unwrap_or(false)
                || (self.lead == TeamLead::Neon && self.workers.is_empty()),
            "Lead fallback requires automatic assignment under Neon."
        );
        if let Some(roles) = &self.role_ids {
            ensure!(
                roles.len() <= self.limit && (roles.is_empty() || self.workers.is_empty()),
                "Choose roles or exact models within the specialist limit."
            );
            for (i, id) in roles.iter().enumerate() {
                ensure!(
                    workforce::template(id).is_some() && !roles[..i].contains(id),
                    "Invalid or repeated role."
                );
            }
        }
        if let Some(efforts) = &self.efforts {
            ensure!(
                efforts.iter().all(|(id, e)| self.workers.contains(id)
                    && id.starts_with("gpt-")
                    && crate::claude::valid_effort_id(e)),
                "Use supported effort overrides only with selected GPT specialists."
            );
        }
        for (i, id) in self.workers.iter().enumerate() {
            ensure!(
                (Transport::for_model(id) == Some(Transport::Codex) || catalog::direct_google(id))
                    && id != self.lead.model(),
                "Choose a specialist other than the team lead."
            );
            ensure!(
                !self.workers[..i].contains(id),
                "Choose each specialist once."
            );
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TeamPhase {
    Planning,
    Delegating,
    Executing,
    Reviewing,
    Complete,
    Partial,
    Failed,
    Stopped,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AgentState {
    #[default]
    Waiting,
    Blocked,
    Retrying,
    Running,
    Done,
    Failed,
    Stopped,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Assignment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub role_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub department: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub depends_on: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub requested_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub effective_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub previous_models: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub attempts: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub queue_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub evidence: Option<Vec<String>>,
    pub model: String,
    pub role: String,
    pub task: String,
    pub reason: String,
    pub state: AgentState,
    pub output: String,
    #[ts(type = "number")]
    pub elapsed_ms: u64,
    /// Assessment by the lead after reviewing the workspace result.
    pub used: Option<bool>,
    /// Explicit user feedback, independent of the lead's assessment.
    #[serde(default)]
    pub helpful: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TeamRun {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub receipts: Option<Vec<TeamReceipt>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub requested_lead: Option<TeamLead>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub calls: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub input_bytes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub bypass: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub memory: Option<Vec<String>>,
    #[serde(default)]
    pub revision: u32,
    #[serde(default)]
    pub client_uuid: String,
    pub options: TeamOptions,
    pub phase: TeamPhase,
    pub executor: String,
    pub prompt: String,
    pub plan: String,
    pub agents: Vec<Assignment>,
    pub shared_files: Vec<String>,
    pub warnings: Vec<String>,
    pub answer: String,
    /// Bounded final answer, including when the lead endorsed the native reply.
    #[serde(default)]
    pub handoff: String,
    pub turn_id: Option<String>,
    pub message_id: Option<String>,
    #[ts(type = "number")]
    pub started_at: i64,
    #[ts(type = "number | null")]
    pub finished_at: Option<i64>,
}

impl TeamRun {
    pub(crate) fn new(options: TeamOptions, executor: String, prompt: &str) -> Self {
        Self {
            receipts: Some(vec![]),
            requested_lead: Some(options.lead),
            calls: Some(0),
            input_bytes: Some(0),
            bypass: None,
            memory: None,
            revision: 0,
            client_uuid: String::new(),
            options,
            phase: TeamPhase::Planning,
            executor,
            prompt: clipped(prompt, 1800),
            plan: String::new(),
            agents: vec![],
            shared_files: vec![],
            warnings: vec![],
            answer: String::new(),
            handoff: String::new(),
            turn_id: None,
            message_id: None,
            started_at: crate::store::now_ms(),
            finished_at: None,
        }
    }

    pub(crate) fn finish(&mut self, phase: TeamPhase) {
        self.phase = phase;
        self.finished_at = Some(crate::store::now_ms());
        for r in self.receipts.iter_mut().flatten() {
            if r.state == ReceiptState::Reserved {
                r.state = ReceiptState::Stopped;
            }
        }
        for a in &mut self.agents {
            if matches!(
                a.state,
                AgentState::Waiting | AgentState::Running | AgentState::Retrying
            ) {
                a.state = AgentState::Stopped;
            }
        }
    }
}

pub(crate) fn clipped(s: &str, limit: usize) -> String {
    if s.len() <= limit {
        return s.to_owned();
    }
    format!("{}… [truncated]", &s[..s.floor_char_boundary(limit)])
}

#[cfg(test)]
mod tests;
