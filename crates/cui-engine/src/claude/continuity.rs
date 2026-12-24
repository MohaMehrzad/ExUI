//! Persistent cross-model and cross-engine conversation ledger.
//!
//! Keeps one unified session coherent whenever the user switches models or
//! engines inside a chat:
//! - Gemini <-> Claude stay on the same persistent `agy acp` session (native KV history).
//! - GPT-A <-> GPT-B stay on the same Codex thread (native thread history).
//! - Codex (GPT) <-> Antigravity (Gemini/Claude) exchange bounded, delta-tracked
//!   continuity snapshots containing user prompts, files edited, commands run,
//!   assistant conclusions, and team outcomes so the next model understands the
//!   full process and picks up seamlessly.

use crate::store::{Db, now_ms};
use crate::team::{clipped, memory::safe_text};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

const LEDGER_VERSION: u32 = 1;
const MAX_ENTRIES: usize = 60;
const MAX_HANDOFF_BYTES: usize = 40 * 1024;
const MAX_TEAM_HANDOFF_BYTES: usize = 10 * 1024;
const MAX_PROMPT_CHARS: usize = 3_000;
const MAX_ANSWER_CHARS: usize = 4_000;
const MAX_CMD_CHARS: usize = 240;
const MAX_CMD_OUT_CHARS: usize = 400;
const MAX_FILES_PER_TURN: usize = 24;
const MAX_CMDS_PER_TURN: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EngineKind {
    #[default]
    Codex,
    Antigravity,
}

