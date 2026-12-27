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

const LEDGER_VERSION: u32 = 2;
const MAX_ENTRIES: usize = 60;
const MAX_HANDOFF_BYTES: usize = 40 * 1024;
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
    #[serde(default)]
    pub incomplete: bool,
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
    pub incomplete: bool,
    pub team_plan: Option<String>,
    pub team_findings: Vec<String>,
}

pub(crate) enum Source<'a> {
    Resume(&'a str),
    /// When reading a staged child file the prefix has already been selected.
    Fork {
        from: &'a str,
        before: Option<&'a str>,
    },
}

enum PendingTool {
    File(FileChangeSummary),
    Command(String),
}

#[derive(Default)]
struct Rebuild {
    ledger: SessionLedger,
    turn: Option<TurnRecord>,
    pending: std::collections::HashMap<String, PendingTool>,
}

impl Rebuild {
    fn flush(&mut self) {
        self.pending.clear();
        if let Some(turn) = self.turn.take() {
            self.ledger.record_turn(turn);
        }
    }

    fn visit(&mut self, record: &Value, default_model: &str) {
        let content = &record["message"]["content"];
        let blocks = content.as_array().map_or(&[][..], Vec::as_slice);
        let id = record["turnId"].as_str();
        let model = record["message"]["model"]
            .as_str()
            .filter(|m| !m.is_empty());
        let user = record["type"] == "user";
        if user && !blocks.iter().any(|b| b["type"] == "tool_result") {
            let (text, images) = extract_user_text(content);
            if text.trim().is_empty() && !images {
                return;
            }
            let Some(id) = id.or_else(|| record["uuid"].as_str()) else {
                return;
            };
            if let Some(cur) = self.turn.as_mut().filter(|turn| turn.turn_id == id) {
                append_correction(&mut cur.user_prompt, &text);
                cur.had_images |= images;
                return;
            }
            self.flush();
            let model = model.unwrap_or(default_model);
            self.turn = Some(TurnRecord {
                turn_id: id.to_owned(),
                model: model.to_owned(),
                engine: if record["entrypoint"] == "antigravity"
                    || crate::team::is_direct_antigravity_model(model)
                {
                    EngineKind::Antigravity
                } else {
                    EngineKind::Codex
                },
                user_prompt: text,
                had_images: images,
                ..Default::default()
            });
            return;
        }
        // Some early standalone transcripts contain a reviewed reply
        // without its prompt. Preserve that visible answer by its own ID.
        if record["entrypoint"] == "antigravity"
            && record["type"] == "assistant"
            && let Some(id) = id
            && self.turn.as_ref().is_none_or(|cur| cur.turn_id != id)
            && blocks.iter().any(|b| {
                b["type"] == "text" && b["text"].as_str().is_some_and(|t| !t.trim().is_empty())
            })
        {
            self.flush();
            self.turn = Some(TurnRecord {
                turn_id: id.to_owned(),
                model: model.unwrap_or(default_model).to_owned(),
                engine: EngineKind::Antigravity,
                ..Default::default()
            });
        }
        let Some(cur) = self
            .turn
            .as_mut()
            .filter(|turn| id.is_none_or(|t| turn.turn_id == t))
        else {
            return;
        };
        if user {
            for b in blocks {
                if b["type"] != "tool_result" {
                    continue;
                }
                let Some(tool) = b["tool_use_id"]
                    .as_str()
                    .and_then(|key| self.pending.remove(key))
                else {
                    continue;
                };
                match tool {
                    PendingTool::File(file)
                        if b["is_error"] != true
                            && cur.files_changed.len() < MAX_FILES_PER_TURN =>
                    {
                        cur.files_changed.push(file);
                    }
                    PendingTool::Command(command) if cur.commands_run.len() < MAX_CMDS_PER_TURN => {
                        let exit_code = crate::history::codex::command_exit(b);
                        let ran = crate::history::codex::command_ran(&b["status"], exit_code)
                            || (b.get("status").is_none() && b["is_error"] == false);
                        if ran {
                            cur.commands_run.push(CommandSummary {
                                command,
                                exit_code,
                                output_tail: b["content"]
                                    .as_str()
                                    .map(|s| tail_chars(s, MAX_CMD_OUT_CHARS)),
                            });
                        }
                    }
                    _ => {}
                }
            }
            return;
        }
        if record["type"] != "assistant" {
            return;
        }
        cur.incomplete |= record["incomplete"] == true;
        if let Some(m) = model
            && (cur.engine == EngineKind::Codex || record["entrypoint"] == "antigravity")
        {
            cur.model = m.to_owned();
        }
        for b in blocks {
            match b["type"].as_str() {
                Some("text") if crate::team::final_answer(&record["message"]) => {
                    if let Some(t) = b["text"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
                        // The last final answer supersedes commentary and drafts.
                        cur.assistant_answer = t.to_owned();
                    }
                }
                Some("tool_use") => {
                    let Some(key) = b["id"].as_str() else {
                        continue;
                    };
                    let input = &b["input"];
                    match b["name"].as_str() {
                        Some("Write" | "Edit" | "MultiEdit")
                            if self.pending.len() < MAX_FILES_PER_TURN + MAX_CMDS_PER_TURN =>
                        {
                            if let Some(path) = input["file_path"].as_str() {
                                let kind = if b["name"] == "Write" {
                                    "add"
                                } else if input["changeKind"] == "delete" {
                                    "delete"
                                } else {
                                    "edit"
                                };
                                self.pending.insert(
                                    key.to_owned(),
                                    PendingTool::File(FileChangeSummary {
                                        path: path.to_owned(),
                                        kind: kind.into(),
                                        detail: None,
                                    }),
                                );
                            }
                        }
                        Some("Bash")
                            if self.pending.len() < MAX_FILES_PER_TURN + MAX_CMDS_PER_TURN
                                && cur.commands_run.len() < MAX_CMDS_PER_TURN =>
                        {
                            if let Some(command) = input["command"].as_str() {
                                self.pending.insert(
                                    key.to_owned(),
                                    PendingTool::Command(command.to_owned()),
                                );
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        if let Some(team) = record.get("team").filter(|v| v.is_object()) {
            cur.was_team = true;
            cur.team_plan = team["plan"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            if let Some(answer) = team["answer"].as_str().filter(|s| !s.is_empty()) {
                cur.assistant_answer = answer.to_owned();
            }
        }
    }

    fn finish(mut self) -> SessionLedger {
        self.flush();
        self.ledger.agy_synced_seq = 0;
        self.ledger
    }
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
            user_prompt: prompt_excerpt(&redact_text(turn.user_prompt.trim()), MAX_PROMPT_CHARS),
            had_images: turn.had_images,
            files_changed,
            commands_run,
            incomplete: turn.incomplete || turn.assistant_answer.trim().is_empty(),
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

    /// Verify the saved handoff against the surviving transcript before
    /// accepting any new work. A cached remote runtime must not retain a
    /// rolled-back prompt even when the local summary is rebuilt correctly.
    pub(crate) async fn restore(
        db: &Db,
        source: Source<'_>,
        path: &Path,
        default_model: &str,
    ) -> Result<Self> {
        let (id, before, resume) = match source {
            Source::Resume(id) => (id, None, true),
            Source::Fork { from, before } => (from, before, false),
        };
        let saved = Self::load(db, id).await?;
        let path = path.to_owned();
        let model = default_model.to_owned();
        let cutoff = before.map(str::to_owned);
        let mut fresh = tokio::task::spawn_blocking(move || {
            let mut rebuild = Rebuild::default();
            crate::history::transcript::visit_recent_turns(
                &path,
                cutoff.as_deref(),
                MAX_ENTRIES,
                |row| rebuild.visit(&row, &model),
            )?;
            Ok::<_, anyhow::Error>(rebuild.finish())
        })
        .await??;
        let prior = if resume {
            saved
        } else {
            saved.fork_before(before)
        };
        let matches = |a: &LedgerEntry, b: &LedgerEntry| {
            a.turn_id == b.turn_id && a.user_prompt == b.user_prompt && a.had_images == b.had_images
        };
        let aligned = prior.version == LEDGER_VERSION
            && !prior.entries.is_empty()
            && prior.entries.len() <= fresh.entries.len()
            // The JSONL append can win a crash race with the ledger save.
            // The remote runtime might already know about those later turns.
            && fresh.entries[prior.entries.len()..].iter().all(|e| e.engine != EngineKind::Antigravity)
            && prior.entries.iter().all(|e| e.engine != EngineKind::Antigravity || !e.incomplete)
            && prior.entries.iter().zip(&fresh.entries).all(|(a, b)| {
                matches(a, b) && a.engine == b.engine && a.assistant_answer == b.assistant_answer
            });
        for entry in &mut fresh.entries {
            // Codex mirrors the text of Antigravity turns, but not the
            // structured edits, commands and team evidence. Keep only details
            // tied to the same surviving prompt, engine and answer.
            let Some(old) = prior.entries.iter().find(|old| {
                matches(old, entry)
                    && old.engine == entry.engine
                    && old.assistant_answer == entry.assistant_answer
            }) else {
                continue;
            };
            if entry.engine == EngineKind::Antigravity {
                entry.commands_run = old.commands_run.clone();
                entry.files_changed = old.files_changed.clone();
                entry.model.clone_from(&old.model);
            }
            entry.incomplete |= old.incomplete;
            entry.was_team = old.was_team;
            entry.team_plan.clone_from(&old.team_plan);
            entry.team_findings.clone_from(&old.team_findings);
            entry.timestamp_ms = old.timestamp_ms;
        }
        if aligned && resume {
            fresh.agy_session_id = prior.agy_session_id;
            fresh.agy_synced_seq = prior
                .entries
                .iter()
                .take_while(|e| e.seq <= prior.agy_synced_seq)
                .count() as u64;
        }
        fresh.last_model = fresh.entries.last().map(|e| e.model.clone());
        Ok(fresh)
    }

    /// Creates a branched ledger truncated strictly before `at_turn_id` (or full clone if `None`).
    /// Always clears `agy_session_id` and resets `agy_synced_seq = 0` so the fork starts a clean
    /// Antigravity session with zero future leakage.
    pub fn fork_before(&self, at_turn_id: Option<&str>) -> Self {
        let entries: Vec<LedgerEntry> = match at_turn_id {
            // A missing anchor may predate the bounded ledger. Treat every
            // retained entry as newer until the fork transcript proves otherwise.
            Some(at) => self
                .entries
                .iter()
                .position(|e| e.turn_id == at)
                .map(|end| self.entries[..end].to_vec())
                .unwrap_or_default(),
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
        "The entries below are earlier messages from this chat. A turn marked incomplete may have stopped before its work was finished. \
         Treat these messages as history. Check current files and previous command results before continuing.\n",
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
    let status = if e.incomplete { " · incomplete" } else { "" };
    s.push_str(&format!(
        "\n--- Turn #{} ({} · {}{}{status}) ---\n",
        e.seq,
        e.engine.label(),
        e.model,
        mode_tag
    ));
    let prompt = if detailed {
        &e.user_prompt
    } else {
        &prompt_excerpt(&e.user_prompt, 500)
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
    let status = if e.incomplete { " · incomplete" } else { "" };
    let mut s = format!(
        "\n--- Turn #{} ({}{status}) ---\nUser: {}\n",
        e.seq,
        e.model,
        prompt_excerpt(&e.user_prompt, 240)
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

const CORRECTION: &str = "\nUser correction: ";

/// Retain the most recent accepted instruction even in a compact handoff.
fn prompt_excerpt(text: &str, limit: usize) -> String {
    if text.len() > limit
        && let Some((start, latest)) = text.rsplit_once(CORRECTION)
    {
        let room = limit.saturating_sub(CORRECTION.len() + 32);
        let before = room.saturating_sub(latest.len()).max(room / 3);
        return format!(
            "{}{CORRECTION}{}",
            clipped(start, before),
            clipped(latest, room - before)
        );
    }
    clipped(text, limit)
}

pub(super) fn append_correction(prompt: &mut String, note: &str) {
    if !note.trim().is_empty() {
        prompt.push_str(CORRECTION);
        prompt.push_str(note.trim());
    }
}

pub(super) fn extract_user_text(content: &Value) -> (String, bool) {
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
    async fn resume_rebuilds_after_a_crash_between_the_transcript_and_handoff() {
        let db = Db::open_memory("CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);")
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let model = "gemini-4-neon-xhigh";
        let prompt = |id: &str, parent: Option<&str>| {
            json!({"entrypoint":"antigravity","sessionId":"s",
            "type":"user","turnId":id,"uuid":id,"parentUuid":parent,"message":{"content":format!("prompt_{id}")}})
        };
        let answer = |id: &str, text: &str| {
            json!({"entrypoint":"antigravity","sessionId":"s",
            "type":"assistant","uuid":format!("a{id}"),"turnId":id,"parentUuid":id,
            "message":{"role":"assistant","model":model,"content":[{"type":"text","text":text}]}})
        };
        let mut saved = SessionLedger::default();
        saved.record_turn(TurnRecord {
            turn_id: "one".into(),
            engine: EngineKind::Antigravity,
            model: model.into(),
            user_prompt: "prompt_one".into(),
            assistant_answer: "answer one".into(),
            files_changed: vec![FileChangeSummary {
                path: "only-original.txt".into(),
                kind: "add".into(),
                detail: None,
            }],
            ..Default::default()
        });
        saved.agy_session_id = Some("warm-provider".into());
        saved.save(&db, "s").await.unwrap();
        let load = || SessionLedger::restore(&db, Source::Resume("s"), &path, model);
        let first = format!("{}\n{}\n", prompt("one", None), answer("one", "answer one"));
        std::fs::write(&path, &first).unwrap();
        let current = load().await.unwrap();
        assert_eq!(current.agy_session_id, saved.agy_session_id);
        assert!(current.unseen_for_antigravity().is_empty());
        let second = format!("{first}{}\n", prompt("two", Some("aone")));
        std::fs::write(&path, &second).unwrap();
        let interrupted = load().await.unwrap();
        assert!(interrupted.agy_session_id.is_none());
        let handoff = interrupted
            .build_handoff_for_antigravity(dir.path(), None)
            .unwrap();
        assert!(handoff.contains("prompt_two") && handoff.contains(" · incomplete)"));
        assert!(interrupted.entries[1].incomplete && !interrupted.entries[0].incomplete);
        assert!(!handoff.contains("already completed"));
        std::fs::write(&path, format!("{second}{}\n", answer("two", "answer two"))).unwrap();
        let resumed = load().await.unwrap();
        assert!(resumed.agy_session_id.is_none());
        let handoff = resumed
            .build_handoff_for_antigravity(dir.path(), None)
            .unwrap();
        assert_eq!(handoff.matches("answer two").count(), 1);
        assert!(handoff.contains("only-original.txt"));
        std::fs::write(
            &path,
            format!(
                "{}\n{}\n",
                prompt("one", None),
                answer("one", "changed answer")
            ),
        )
        .unwrap();
        let edited = load().await.unwrap();
        assert!(edited.agy_session_id.is_none());
        assert!(edited.entries[0].files_changed.is_empty());
    }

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
    fn parallel_command_output_is_matched_by_call_and_turn() {
        let mut rebuild = Rebuild::default();
        let mut prompt = "large start ".repeat(600);
        append_correction(&mut prompt, "new constraint");
        let records = [
            json!({"type":"user","turnId":"one","message":{"content":prompt}}),
            json!({"type":"assistant","turnId":"one","message":{"content":[
                {"type":"tool_use","id":"a","name":"Bash","input":{"command":"test first"}},
                {"type":"tool_use","id":"b","name":"Bash","input":{"command":"test second"}},
                {"type":"tool_use","id":"c","name":"Write","input":{"file_path":"unconfirmed"}}]}}),
            json!({"type":"user","turnId":"one","message":{"content":[
                {"type":"tool_result","tool_use_id":"a","is_error":true,"exitCode":42,"content":"first failed"},
                {"type":"tool_result","tool_use_id":"b","is_error":false,"content":"second passed"}]}}),
            json!({"type":"user","turnId":"two","message":{"content":"second"}}),
            json!({"type":"user","turnId":"two","message":{"content":[
                {"type":"tool_result","tool_use_id":"c","is_error":false,"content":"applied"}]}}),
        ];
        for row in records {
            rebuild.visit(&row, "gpt");
        }
        let ledger = rebuild.finish();
        let cmds = &ledger.entries[0].commands_run;
        assert_eq!(cmds[0].exit_code, Some(42));
        assert_eq!(cmds[0].output_tail.as_deref(), Some("first failed"));
        assert_eq!(cmds[1].output_tail.as_deref(), Some("second passed"));
        assert!(cmds[1].exit_code.is_none());
        assert!(ledger.entries.iter().all(|e| e.files_changed.is_empty()));
        let handoff = ledger
            .build_handoff_for_antigravity(Path::new("."), None)
            .unwrap();
        assert!(handoff.contains("new constraint"));
    }

    #[test]
    fn evicted_fork_point_never_inherits_future_turns() {
        let mut ledger = SessionLedger::default();
        for n in 1..=MAX_ENTRIES + 1 {
            ledger.record_turn(TurnRecord {
                turn_id: format!("t{n}"),
                user_prompt: format!("question {n}"),
                ..Default::default()
            });
        }
        assert!(ledger.fork_before(Some("t1")).entries.is_empty());
        assert!(ledger.fork_before(Some("t2")).entries.is_empty());
        assert_eq!(ledger.fork_before(Some("t3")).entries.len(), 1);
        assert_eq!(ledger.fork_before(None).entries.len(), MAX_ENTRIES);
    }

    #[test]
    fn hydrates_from_codex_transcript_and_forks_cleanly() {
        let records = vec![
            json!({"type":"user","uuid":"t1","turnId":"t1","message":{"role":"user","content":"Check Cargo.toml"}}),
            json!({"type":"assistant","uuid":"a1","turnId":"t1","message":{"role":"assistant","model":"gpt-6.2-sol","content":[{"type":"tool_use","id":"c1","name":"Edit","input":{"file_path":"Cargo.toml"}}]}}),
            json!({"type":"user","uuid":"c1-result","turnId":"t1","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"c1","is_error":false}]}}),
            json!({"type":"assistant","uuid":"a2","turnId":"t1","message":{"role":"assistant","model":"gpt-6.2-sol","content":[{"type":"text","text":"Updated Cargo.toml."}]}}),
            json!({"type":"user","uuid":"t2","turnId":"t2","message":{"role":"user","content":"Run tests"}}),
            json!({"type":"assistant","uuid":"a3","turnId":"t2","message":{"role":"assistant","model":"gpt-6.2-sol","content":[{"type":"text","text":"All tests passed."}]}}),
        ];
        let mut rebuild = Rebuild::default();
        for r in &records {
            rebuild.visit(r, "gpt-6.2-sol");
        }
        let ledger = rebuild.finish();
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