impl EngineKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChangeSummary {
    pub path: String,
    /// "add" | "edit" | "delete" | "move"
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandSummary {
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerEntry {
    pub seq: u64,
    pub turn_id: String,
    pub timestamp_ms: i64,
    pub engine: EngineKind,
    pub model: String,
    #[serde(default)]
    pub was_team: bool,
    pub user_prompt: String,
    #[serde(default)]
    pub had_images: bool,
    #[serde(default)]
    pub files_changed: Vec<FileChangeSummary>,
    #[serde(default)]
    pub commands_run: Vec<CommandSummary>,
    pub assistant_answer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_plan: Option<String>,
    #[serde(default)]
    pub team_findings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionLedger {
    pub version: u32,
    #[serde(default)]
    pub next_seq: u64,
    #[serde(default)]
    pub agy_session_id: Option<String>,
    #[serde(default)]
    pub agy_synced_seq: u64,
    #[serde(default)]
    pub codex_synced_seq: u64,
    #[serde(default)]
    pub last_engine: Option<EngineKind>,
    #[serde(default)]
    pub last_model: Option<String>,
    #[serde(default)]
    pub entries: Vec<LedgerEntry>,
}

impl Default for SessionLedger {
    fn default() -> Self {
        Self {
            version: LEDGER_VERSION,
            next_seq: 1,
            agy_session_id: None,
            agy_synced_seq: 0,
            codex_synced_seq: 0,
            last_engine: None,
            last_model: None,
            entries: Vec::new(),
        }
    }
}

pub fn kv_key(session_id: &str) -> String {
    format!("chat:ledger:{session_id}")
}

/// Scrubs potentially sensitive credential material so cross-engine continuity
/// never leaks raw secrets while preserving file paths, diffs, commands, and
/// discussion context.
pub fn redact_text(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    if safe_text(input) {
        return input.to_owned();
    }
    // Redact PEM blocks first.
    let mut out = String::with_capacity(input.len());
    let mut in_pem = false;
    for line in input.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("-----begin ") && lower.contains("private") {
            in_pem = true;
            out.push_str("[REDACTED PRIVATE KEY]\n");
            continue;
        }
        if in_pem {
            if lower.contains("-----end ") {
                in_pem = false;
            }
            continue;
        }
        if safe_text(line) {
            out.push_str(line);
            out.push('\n');
        } else {
            out.push_str(&redact_line(line));
            out.push('\n');
        }
    }
    if !input.ends_with('\n') && out.ends_with('\n') {
        out.pop();
    }
    // Defense in depth: if any pattern still spans tokens after line scrubbing,
    // fall back to a safe marker so secrets never cross providers.
    if !safe_text(&out) {
        return "[Sensitive content redacted for cross-model continuity]".to_owned();
    }
    out
}

fn redact_line(line: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut prev_bearer = false;
    for part in line.split_inclusive(char::is_whitespace) {
        let trimmed = part.trim_end();
        let ws = &part[trimmed.len()..];
        let clean = redact_token(trimmed, prev_bearer);
        prev_bearer = trimmed
            .trim_matches(|c: char| !c.is_ascii_alphanumeric())
            .eq_ignore_ascii_case("bearer")
            || trimmed
                .trim_matches(|c: char| !c.is_ascii_alphanumeric())
                .eq_ignore_ascii_case("basic");
        words.push(format!("{clean}{ws}"));
    }
    let joined = words.concat();
    if safe_text(&joined) {
        return joined;
    }
    // Redact value side of key=value / "key": "value" assignments on lines still flagged.
    if let Some((lhs, _)) = line.split_once('=')
        && safe_text(lhs)
    {
        return format!("{lhs}=[REDACTED]");
    }
    if let Some((lhs, _)) = line.split_once(':')
        && safe_text(lhs)
    {
        return format!("{lhs}: [REDACTED]");
    }
    "[REDACTED LINE]".to_owned()
}

fn redact_token(token: &str, after_bearer: bool) -> String {
    if after_bearer && token.len() >= 8 {
        return "[REDACTED]".to_owned();
    }
    if safe_text(token) {
        return token.to_owned();
    }
    // Preserve key name when formatted as `key=secret` or `"key":"secret"`.
    if let Some((lhs, _)) = token.split_once('=')
        && safe_text(lhs)
    {
        return format!("{lhs}=[REDACTED]");
    }
    if let Some((lhs, _)) = token.split_once(':')
        && safe_text(lhs)
    {
        return format!("{lhs}:[REDACTED]");
    }
    "[REDACTED]".to_owned()
}

/// Input captured during one turn (Codex or Antigravity) to append to the ledger.
#[derive(Clone, Debug, Default)]
pub struct TurnRecord {
    pub turn_id: String,
    pub engine: EngineKind,
    pub model: String,
    pub was_team: bool,
    pub user_prompt: String,
    pub had_images: bool,
    pub files_changed: Vec<FileChangeSummary>,
    pub commands_run: Vec<CommandSummary>,
    pub assistant_answer: String,
    pub team_plan: Option<String>,
    pub team_findings: Vec<String>,
}

impl SessionLedger {
    pub async fn load(db: &Db, session_id: &str) -> Result<Self> {
        if let Some(raw) = db.kv_get(&kv_key(session_id)).await?
            && let Ok(ledger) = serde_json::from_str::<Self>(&raw)
        {
            return Ok(ledger);
        }
        Ok(Self::default())
    }

    pub async fn save(&self, db: &Db, session_id: &str) -> Result<()> {
        let encoded = serde_json::to_string(self)?;
        db.kv_set(&kv_key(session_id), &encoded).await
    }

    pub fn latest_seq(&self) -> u64 {
        self.entries.last().map_or(0, |e| e.seq)
    }

    /// Appends one completed turn and marks its originating engine as synced.
    pub fn record_turn(&mut self, turn: TurnRecord) -> u64 {
        let seq = self.next_seq.max(self.latest_seq() + 1);
        self.next_seq = seq + 1;

        let files_changed = turn
            .files_changed
            .into_iter()
            .take(MAX_FILES_PER_TURN)
            .map(|f| FileChangeSummary {
                path: clipped(&redact_text(&f.path), 240),
                kind: f.kind,
                detail: f.detail.map(|d| clipped(&redact_text(&d), 240)),
            })
            .collect();

        let commands_run = turn
            .commands_run
            .into_iter()
            .take(MAX_CMDS_PER_TURN)
            .map(|c| CommandSummary {
                command: clipped(&redact_text(&c.command), MAX_CMD_CHARS),
                exit_code: c.exit_code,
                output_tail: c
                    .output_tail
                    .map(|o| clipped(&redact_text(&o), MAX_CMD_OUT_CHARS))
                    .filter(|s| !s.trim().is_empty()),
            })
            .collect();

        let entry = LedgerEntry {
            seq,
            turn_id: turn.turn_id,
            timestamp_ms: now_ms(),
            engine: turn.engine,
            model: turn.model.clone(),
            was_team: turn.was_team,
            user_prompt: clipped(&redact_text(turn.user_prompt.trim()), MAX_PROMPT_CHARS),
            had_images: turn.had_images,
            files_changed,
            commands_run,
            assistant_answer: clipped(&redact_text(turn.assistant_answer.trim()), MAX_ANSWER_CHARS),
            team_plan: turn
                .team_plan
                .map(|p| clipped(&redact_text(&p), 1_200))
                .filter(|s| !s.trim().is_empty()),
            team_findings: turn
                .team_findings
                .into_iter()
                .take(8)
                .map(|f| clipped(&redact_text(&f), 400))
                .filter(|s| !s.trim().is_empty())
                .collect(),
        };

        self.entries.push(entry);
        if self.entries.len() > MAX_ENTRIES {
            let excess = self.entries.len() - MAX_ENTRIES;
            self.entries.drain(..excess);
        }

        match turn.engine {
            EngineKind::Antigravity => self.agy_synced_seq = seq,
            EngineKind::Codex => self.codex_synced_seq = seq,
        }
        self.last_engine = Some(turn.engine);
        self.last_model = Some(turn.model);
        seq
    }

    /// Hydrates the ledger from an existing Codex rollout when an older chat
    /// switches engines before the ledger recorded turns. Marks Codex as synced
    /// while leaving `agy_synced_seq = 0` so Antigravity sees the history.
    pub fn hydrate_from_records(&mut self, records: &[Value], default_model: &str) {
        if !self.entries.is_empty() || records.is_empty() {
            return;
        }
        let mut current: Option<TurnRecord> = None;
        let flush = |this: &mut Self, cur: &mut Option<TurnRecord>| {
            if let Some(t) = cur.take()
                && (!t.user_prompt.trim().is_empty()
                    || !t.assistant_answer.trim().is_empty()
                    || !t.files_changed.is_empty())
            {
                this.record_turn(t);
            }
        };

        for rec in records {
            let ty = rec["type"].as_str().unwrap_or_default();
            let turn_id = rec["turnId"]
                .as_str()
                .or_else(|| rec["uuid"].as_str())
                .unwrap_or_default();
            match ty {
                "user" => {
                    let content = &rec["message"]["content"];
                    // Skip tool_result user frames (extract command output tails if helpful).
                    if content
                        .as_array()
                        .is_some_and(|a| a.iter().any(|b| b["type"] == "tool_result"))
                    {
                        if let Some(cur) = &mut current
                            && let Some(blocks) = content.as_array()
                        {
                            for b in blocks {
                                if b["type"] == "tool_result"
                                    && let Some(out) = b["content"].as_str()
                                    && let Some(last_cmd) = cur.commands_run.last_mut()
                                    && last_cmd.output_tail.is_none()
                                {
                                    let tail = tail_chars(out, MAX_CMD_OUT_CHARS);
                                    if !tail.trim().is_empty() {
                                        last_cmd.output_tail = Some(tail);
                                    }
                                    if b["is_error"] == true {
                                        last_cmd.exit_code.get_or_insert(1);
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    let (prompt, has_images) = extract_user_text(content);
                    if prompt.trim().is_empty() && !has_images {
                        continue;
                    }
                    // Start a new turn on each real user prompt.
                    if current
                        .as_ref()
                        .is_some_and(|c| c.turn_id != turn_id || !c.assistant_answer.is_empty())
                    {
                        flush(self, &mut current);
                    }
                    let cur = current.get_or_insert_with(|| TurnRecord {
                        turn_id: turn_id.to_owned(),
                        engine: EngineKind::Codex,
                        model: default_model.to_owned(),
                        ..Default::default()
                    });
                    if cur.user_prompt.is_empty() {
                        cur.user_prompt = prompt;
                    } else if !prompt.is_empty() {
                        cur.user_prompt.push('\n');
                        cur.user_prompt.push_str(&prompt);
                    }
                    cur.had_images |= has_images;
                }
                "assistant" => {
                    let model = rec["message"]["model"]
                        .as_str()
                        .filter(|m| !m.is_empty())
                        .unwrap_or(default_model);
                    let engine = if model.starts_with("gpt-") {
                        EngineKind::Codex
                    } else if model.starts_with("gemini-") || model.starts_with("claude-") {
                        EngineKind::Antigravity
                    } else {
                        EngineKind::Codex
                    };
                    let cur = current.get_or_insert_with(|| TurnRecord {
                        turn_id: turn_id.to_owned(),
                        engine,
                        model: model.to_owned(),
                        ..Default::default()
                    });
                    cur.model = model.to_owned();
                    cur.engine = engine;
                    if let Some(blocks) = rec["message"]["content"].as_array() {
                        for b in blocks {
                            match b["type"].as_str().unwrap_or_default() {
                                "text" => {
                                    if let Some(t) = b["text"].as_str()
                                        && !t.trim().is_empty()
                                    {
                                        if !cur.assistant_answer.is_empty() {
                                            cur.assistant_answer.push('\n');
                                        }
                                        cur.assistant_answer.push_str(t.trim());
                                    }
                                }
                                "tool_use" => {
                                    let name = b["name"].as_str().unwrap_or_default();
                                    let inp = &b["input"];
                                    match name {
                                        "Edit" | "MultiEdit" => {
                                            if let Some(p) = inp["file_path"].as_str() {
                                                cur.files_changed.push(FileChangeSummary {
                                                    path: p.to_owned(),
                                                    kind: "edit".into(),
                                                    detail: None,
                                                });
                                            }
                                        }
                                        "Write" => {
                                            if let Some(p) = inp["file_path"].as_str() {
                                                cur.files_changed.push(FileChangeSummary {
                                                    path: p.to_owned(),
                                                    kind: "add".into(),
                                                    detail: None,
                                                });
                                            }
                                        }
                                        "Bash" => {
                                            if let Some(cmd) = inp["command"].as_str() {
                                                cur.commands_run.push(CommandSummary {
                                                    command: cmd.to_owned(),
                                                    exit_code: None,
                                                    output_tail: None,
                                                });
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    if let Some(team) = rec.get("team").filter(|v| v.is_object()) {
                        cur.was_team = true;
                        if let Some(plan) = team["plan"].as_str().filter(|s| !s.is_empty()) {
                            cur.team_plan = Some(plan.to_owned());
                        }
                        if let Some(ans) = team["answer"].as_str().filter(|s| !s.is_empty()) {
                            cur.assistant_answer = ans.to_owned();
                        }
                    }
                }
                _ => {}
            }
        }
        flush(self, &mut current);
        // Hydrated from Codex rollout: Codex already has these turns, Antigravity has not seen them.
        self.codex_synced_seq = self.latest_seq();
        self.agy_synced_seq = 0;
    }

    /// Creates a branched ledger truncated strictly before `at_turn_id` (or full clone if `None`).
    /// Always clears `agy_session_id` and resets `agy_synced_seq = 0` so the fork starts a clean
    /// Antigravity session with zero future leakage.
    pub fn fork_before(&self, at_turn_id: Option<&str>) -> Self {
        let entries: Vec<LedgerEntry> = match at_turn_id {
            Some(at) => self
                .entries
                .iter()
                .take_while(|e| e.turn_id != at)
                .cloned()
                .collect(),
            None => self.entries.clone(),
        };
        let last_seq = entries.last().map_or(0, |e| e.seq);
        let last_engine = entries.last().map(|e| e.engine);
        let last_model = entries.last().map(|e| e.model.clone());
        Self {
            version: LEDGER_VERSION,
            next_seq: last_seq + 1,
            agy_session_id: None,
            agy_synced_seq: 0,
            codex_synced_seq: last_seq,
            last_engine,
            last_model,
            entries,
        }
    }

    /// Unseen turns to hand off when switching to Antigravity (Gemini/Claude).
    pub fn unseen_for_antigravity(&self) -> Vec<&LedgerEntry> {
        self.entries
            .iter()
            .filter(|e| e.seq > self.agy_synced_seq)
            .collect()
    }

    /// Unseen turns to hand off when switching to Codex (GPT).
    pub fn unseen_for_codex(&self) -> Vec<&LedgerEntry> {
        self.entries
            .iter()
            .filter(|e| e.seq > self.codex_synced_seq)
            .collect()
    }

    /// Formats bounded continuity context for Antigravity, or `None` when
    /// Antigravity is already caught up with every turn in this chat.
    pub fn build_handoff_for_antigravity(
        &self,
        cwd: &Path,
        git_status: Option<&str>,
    ) -> Option<String> {
        let unseen = self.unseen_for_antigravity();
        if unseen.is_empty() {
            return None;
        }
        Some(render_handoff(
            &unseen,
            cwd,
            git_status,
            EngineKind::Antigravity,
            MAX_HANDOFF_BYTES,
        ))
    }

    /// Formats bounded continuity context for Codex (GPT), or `None` when
    /// Codex already executed or synced every turn in this chat.
    pub fn build_handoff_for_codex(&self, cwd: &Path, git_status: Option<&str>) -> Option<String> {
        let unseen = self.unseen_for_codex();
        if unseen.is_empty() {
            return None;
        }
        Some(render_handoff(
            &unseen,
            cwd,
            git_status,
            EngineKind::Codex,
            MAX_HANDOFF_BYTES,
        ))
    }

    /// Compact safe summary of recent conversation turns for Team planning
    /// advisors (checked with `safe_text`).
    pub fn build_handoff_for_team(&self, cwd: &Path) -> Option<Value> {
        if self.entries.is_empty() {
            return None;
        }
        let recent: Vec<&LedgerEntry> = self
            .entries
            .iter()
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let text = render_handoff(
            &recent,
            cwd,
            None,
            EngineKind::Antigravity,
            MAX_TEAM_HANDOFF_BYTES,
        );
        if !safe_text(&text) {
            return None;
        }
        Some(serde_json::json!({
            "turns": recent.len(),
            "lastModel": self.last_model,
            "summary": text
        }))
    }
}

/// Fast, bounded `git status --porcelain=v1 -b` snapshot for cross-engine handoff.
pub async fn workspace_git_snapshot(cwd: &Path) -> Option<String> {
    let mut cmd = tokio::process::Command::new("/usr/bin/git");
    cmd.args([
        "-c",
        "core.fsmonitor=false",
        "status",
        "--porcelain=v1",
        "-b",
        "--untracked-files=normal",
    ])
    .current_dir(cwd)
    .env_clear()
    .env("PATH", "/usr/bin:/bin")
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(2), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = raw.lines().take(32).collect();
    if lines.is_empty() {
        return None;
    }
    let total = raw.lines().count();
    let mut summary = lines.join("\n");
    if total > lines.len() {
        summary.push_str(&format!(
            "\n... ({} more status lines)",
            total - lines.len()
        ));
    }
    Some(redact_text(&summary))
}

fn render_handoff(
    entries: &[&LedgerEntry],
    cwd: &Path,
    git_status: Option<&str>,
    target: EngineKind,
    max_bytes: usize,
) -> String {
    let mut header = String::new();
    header.push_str("<exui_chat_continuity>\n");
    header.push_str(&format!(
        "You are continuing an existing ExUI chat in project `{}` after a model/engine switch to {}.\n",
        cwd.display(),
        target.label()
    ));
    header.push_str(
        "The turns below were already completed in this same chat by previous model(s). \
         Use them as factual process history to understand decisions, files already edited, \
         and commands already run, then continue seamlessly without asking the user to repeat themselves. \
         Verify current files on disk before editing.\n",
    );
    if let Some(git) = git_status.filter(|g| !g.trim().is_empty()) {
        header.push_str("\nCurrent git status:\n");
        header.push_str(git.trim());
        header.push('\n');
    }
    header.push_str("\nPrior turns in this chat (oldest to newest):\n");
    let footer = "</exui_chat_continuity>";

    let budget = max_bytes.saturating_sub(header.len() + footer.len() + 64);
    // Prioritize newest turns with full detail; compact older ones if needed.
    let mut blocks: Vec<String> = Vec::with_capacity(entries.len());
    let mut used = 0usize;
    for (rev_idx, entry) in entries.iter().rev().enumerate() {
        let full = format_entry(entry, rev_idx < 4);
        if used + full.len() <= budget {
            used += full.len();
            blocks.push(full);
        } else {
            let compact = format_entry_compact(entry);
            if used + compact.len() <= budget {
                used += compact.len();
                blocks.push(compact);
            } else if blocks.is_empty() {
                blocks.push(clipped(&compact, budget.max(256)));
                break;
            } else {
                break;
            }
        }
    }
    blocks.reverse();

    let omitted = entries.len().saturating_sub(blocks.len());
    let mut out = header;
    if omitted > 0 {
        out.push_str(&format!(
            "({omitted} earlier turn(s) omitted to stay within context budget.)\n"
        ));
    }
    for b in blocks {
        out.push_str(&b);
    }
    out.push_str(footer);
    out
}

fn format_entry(e: &LedgerEntry, detailed: bool) -> String {
    let mut s = String::new();
    let mode_tag = if e.was_team { " · Agent Team" } else { "" };
    s.push_str(&format!(
        "\n--- Turn #{} ({} · {}{}) ---\n",
        e.seq,
        e.engine.label(),
        e.model,
        mode_tag
    ));
    let prompt = if detailed {
        &e.user_prompt
    } else {
        &clipped(&e.user_prompt, 500)
    };
    if !prompt.is_empty() {
        s.push_str("User: ");
        s.push_str(prompt);
        if e.had_images {
            s.push_str(" [attached image(s)]");
        }
        s.push('\n');
    } else if e.had_images {
        s.push_str("User: [attached image(s)]\n");
    }
    if let Some(plan) = &e.team_plan {
        s.push_str("Team plan: ");
        s.push_str(&clipped(plan, if detailed { 600 } else { 240 }));
        s.push('\n');
    }
    if !e.files_changed.is_empty() {
        s.push_str("Files changed:\n");
        for f in &e.files_changed {
            match &f.detail {
                Some(d) if detailed => {
                    s.push_str(&format!("  - [{}] {} ({})\n", f.kind, f.path, d))
                }
                _ => s.push_str(&format!("  - [{}] {}\n", f.kind, f.path)),
            }
        }
    }
    if !e.commands_run.is_empty() {
        s.push_str("Commands run:\n");
        for c in &e.commands_run {
            let code = c
                .exit_code
                .map_or_else(|| "?".into(), |code| code.to_string());
            s.push_str(&format!("  - `{}` (exit {})\n", c.command, code));
            if detailed && let Some(tail) = &c.output_tail {
                let single_line = tail.replace('\n', " | ");
                s.push_str(&format!("    output: {}\n", clipped(&single_line, 240)));
            }
        }
    }
    if !e.team_findings.is_empty() {
        s.push_str("Open review findings:\n");
        for finding in &e.team_findings {
            s.push_str(&format!("  - {}\n", clipped(finding, 240)));
        }
    }
    if !e.assistant_answer.is_empty() {
        let ans = if detailed {
            clipped(&e.assistant_answer, 2_200)
        } else {
            clipped(&e.assistant_answer, 600)
        };
        s.push_str("Assistant: ");
        s.push_str(&ans);
        s.push('\n');
    }
    s
}

fn format_entry_compact(e: &LedgerEntry) -> String {
    let mut s = format!(
        "\n--- Turn #{} ({}) ---\nUser: {}\n",
        e.seq,
        e.model,
        clipped(&e.user_prompt, 240)
    );
    if !e.files_changed.is_empty() {
        let paths: Vec<&str> = e.files_changed.iter().map(|f| f.path.as_str()).collect();
        s.push_str(&format!("Files: {}\n", paths.join(", ")));
    }
    if !e.commands_run.is_empty() {
        let cmds: Vec<String> = e
            .commands_run
            .iter()
            .take(5)
            .map(|c| {
                format!(
                    "{} ({})",
                    clipped(&c.command, 60),
                    c.exit_code.map_or_else(|| "?".into(), |x| x.to_string())
                )
            })
            .collect();
        s.push_str(&format!("Commands: {}\n", cmds.join("; ")));
    }
    if !e.assistant_answer.is_empty() {
        s.push_str(&format!(
            "Assistant: {}\n",
            clipped(&e.assistant_answer, 320)
        ));
    }
    s
}

fn extract_user_text(content: &Value) -> (String, bool) {
    if let Some(s) = content.as_str() {
        return (s.to_owned(), false);
    }
    let mut texts = Vec::new();
    let mut images = false;
    if let Some(arr) = content.as_array() {
        for b in arr {
            match b["type"].as_str().unwrap_or_default() {
                "text" => {
                    if let Some(t) = b["text"].as_str() {
                        texts.push(t);
                    }
                }
                "image" | "input_image" => images = true,
                _ => {}
            }
        }
    }
    (texts.join("\n"), images)
}

pub fn tail_chars(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    let count = trimmed.chars().count();
    if count <= max_chars {
        return trimmed.to_owned();
    }
    let skip = count - max_chars;
    let out: String = trimmed.chars().skip(skip).collect();
    format!("…{out}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn cross_engine_ledger_tracks_deltas_and_persists() {
        let db = Db::open_memory(&crate::store::APP_MIGRATIONS.join("\n")).unwrap();
        let mut ledger = SessionLedger::default();
        ledger.record_turn(TurnRecord {
            turn_id: "t1".into(),
            engine: EngineKind::Codex,
            model: "gpt-6.2-sol".into(),
            user_prompt: "Add retry logic to client.rs".into(),
            files_changed: vec![FileChangeSummary {
                path: "src/client.rs".into(),
                kind: "edit".into(),
                detail: Some("+14 -2".into()),
            }],
            commands_run: vec![CommandSummary {
                command: "cargo test client".into(),
                exit_code: Some(0),
                output_tail: Some("3 passed".into()),
            }],
            assistant_answer: "Added exponential backoff in src/client.rs and verified tests."
                .into(),
            ..Default::default()
        });
        assert!(ledger.unseen_for_codex().is_empty());
        assert_eq!(ledger.unseen_for_antigravity().len(), 1);

        let handoff = ledger
            .build_handoff_for_antigravity(
                Path::new("/tmp/proj"),
                Some("## main\n M src/client.rs"),
            )
            .unwrap();
        assert!(handoff.contains("gpt-6.2-sol"));
        assert!(handoff.contains("src/client.rs"));
        assert!(handoff.contains("cargo test client"));
        assert!(handoff.contains("3 passed"));
        assert!(handoff.contains("## main"));

        // After Antigravity completes turn 2, Antigravity is synced and Codex sees turn 2.
        ledger.agy_session_id = Some("agy-sid-1".into());
        ledger.record_turn(TurnRecord {
            turn_id: "t2".into(),
            engine: EngineKind::Antigravity,
            model: "gemini-4-neon-xhigh".into(),
            user_prompt: "Now add metrics to client.rs".into(),
            files_changed: vec![FileChangeSummary {
                path: "src/metrics.rs".into(),
                kind: "add".into(),
                detail: Some("+42 -0".into()),
            }],
            assistant_answer: "Created src/metrics.rs and wired retry counters.".into(),
            ..Default::default()
        });
        assert!(ledger.unseen_for_antigravity().is_empty());
        assert_eq!(ledger.unseen_for_codex().len(), 1);
        let to_codex = ledger
            .build_handoff_for_codex(Path::new("/tmp/proj"), None)
            .unwrap();
        assert!(to_codex.contains("src/metrics.rs"));
        assert!(!to_codex.contains("Turn #1"));

        ledger.save(&db, "sess-1").await.unwrap();
        let reloaded = SessionLedger::load(&db, "sess-1").await.unwrap();
        assert_eq!(reloaded, ledger);
    }

    #[test]
    fn redacts_secrets_without_losing_normal_context_or_failing() {
        let text = "Edited src/auth.rs\npassword=super-secret-value-99\nAll 12 tests passed.";
        let cleaned = redact_text(text);
        assert!(safe_text(&cleaned), "{cleaned}");
        assert!(!cleaned.contains("super-secret-value-99"), "{cleaned}");
        assert!(cleaned.contains("Edited src/auth.rs"), "{cleaned}");
        assert!(cleaned.contains("All 12 tests passed."), "{cleaned}");
    }

    #[test]
    fn hydrates_from_codex_transcript_and_forks_cleanly() {
        let records = vec![
            json!({"type":"user","uuid":"t1","turnId":"t1","message":{"role":"user","content":"Check Cargo.toml"}}),
            json!({"type":"assistant","uuid":"a1","turnId":"t1","message":{"role":"assistant","model":"gpt-6.2-sol","content":[{"type":"tool_use","id":"c1","name":"Edit","input":{"file_path":"Cargo.toml"}}]}}),
            json!({"type":"assistant","uuid":"a2","turnId":"t1","message":{"role":"assistant","model":"gpt-6.2-sol","content":[{"type":"text","text":"Updated Cargo.toml."}]}}),
            json!({"type":"user","uuid":"t2","turnId":"t2","message":{"role":"user","content":"Run tests"}}),
            json!({"type":"assistant","uuid":"a3","turnId":"t2","message":{"role":"assistant","model":"gpt-6.2-sol","content":[{"type":"text","text":"All tests passed."}]}}),
        ];
        let mut ledger = SessionLedger::default();
        ledger.hydrate_from_records(&records, "gpt-6.2-sol");
        assert_eq!(ledger.entries.len(), 2);
        assert_eq!(ledger.codex_synced_seq, 2);
        assert_eq!(ledger.agy_synced_seq, 0);
        assert_eq!(ledger.entries[0].files_changed[0].path, "Cargo.toml");

        let forked = ledger.fork_before(Some("t2"));
        assert_eq!(forked.entries.len(), 1);
        assert_eq!(forked.entries[0].turn_id, "t1");
        assert!(forked.agy_session_id.is_none());
        assert_eq!(forked.agy_synced_seq, 0);
    }
}
