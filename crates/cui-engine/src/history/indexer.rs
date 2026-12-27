//! Incremental index of session transcripts.
//!
//! Transcripts are append-only JSONL or compressed snapshots, so each file is parsed
//! once and afterwards only from its stored byte offset. A file that shrank or was replaced
//! (inode change) is reparsed from scratch. A partial last line (being written) is left for the
//! next pass.

use super::codex::{self, Event};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use ts_rs::TS;

use crate::store::Db;

const FIRST_PROMPT_MAX_CHARS: usize = 240;
/// Each message is searchable up to this many characters (bounds the index on huge pastes).
const SEARCH_TEXT_MAX_CHARS: usize = 4000;
/// Around a match in a search snippet, in tokens.
const SNIPPET_TOKENS: i64 = 12;
/// Marks the matched words in a snippet (private-use characters that don't occur in real text).
pub const MATCH_START: char = '\u{E000}';
pub const MATCH_END: char = '\u{E001}';

/// One indexed session, as listed in the UI.
#[derive(Debug, Clone, Serialize, Deserialize, TS, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionSummary {
    pub session_id: String,
    #[ts(skip)]
    #[serde(skip)]
    pub path: PathBuf,
    pub cwd: Option<String>,
    pub title: String,
    /// custom | ai | prompt | none
    pub title_source: String,
    pub first_prompt: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub git_branch: Option<String>,
    pub version: Option<String>,
    pub entrypoint: Option<String>,
    pub leaf_uuid: Option<String>,
    #[ts(type = "number")]
    pub message_count: i64,
    pub cost_usd: Option<f64>,
    pub model: Option<String>,
    pub forked_from: Option<String>,
    #[ts(type = "number")]
    pub size: i64,
    /// For a search: where the words were found in the conversation, matched words between
    /// `MATCH_START` and `MATCH_END` (absent when the title, prompt or folder matched).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    #[ts(optional)]
    pub snippet: Option<String>,
}

impl SessionSummary {
    /// Pass this pair to the next page as `before`. A bare date still
    /// means strictly before that instant for existing callers.
    pub fn list_cursor(&self) -> String {
        format!(
            "{}|{}",
            self.updated_at.as_deref().unwrap_or_default(),
            self.session_id
        )
    }

    pub fn is_codex(&self) -> bool {
        codex::thread_id(&self.path).is_some()
    }

    pub fn is_archived(&self) -> bool {
        self.is_codex()
            && self
                .path
                .parent()
                .is_some_and(|p| p.ends_with("archived_sessions"))
    }
}

/// A message to make searchable, collected while parsing (not part of the saved parse state).
#[derive(Debug, Clone, PartialEq)]
pub struct SearchText {
    pub uuid: Option<String>,
    pub role: &'static str,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
struct TokenSample {
    origin: String,
    stamp: String,
    total: i64,
    day: String,
    project: String,
    model: String,
    tokens: i64,
}

/// Parse state carried between incremental passes (stored as JSON in `files.state`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Accumulator {
    pub session_id: Option<String>,
    pub cwd: Option<String>,
    pub custom_title: Option<String>,
    pub ai_title: Option<String>,
    pub first_prompt: Option<String>,
    pub last_prompt: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub git_branch: Option<String>,
    pub version: Option<String>,
    pub entrypoint: Option<String>,
    pub leaf_uuid: Option<String>,
    pub message_count: i64,
    pub cost_usd: Option<f64>,
    pub model: Option<String>,
    pub forked_from: Option<String>,
    /// Messages parsed in this pass, waiting to be written to the search index.
    #[serde(skip)]
    pub search: Vec<SearchText>,
    #[serde(skip)]
    usage: Vec<TokenSample>,
    #[serde(default)]
    native: codex::State,
    #[serde(default)]
    turn_starts: Vec<i64>,
    #[serde(skip)]
    rollback_to: Option<i64>,
    #[serde(default)]
    seen_in_turn: std::collections::HashSet<String>,
}

/// Only the fields the index needs; everything else is skipped by serde.
#[derive(Deserialize)]
struct Record<'a> {
    #[serde(rename = "type", borrow)]
    ty: Option<&'a str>,
    #[serde(rename = "sessionId", borrow)]
    session_id: Option<&'a str>,
    #[serde(borrow)]
    timestamp: Option<&'a str>,
    #[serde(borrow)]
    uuid: Option<&'a str>,
    cwd: Option<String>,
    #[serde(rename = "gitBranch")]
    git_branch: Option<String>,
    version: Option<String>,
    entrypoint: Option<String>,
    #[serde(rename = "isMeta")]
    is_meta: Option<bool>,
    #[serde(rename = "isSidechain")]
    is_sidechain: Option<bool>,
    #[serde(rename = "isCompactSummary")]
    is_compact_summary: Option<bool>,
    #[serde(rename = "customTitle")]
    custom_title: Option<String>,
    #[serde(rename = "aiTitle")]
    ai_title: Option<String>,
    summary: Option<String>,
    #[serde(rename = "leafUuid")]
    leaf_uuid: Option<String>,
    #[serde(rename = "lastPrompt")]
    last_prompt: Option<String>,
    #[serde(rename = "totalCostUSD")]
    total_cost_usd: Option<f64>,
    #[serde(borrow)]
    message: Option<&'a RawValue>,
    #[serde(borrow)]
    sessions: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct MessageHead {
    content: Option<serde_json::Value>,
    model: Option<String>,
}

#[derive(Deserialize)]
struct DerivedSession {
    id: String,
}

impl Accumulator {
    fn record_usage(&mut self, stamp: Option<&str>, total: i64, model: Option<&str>) {
        // Modern and compatibility records can report the same counter.
        // Update the baseline even when the older measurement is undated.
        let prior = self.native.tokens.replace(total);
        let delta = match prior {
            Some(previous) if previous == total => return,
            Some(previous) if previous < total => total - previous,
            _ => total, // first observation, or the provider reset its counter
        };
        let Some(stamp) = stamp else { return };
        let Some(time) =
            time::OffsetDateTime::parse(stamp, &time::format_description::well_known::Rfc3339)
                .ok()
                .and_then(|t| t.checked_to_offset(time::UtcOffset::UTC))
        else {
            return;
        };
        // A native fork can contain an exact copy of previously metered turns.
        let origin = self
            .native
            .turn
            .as_deref()
            .filter(|id| uuid::Uuid::parse_str(id).is_ok())
            .or(self.session_id.as_deref());
        let Some(origin) = origin else { return };
        self.usage.push(TokenSample {
            origin: origin.to_owned(),
            stamp: stamp.to_owned(),
            total,
            day: time.date().to_string(),
            project: self.cwd.as_deref().unwrap_or("(unknown)").to_owned(),
            model: model
                .or(self.native.model.as_deref())
                .unwrap_or("(unknown)")
                .to_owned(),
            tokens: delta,
        });
    }

    fn native_event(&mut self, ts: Option<String>, event: Event) {
        if let Event::Usage { total, model } = &event {
            self.record_usage(ts.as_deref(), *total, model.as_deref());
        }
        if let Some(ts) = ts {
            self.created_at.get_or_insert_with(|| ts.clone());
            self.updated_at = Some(ts);
        }
        if self.native.began_turn {
            self.turn_starts.push(self.message_count);
            self.seen_in_turn.clear();
        }
        match event {
            Event::Meta(p) => {
                self.session_id = p["id"].as_str().map(str::to_owned);
                self.cwd = p["cwd"].as_str().map(str::to_owned);
                self.version = p["cli_version"].as_str().map(str::to_owned);
                self.entrypoint = p["source"]
                    .as_str()
                    .or(p["originator"].as_str())
                    .map(str::to_owned);
                self.git_branch = p
                    .pointer("/git/branch")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned);
                self.forked_from = p["forked_from_id"].as_str().map(str::to_owned);
            }
            Event::Context(p) => {
                if let Some(dir) = p["cwd"].as_str() {
                    self.cwd = Some(dir.to_owned());
                }
                self.model = self.native.model.clone();
            }
            Event::Rollback(n) => {
                let cut = self.turn_starts.len().saturating_sub(n);
                if let Some(&count) = self.turn_starts.get(cut) {
                    let flushed = self.message_count - self.search.len() as i64;
                    if count < flushed {
                        self.rollback_to = Some(count);
                    }
                    self.search
                        .truncate(count.saturating_sub(flushed).max(0) as usize);
                    self.message_count = count;
                    if count == 0 {
                        self.first_prompt = None;
                    }
                    self.leaf_uuid = None;
                    self.turn_starts.truncate(cut);
                    self.seen_in_turn.clear();
                }
            }
            Event::Entry(e) => {
                let Some((role, raw)) = e.text else {
                    return;
                };
                let text = raw.trim();
                if !self.seen_in_turn.insert(e.id.clone()) {
                    return;
                }
                self.leaf_uuid = Some(e.id.clone());
                if role == "user" && !text.is_empty() && self.first_prompt.is_none() {
                    self.first_prompt = Some(truncate(text, FIRST_PROMPT_MAX_CHARS));
                }
                self.message_count += 1;
                self.search.push(SearchText {
                    uuid: Some(e.id),
                    role,
                    text: truncate(text, SEARCH_TEXT_MAX_CHARS),
                });
            }
            _ => {}
        }
    }

    fn apply(&mut self, line: &str, expected: Option<&str>) {
        let Ok(rec) = serde_json::from_str::<Record>(line) else {
            return;
        };
        let Some(ty) = rec.ty else { return };
        if rec.entrypoint.as_deref() == Some("antigravity") && rec.session_id != expected {
            return;
        }
        if self.session_id.is_none() {
            self.session_id = rec.session_id.map(str::to_owned);
        }
        match ty {
            "custom-title" => {
                if let Some(t) = rec.custom_title.filter(|t| !t.trim().is_empty()) {
                    self.custom_title = Some(t);
                }
            }
            "ai-title" => {
                if let Some(t) = rec.ai_title.filter(|t| !t.trim().is_empty()) {
                    self.ai_title = Some(t);
                }
            }
            // Older CLI versions wrote `{type: summary, summary, leafUuid}`.
            "summary" => {
                if let Some(t) = rec.summary.filter(|t| !t.trim().is_empty()) {
                    self.ai_title = Some(t);
                }
            }
            "last-prompt" => {
                if rec.leaf_uuid.is_some() {
                    self.leaf_uuid = rec.leaf_uuid;
                }
                if rec.last_prompt.is_some() {
                    self.last_prompt = rec
                        .last_prompt
                        .map(|p| truncate(&p, FIRST_PROMPT_MAX_CHARS));
                }
            }
            "cost-state" => {
                if rec.total_cost_usd.is_some() {
                    self.cost_usd = rec.total_cost_usd;
                }
            }
            "derived-from" => {
                if self.forked_from.is_none()
                    && let Some(raw) = rec.sessions
                    && let Ok(list) = serde_json::from_str::<Vec<DerivedSession>>(raw.get())
                {
                    self.forked_from = list.into_iter().next().map(|s| s.id);
                }
            }
            "user" | "assistant" | "system" | "attachment" | "progress" => {
                if rec.is_sidechain == Some(true) {
                    return;
                }
                if let Some(ts) = rec.timestamp {
                    if self.created_at.is_none() {
                        self.created_at = Some(ts.to_owned());
                    }
                    self.updated_at = Some(ts.to_owned());
                }
                if self.cwd.is_none() {
                    self.cwd = rec.cwd;
                }
                if rec.git_branch.is_some() {
                    self.git_branch = rec.git_branch;
                }
                if rec.version.is_some() {
                    self.version = rec.version;
                }
                let legacy = rec.entrypoint.as_deref() != Some("antigravity");
                if self.entrypoint.is_none() {
                    self.entrypoint = rec.entrypoint;
                }
                match ty {
                    "user" if rec.is_meta != Some(true) && rec.is_compact_summary != Some(true) => {
                        if let Some(text) =
                            rec.message.and_then(|raw| user_prompt_text(raw, legacy))
                        {
                            self.message_count += 1;
                            if self.first_prompt.is_none() {
                                self.first_prompt = Some(truncate(&text, FIRST_PROMPT_MAX_CHARS));
                            }
                            self.search.push(SearchText {
                                uuid: rec.uuid.map(str::to_owned),
                                role: "user",
                                text: truncate(&text, SEARCH_TEXT_MAX_CHARS),
                            });
                        }
                    }
                    "assistant" => {
                        if let Some(raw) = rec.message
                            && let Ok(head) = serde_json::from_str::<MessageHead>(raw.get())
                        {
                            if let Some(model) = head.model.filter(|m| !m.starts_with('<')) {
                                self.model = Some(model);
                            }
                            if has_text_block(head.content.as_ref()) {
                                self.message_count += 1;
                                let text = text_blocks(head.content.as_ref());
                                if !text.trim().is_empty() {
                                    self.search.push(SearchText {
                                        uuid: rec.uuid.map(str::to_owned),
                                        role: "assistant",
                                        text: truncate(&text, SEARCH_TEXT_MAX_CHARS),
                                    });
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    pub fn summary(
        &self,
        path: &Path,
        size: i64,
        sidecar_title: Option<String>,
    ) -> Option<SessionSummary> {
        let session_id = self.session_id.clone().or_else(|| file_session_id(path))?;
        let (title, source) = if let Some(t) = &self.custom_title {
            (t.clone(), "custom")
        } else if let Some(t) = sidecar_title {
            (t, "custom")
        } else if let Some(t) = &self.ai_title {
            (t.clone(), "ai")
        } else if let Some(t) = self.first_prompt.as_ref().or(self.last_prompt.as_ref()) {
            (first_line(t), "prompt")
        } else {
            ("Untitled session".to_owned(), "none")
        };
        Some(SessionSummary {
            session_id,
            path: path.to_owned(),
            cwd: self.cwd.clone(),
            title,
            title_source: source.to_owned(),
            first_prompt: self.first_prompt.clone(),
            created_at: self.created_at.clone(),
            updated_at: self.updated_at.clone(),
            git_branch: self.git_branch.clone(),
            version: self.version.clone(),
            entrypoint: self.entrypoint.clone(),
            leaf_uuid: self.leaf_uuid.clone(),
            message_count: self.message_count,
            cost_usd: self.cost_usd,
            model: self.model.clone(),
            forked_from: self.forked_from.clone(),
            size,
            snippet: None,
        })
    }
}

/// Text of a real user prompt (not tool results, not injected `<command…>`/`<system…>` blocks).
fn user_prompt_text(raw: &RawValue, legacy: bool) -> Option<String> {
    let head: MessageHead = serde_json::from_str(raw.get()).ok()?;
    let text = match head.content? {
        serde_json::Value::String(s) => s,
        serde_json::Value::Array(blocks) => {
            if blocks
                .iter()
                .any(|b| b.get("type").and_then(|t| t.as_str()) == Some("tool_result"))
            {
                return None;
            }
            blocks
                .iter()
                .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
                .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                .filter(|t| !legacy || (!super::legacy_context(t) && !super::legacy_command(t)))
                .collect::<Vec<_>>()
                .join("\n")
        }
        _ => return None,
    };
    let trimmed = text.trim();
    if trimmed.is_empty()
        || (legacy
            && (super::legacy_context(trimmed)
                || super::legacy_command(trimmed)
                || trimmed.starts_with("[Request interrupted by user")))
    {
        return None;
    }
    Some(trimmed.to_owned())
}

/// The text blocks of an assistant message, one paragraph each.
fn text_blocks(content: Option<&serde_json::Value>) -> String {
    content
        .and_then(|c| c.as_array())
        .map(|blocks| {
            blocks
                .iter()
                .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
                .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("\n\n")
        })
        .unwrap_or_default()
}

/// What a search box query means to FTS5: every word must occur (the last one may be the start of
/// a word, since you're still typing it). Words only, so FTS syntax in the input can't misfire.
pub fn fts_query(text: &str) -> Option<String> {
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let (last, rest) = words.split_last()?;
    let mut q: Vec<String> = rest.iter().map(|w| format!("\"{w}\"")).collect();
    q.push(format!("\"{last}\"*"));
    Some(q.join(" "))
}

fn has_text_block(content: Option<&serde_json::Value>) -> bool {
    content.and_then(|c| c.as_array()).is_some_and(|blocks| {
        blocks
            .iter()
            .any(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
    })
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max).collect();
        out.push('…');
        out
    }
}

fn first_line(s: &str) -> String {
    truncate(
        s.lines().find(|l| !l.trim().is_empty()).unwrap_or(s).trim(),
        120,
    )
}

fn file_session_id(path: &Path) -> Option<String> {
    codex::thread_id(path)
        .or_else(|| path.file_stem()?.to_str())
        .map(str::to_owned)
}

fn sidecar_title(path: &Path) -> Option<String> {
    let dir = path.with_extension("");
    let raw = std::fs::read_to_string(dir.join("custom-title.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    v.get("customTitle")
        .and_then(|t| t.as_str())
        .map(str::to_owned)
        .filter(|t| !t.trim().is_empty())
}

/// Parses complete lines from `offset` and returns the new offset (end of the last complete line).
pub fn parse_from(path: &Path, offset: u64, acc: &mut Accumulator) -> std::io::Result<u64> {
    let mut file = codex::open(path)?;
    let mut stream = codex::Reader::new(&mut file, codex::compressed(path))?;
    stream.position_at(offset)?;
    let mut reader = BufReader::with_capacity(1 << 20, stream);
    let id = codex::thread_id(path);
    let mut pos = offset;
    let mut buf = Vec::with_capacity(64 * 1024);
    loop {
        buf.clear();
        let n = reader.by_ref().read_until(b'\n', &mut buf)?;
        if n == 0 || buf.last() != Some(&b'\n') {
            break; // EOF or a partial line still being written
        }
        pos += n as u64;
        if let Ok(line) = std::str::from_utf8(&buf) {
            if let Some((ts, event)) = acc.native.parse(line, pos - n as u64, true) {
                // A fork may include the parent metadata. Never assign its ID to this file.
                if let Event::Meta(meta) = &event
                    && let Some(id) = id
                    && meta["id"] != id
                {
                    acc.native.subagent = false;
                    continue;
                }
                acc.native_event(ts, event);
                if acc.native.subagent {
                    break;
                }
            } else if id.is_none() {
                acc.apply(line.trim_end(), path.file_stem().and_then(|s| s.to_str()));
            }
        }
    }
    Ok(pos)
}

#[derive(Debug, Default, Clone, Copy, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScanStats {
    pub files: u32,
    pub parsed: u32,
    pub removed: u32,
}

#[derive(Clone)]
pub struct Indexer {
    db: Db,
    projects_dir: PathBuf,
    /// FSEvents reports resolved paths (e.g. /private/var/… for /var/…).
    projects_canonical: PathBuf,
    extra_dir: Option<(PathBuf, PathBuf)>,
    writes: Arc<Mutex<()>>,
    names: Arc<RwLock<HashMap<String, String>>>,
}

impl Indexer {
    pub fn new(db: Db, projects_dir: PathBuf) -> Self {
        let projects_canonical =
            std::fs::canonicalize(&projects_dir).unwrap_or_else(|_| projects_dir.clone());
        Self {
            db,
            projects_dir,
            projects_canonical,
            extra_dir: None,
            writes: Default::default(),
            names: Default::default(),
        }
    }

    pub fn with_extra_dir(mut self, dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        let canonical = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        self.extra_dir = Some((dir, canonical));
        self
    }

    pub fn projects_dir(&self) -> &Path {
        &self.projects_dir
    }

    pub fn extra_dir(&self) -> Option<&Path> {
        self.extra_dir.as_ref().map(|(d, _)| d.as_path())
    }

    pub(super) fn archives_dir(&self) -> PathBuf {
        self.projects_dir.with_file_name("archived_sessions")
    }

    pub(super) fn titles_path(&self) -> PathBuf {
        self.projects_dir.with_file_name("session_index.jsonl")
    }

    pub fn is_transcript(&self, path: &Path) -> bool {
        let native = codex::thread_id(path).is_some();
        let in_primary = [&self.projects_dir, &self.projects_canonical]
            .iter()
            .any(|dir| {
                (native && path.parent() == Some(dir.with_file_name("archived_sessions").as_path()))
                    || path.strip_prefix(dir).is_ok_and(|relative| {
                        let depth = relative.components().count();
                        (native && (1..=4).contains(&depth))
                            || (depth == 2 && path.extension().is_some_and(|ext| ext == "jsonl"))
                    })
            });
        if in_primary {
            return true;
        }
        if let Some((extra, extra_canon)) = &self.extra_dir {
            return [extra, extra_canon].iter().any(|dir| {
                path.strip_prefix(dir).is_ok_and(|relative| {
                    relative.components().count() == 2
                        && path.extension().is_some_and(|ext| ext == "jsonl")
                })
            });
        }
        false
    }

    fn list_transcripts(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut dirs = vec![(self.projects_dir.clone(), 3), (self.archives_dir(), 0)];
        if let Some((extra, _)) = &self.extra_dir {
            dirs.push((extra.clone(), 2));
        }
        while let Some((dir, depth)) = dirs.pop() {
            let Ok(files) = std::fs::read_dir(dir) else {
                continue;
            };
            for f in files.flatten() {
                let Ok(ty) = f.file_type() else {
                    continue;
                };
                if ty.is_dir() && depth > 0 {
                    dirs.push((f.path(), depth - 1));
                } else if ty.is_file() && self.is_transcript(&f.path()) {
                    out.push(f.path());
                }
            }
        }
        // Newest rollouts appear first during cold indexing.
        out.sort_unstable_by(|a, b| b.cmp(a));
        out
    }

    fn read_names(&self) -> HashMap<String, String> {
        let mut names = HashMap::new();
        if let Ok(file) = codex::open(&self.titles_path()) {
            for line in BufReader::new(file).lines().map_while(Result::ok) {
                let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
                    continue;
                };
                if let (Some(id), Some(name)) = (v["id"].as_str(), v["thread_name"].as_str()) {
                    if name.trim().is_empty() {
                        names.remove(id);
                    } else {
                        names.insert(id.to_owned(), truncate(name, FIRST_PROMPT_MAX_CHARS));
                    }
                }
            }
        }
        names
    }

    /// Full reconcile: index new/changed files, drop rows of deleted files. Cheap when nothing
    /// changed (one stat per file).
    pub async fn scan(&self) -> Result<ScanStats> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || this.scan_blocking()).await?
    }

    fn scan_blocking(&self) -> Result<ScanStats> {
        let mut stats = ScanStats::default();
        let files = self.list_transcripts();
        let names = self.read_names();
        let mut changed: std::collections::HashSet<String> = {
            let mut prior = self.names.write().unwrap_or_else(|e| e.into_inner());
            let diff = prior
                .keys()
                .chain(names.keys())
                .filter(|k| prior.get(*k) != names.get(*k))
                .cloned()
                .collect();
            *prior = names;
            diff
        };
        // After a restart the in-memory map is empty. Include custom names
        // still present in the cache but cleared while the app was closed.
        let saved = self.db.call_blocking(|c| {
            let mut st =
                c.prepare("SELECT session_id, title FROM sessions WHERE title_source='custom'")?;
            st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()
        })?;
        {
            let names = self.names.read().unwrap_or_else(|e| e.into_inner());
            for (id, prior) in saved {
                if names.get(&id) != Some(&prior) {
                    changed.insert(id);
                }
            }
        }
        stats.files = files.len() as u32;
        for path in &files {
            match self.update_blocking(
                path,
                codex::thread_id(path).is_some_and(|id| changed.contains(id)),
            ) {
                Ok(true) => stats.parsed += 1,
                Ok(false) => {}
                Err(e) => tracing::warn!(path = %path.display(), error = %e, "index update failed"),
            }
        }
        let known: Vec<String> = self.db.call_blocking(|c| {
            let mut st = c.prepare("SELECT path FROM files")?;
            st.query_map([], |r| r.get::<_, String>(0))?.collect()
        })?;
        for p in known {
            if !Path::new(&p).exists() {
                self.remove_blocking(Path::new(&p))?;
                stats.removed += 1;
            }
        }
        Ok(stats)
    }

    /// Updates one file; returns the session id when anything changed.
    pub async fn update(&self, path: PathBuf) -> Result<Option<String>> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || {
            if !this.is_transcript(&path) {
                return Ok(None);
            }
            // FSEvents may emit the canonical path (e.g. /private/var instead of /var).
            let path = if let Ok(suffix) = path.strip_prefix(&this.projects_canonical) {
                this.projects_dir.join(suffix)
            } else if let Some((extra, extra_canon)) = &this.extra_dir
                && let Ok(suffix) = path.strip_prefix(extra_canon)
            {
                extra.join(suffix)
            } else if path.parent()
                == Some(
                    this.projects_canonical
                        .with_file_name("archived_sessions")
                        .as_path(),
                )
            {
                this.archives_dir()
                    .join(path.file_name().unwrap_or_default())
            } else {
                path
            };
            if !path.exists() {
                return this.remove_blocking(&path);
            }
            if this.update_blocking(&path, false)? {
                Ok(file_session_id(&path))
            } else {
                Ok(None)
            }
        })
        .await?
    }

    fn remove_blocking(&self, path: &Path) -> Result<Option<String>> {
        let _guard = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        if path.try_exists()? {
            return Ok(None);
        }
        let p = path.display().to_string();
        self.db.call_blocking(move |c| {
            let tx = c.transaction()?;
            let id: Option<String> = tx
                .query_row("SELECT session_id FROM files WHERE path = ?1", [&p], |r| {
                    r.get(0)
                })
                .optional()?;
            tx.execute("DELETE FROM token_usage WHERE path = ?1", [&p])?;
            tx.execute("DELETE FROM files WHERE path = ?1", [&p])?;
            if tx.execute("DELETE FROM sessions WHERE path = ?1", [&p])? > 0
                && let Some(id) = &id
            {
                tx.execute("DELETE FROM messages WHERE session_id = ?1", [id])?;
            }
            tx.commit()?;
            Ok(id)
        })
    }

    fn update_blocking(&self, path: &Path, renamed: bool) -> Result<bool> {
        // Both the watcher and a first-open read can reach this point for the same
        // byte range. Serialize read/parse/commit so neither indexes a duplicate.
        let _guard = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        let meta = std::fs::symlink_metadata(path)?;
        if !meta.is_file() {
            return Ok(false);
        }
        let resolved = path.canonicalize()?;
        if !self.is_transcript(&resolved) {
            return Ok(false);
        }
        let (inode, size) = (meta.ino() as i64, meta.len() as i64);
        let mtime_ms = meta.mtime() * 1_000_000_000 + meta.mtime_nsec();
        let key = path.display().to_string();
        let k = key.clone();
        let stored: Option<(i64, i64, i64, i64, String)> = self.db.call_blocking(move |c| {
            c.query_row(
                "SELECT inode, size, mtime_ms, offset, state FROM files WHERE path = ?1",
                [k],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
        })?;
        let (mut acc, offset) = match stored {
            Some((i, s, m, _, _)) if i == inode && s == size && m == mtime_ms && !renamed => {
                return Ok(false);
            }
            Some((i, s, m, off, state))
                if i == inode
                    && (s < size && !codex::compressed(path) || (s == size && m == mtime_ms)) =>
            {
                serde_json::from_str::<Accumulator>(&state)
                    .map(|a| (a, off as u64))
                    .unwrap_or_default()
            }
            _ => (Accumulator::default(), 0),
        };
        let new_offset = if acc.native.subagent {
            offset
        } else {
            parse_from(path, offset, &mut acc)?
        };
        let name = if let Some(id) = codex::thread_id(path) {
            if acc.session_id.as_deref() != Some(id) {
                return Ok(false);
            }
            self.names
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .get(id)
                .cloned()
        } else {
            sidecar_title(path)
        };
        let Some(summary) = acc.summary(path, size, name) else {
            return Ok(false);
        };
        // A previous version could accidentally create a standalone chat under
        // an existing Codex ID. Never let its watcher evict the native transcript
        // or mix its search hits into the original conversation.
        if !summary.is_codex() {
            let id = summary.session_id.clone();
            let current: Option<String> = self.db.call_blocking(move |c| {
                c.query_row(
                    "SELECT path FROM sessions WHERE session_id = ?1",
                    [id],
                    |row| row.get(0),
                )
                .optional()
            })?;
            if let Some(path) = current.map(PathBuf::from)
                && codex::thread_id(&path).is_some()
                && path.is_file()
            {
                return Ok(false);
            }
        }
        let state = serde_json::to_string(&acc)?;
        let search = std::mem::take(&mut acc.search);
        let usage = std::mem::take(&mut acc.usage);
        let from_start = offset == 0;
        let subagent = acc.native.subagent;
        let rollback_to = acc.rollback_to;
        self.db.call_blocking(move |c| {
            let tx = c.transaction()?;
            // Parsed from the start (new, replaced or shrunk file): its old messages go first.
            if from_start {
                tx.execute("DELETE FROM token_usage WHERE path = ?1", [&key])?;
                tx.execute("DELETE FROM messages WHERE session_id = ?1", [&summary.session_id])?;
            } else if let Some(keep)=rollback_to {
                tx.execute("DELETE FROM messages WHERE id IN (SELECT id FROM messages WHERE session_id = ?1 ORDER BY id LIMIT -1 OFFSET ?2)",params![summary.session_id,keep])?;
            }
            {
                let mut meter=tx.prepare_cached("INSERT INTO token_usage(path,origin,stamp,total,day,project,model,tokens) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
                    ON CONFLICT(path,origin,stamp,total) DO NOTHING")?;
                for u in usage {
                    meter.execute(params![key,u.origin,u.stamp,u.total,u.day,u.project,u.model,u.tokens])?;
                }
                let mut ins = tx.prepare_cached("INSERT INTO messages(session_id, uuid, role, text) VALUES (?1, ?2, ?3, ?4)")?;
                for m in &search {
                    ins.execute(params![summary.session_id, m.uuid, m.role, m.text])?;
                }
            }
            tx.execute(
                "INSERT INTO files(path, session_id, inode, size, mtime_ms, offset, state) VALUES (?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(path) DO UPDATE SET session_id=excluded.session_id, inode=excluded.inode, size=excluded.size,
                 mtime_ms=excluded.mtime_ms, offset=excluded.offset, state=excluded.state",
                params![key, summary.session_id, inode, size, mtime_ms, new_offset as i64, state],
            )?;
            if !subagent {upsert_session(&tx, &summary)?;}
            tx.commit()
        })?;
        Ok(true)
    }

    pub async fn list(&self, query: SessionQuery) -> Result<Vec<SessionSummary>> {
        self.list_filtered(query, None).await
    }

    pub async fn list_archived(
        &self,
        query: SessionQuery,
        archived: bool,
        local_archived: Vec<String>,
    ) -> Result<Vec<SessionSummary>> {
        self.list_filtered(
            query,
            Some((archived, serde_json::to_string(&local_archived)?)),
        )
        .await
    }

    async fn list_filtered(
        &self,
        query: SessionQuery,
        filter: Option<(bool, String)>,
    ) -> Result<Vec<SessionSummary>> {
        let prefix = format!("{}/", self.archives_dir().display());
        self.db
            .call(move |c| {
                let mut sql = String::from("SELECT * FROM sessions WHERE 1=1");
                let mut args: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
                if let Some((archived,ids))=filter {
                    sql.push_str(" AND (instr(path, ?) = 1 OR session_id IN (SELECT value FROM json_each(?))) = ?");
                    args.push(Box::new(prefix));
                    args.push(Box::new(ids));
                    args.push(Box::new(archived));
                }
                if let Some(cwd) = query.cwd {
                    sql.push_str(" AND cwd = ?");
                    args.push(Box::new(cwd));
                }
                let fts = query.text.as_deref().and_then(fts_query);
                if let Some(q) = query.text.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
                    let like = format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
                    sql.push_str(" AND (title LIKE ? ESCAPE '\\' OR first_prompt LIKE ? ESCAPE '\\' OR cwd LIKE ? ESCAPE '\\'");
                    args.push(Box::new(like.clone()));
                    args.push(Box::new(like.clone()));
                    args.push(Box::new(like));
                    // Apply the same folder, archive and cursor constraints
                    // before limiting either ExUI or transcript title matches.
                    if !query.matching_titles.is_empty() {
                        sql.push_str(" OR session_id IN (SELECT value FROM json_each(?))");
                        args.push(Box::new(serde_json::to_string(&query.matching_titles).map_err(|e|rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?));
                    }
                    // …or anything said in the conversation.
                    if let Some(fts) = &fts {
                        sql.push_str(" OR session_id IN (SELECT m.session_id FROM messages_fts JOIN messages m ON m.id = messages_fts.rowid WHERE messages_fts MATCH ?)");
                        args.push(Box::new(fts.clone()));
                    }
                    sql.push(')');
                }
                if let Some(before) = query.before {
                    if let Some((at,id)) = before.split_once('|') {
                        sql.push_str(" AND (coalesce(updated_at, ''), session_id) < (?, ?)");
                        args.push(Box::new(at.to_owned()));
                        args.push(Box::new(id.to_owned()));
                    } else {
                        sql.push_str(" AND updated_at < ?");
                        args.push(Box::new(before));
                    }
                }
                sql.push_str(" ORDER BY coalesce(updated_at, '') DESC, session_id DESC LIMIT ?");
                args.push(Box::new(query.limit.clamp(1, 500)));
                let mut st = c.prepare(&sql)?;
                let rows = st.query_map(rusqlite::params_from_iter(args.iter().map(|a| a.as_ref())), row_to_summary)?;
                let mut out: Vec<SessionSummary> = rows.collect::<rusqlite::Result<_>>()?;
                if let Some(fts) = fts {
                    add_snippets(c, &fts, &mut out)?;
                }
                Ok(out)
            })
            .await
    }

    /// Like `get`, but a session whose transcript the file watcher hasn't reported yet (one
    /// started moments ago) is indexed on the spot instead of looking missing.
    pub async fn get_fresh(&self, session_id: &str) -> Result<Option<SessionSummary>> {
        if let Some(summary) = self.get(session_id).await? {
            if summary.path.exists() {
                return Ok(Some(summary));
            }
            self.update(summary.path).await?;
        }
        let this = self.clone();
        let id = session_id.to_owned();
        let Some(path) = tokio::task::spawn_blocking(move || this.find_transcript(&id)).await?
        else {
            return Ok(None);
        };
        self.update(path).await?;
        self.get(session_id).await
    }

    /// Never join a URL-supplied ID onto the filesystem.
    pub(crate) fn find_transcript(&self, session_id: &str) -> Option<PathBuf> {
        uuid::Uuid::parse_str(session_id).ok()?;
        self.list_transcripts()
            .into_iter()
            .filter(|p| file_session_id(p).as_deref() == Some(session_id))
            .min_by_key(|p| codex::thread_id(p).is_none())
    }

    pub async fn get(&self, session_id: &str) -> Result<Option<SessionSummary>> {
        let id = session_id.to_owned();
        self.db
            .call(move |c| {
                c.query_row(
                    "SELECT * FROM sessions WHERE session_id = ?1",
                    [id],
                    row_to_summary,
                )
                .optional()
            })
            .await
    }

    /// Usage deltas grouped by their UTC day, project or model.
    /// Codex reports usage in tokens, without a per-thread USD price.
    pub async fn cost_breakdown(
        &self,
        by: &str,
        since: Option<String>,
    ) -> Result<Vec<crate::control::ops::UsageRow>> {
        self.usage_history(by, since, None)
            .await
            .map(|(rows, _)| rows)
    }

    /// Count a session once across the whole period even if it contributes
    /// to several days or models. Rolling back text does not undo usage.
    pub async fn usage_history(
        &self,
        by: &str,
        since: Option<String>,
        through: Option<String>,
    ) -> Result<(Vec<crate::control::ops::UsageRow>, i64)> {
        let key = match by {
            "day" | "project" | "model" => by,
            _ => anyhow::bail!("group by day, project or model"),
        };
        let sql = format!(
            "WITH samples AS (
                SELECT s.session_id, u.day, u.project, u.model, u.tokens,
                  row_number() OVER (PARTITION BY u.origin,u.stamp,u.total
                    ORDER BY s.forked_from IS NOT NULL,s.session_id) AS copy
                FROM token_usage u JOIN sessions s USING(path) WHERE u.day >= ?1 AND (?2 IS NULL OR u.day <= ?2)
             ), measured AS (SELECT * FROM samples WHERE copy=1)
             SELECT {key} AS k, count(DISTINCT session_id), sum(tokens),
                    (SELECT count(DISTINCT session_id) FROM measured)
             FROM measured GROUP BY k ORDER BY {}",
            if by == "day" {
                "k ASC"
            } else {
                "3 DESC, k ASC"
            }
        );
        let since = since.unwrap_or_default();
        self.db
            .call(move |c| {
                let mut st = c.prepare(&sql)?;
                let mut results = st.query(params![since, through])?;
                let mut sessions = 0;
                let mut rows = Vec::new();
                while let Some(r) = results.next()? {
                    sessions = r.get(3)?;
                    rows.push(crate::control::ops::UsageRow {
                        key: r.get(0)?,
                        cost_usd: 0.0,
                        sessions: r.get(1)?,
                        tokens: r.get(2)?,
                    });
                }
                Ok((rows, sessions))
            })
            .await
    }

    pub async fn folders(&self) -> Result<Vec<(String, i64, Option<String>)>> {
        self.db
            .call(|c| {
                let mut st = c.prepare(
                    "SELECT cwd, count(*), max(updated_at) FROM sessions WHERE cwd IS NOT NULL GROUP BY cwd ORDER BY max(updated_at) DESC",
                )?;
                let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                rows.collect()
            })
            .await
    }
}

#[derive(Debug, Default, Clone)]
pub struct SessionQuery {
    pub cwd: Option<String>,
    pub text: Option<String>,
    /// IDs matching display titles stored separately in app.db.
    pub matching_titles: Vec<String>,
    pub before: Option<String>,
    pub limit: i64,
}

fn upsert_session(c: &rusqlite::Connection, s: &SessionSummary) -> rusqlite::Result<usize> {
    c.execute(
        "INSERT INTO sessions(session_id, path, cwd, title, title_source, first_prompt, created_at, updated_at, git_branch,
           version, entrypoint, leaf_uuid, message_count, cost_usd, model, forked_from, size)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)
         ON CONFLICT(session_id) DO UPDATE SET path=excluded.path, cwd=excluded.cwd, title=excluded.title,
           title_source=excluded.title_source, first_prompt=excluded.first_prompt, created_at=excluded.created_at,
           updated_at=excluded.updated_at, git_branch=excluded.git_branch, version=excluded.version,
           entrypoint=excluded.entrypoint, leaf_uuid=excluded.leaf_uuid, message_count=excluded.message_count,
           cost_usd=excluded.cost_usd, model=excluded.model, forked_from=excluded.forked_from, size=excluded.size",
        params![
            s.session_id,
            s.path.display().to_string(),
            s.cwd,
            s.title,
            s.title_source,
            s.first_prompt,
            s.created_at,
            s.updated_at,
            s.git_branch,
            s.version,
            s.entrypoint,
            s.leaf_uuid,
            s.message_count,
            s.cost_usd,
            s.model,
            s.forked_from,
            s.size
        ],
    )
}

/// The best-ranked matching passage of each session found by `fts`.
fn add_snippets(
    c: &rusqlite::Connection,
    fts: &str,
    sessions: &mut [SessionSummary],
) -> rusqlite::Result<()> {
    if sessions.is_empty() {
        return Ok(());
    }
    let mut st = c.prepare(
        "SELECT m.session_id, snippet(messages_fts, 0, ?2, ?3, '…', ?4) FROM messages_fts \
         JOIN messages m ON m.id = messages_fts.rowid WHERE messages_fts MATCH ?1 ORDER BY rank LIMIT 500",
    )?;
    let mut found: HashMap<String, String> = HashMap::new();
    let rows = st.query_map(
        params![
            fts,
            MATCH_START.to_string(),
            MATCH_END.to_string(),
            SNIPPET_TOKENS
        ],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    )?;
    for row in rows {
        let (id, snippet) = row?;
        found.entry(id).or_insert(snippet);
    }
    for s in sessions {
        s.snippet = found.remove(&s.session_id);
    }
    Ok(())
}

fn row_to_summary(r: &rusqlite::Row<'_>) -> rusqlite::Result<SessionSummary> {
    Ok(SessionSummary {
        session_id: r.get("session_id")?,
        path: PathBuf::from(r.get::<_, String>("path")?),
        cwd: r.get("cwd")?,
        title: r.get("title")?,
        title_source: r.get("title_source")?,
        first_prompt: r.get("first_prompt")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
        git_branch: r.get("git_branch")?,
        version: r.get("version")?,
        entrypoint: r.get("entrypoint")?,
        leaf_uuid: r.get("leaf_uuid")?,
        message_count: r.get("message_count")?,
        cost_usd: r.get("cost_usd")?,
        model: r.get("model")?,
        forked_from: r.get("forked_from")?,
        size: r.get("size")?,
        snippet: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn line(v: serde_json::Value) -> String {
        format!("{v}\n")
    }

    fn user(uuid: &str, parent: Option<&str>, text: &str, ts: &str) -> String {
        line(
            serde_json::json!({"type":"user","uuid":uuid,"parentUuid":parent,"sessionId":"s1","timestamp":ts,
            "cwd":"/tmp/proj","gitBranch":"main","version":"2.1.332","entrypoint":"cli",
            "message":{"role":"user","content":text}}),
        )
    }

    fn assistant(uuid: &str, parent: &str, text: &str, ts: &str) -> String {
        line(
            serde_json::json!({"type":"assistant","uuid":uuid,"parentUuid":parent,"sessionId":"s1","timestamp":ts,
            "cwd":"/tmp/proj","message":{"role":"assistant","model":"codex-x","content":[{"type":"text","text":text}]}}),
        )
    }

    fn setup() -> (tempfile::TempDir, Indexer, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let projects = dir.path().join("projects");
        let proj = projects.join("-tmp-proj");
        std::fs::create_dir_all(&proj).unwrap();
        let db = Db::open_memory(crate::store::INDEX_SCHEMA).unwrap();
        let path = proj.join("s1.jsonl");
        (dir, Indexer::new(db, projects), path)
    }

    fn search(text: &str) -> SessionQuery {
        SessionQuery {
            text: Some(text.into()),
            limit: 50,
            ..SessionQuery::default()
        }
    }

    fn message_rows(idx: &Indexer) -> i64 {
        idx.db
            .call_blocking(|c| c.query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0)))
            .unwrap()
    }

    #[tokio::test]
    async fn finds_sessions_by_what_was_said_with_a_snippet() {
        let (_dir, idx, path) = setup();
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(user("u1", None, "Fix the login bug", "2026-01-01T00:00:00Z").as_bytes())
            .unwrap();
        f.write_all(
            assistant(
                "a1",
                "u1",
                "The flux capacitor was wired backwards; I swapped the leads.",
                "2026-01-01T00:00:01Z",
            )
            .as_bytes(),
        )
        .unwrap();
        f.flush().unwrap();
        idx.scan().await.unwrap();

        // Words from Codex's reply, the last one still being typed (a prefix).
        let found = idx.list(search("capacitor wir")).await.unwrap();
        assert_eq!(found.len(), 1);
        let snippet = found[0]
            .snippet
            .as_deref()
            .expect("a content match carries a snippet");
        assert!(
            snippet.contains(&format!("{MATCH_START}capacitor{MATCH_END}")),
            "{snippet}"
        );
        assert!(
            snippet.contains(&format!("{MATCH_START}wired{MATCH_END}")),
            "{snippet}"
        );

        // Title matches still work, without a snippet; words nobody said find nothing.
        let by_title = idx.list(search("login")).await.unwrap();
        assert_eq!(by_title.len(), 1);
        assert!(idx.list(search("hyperdrive")).await.unwrap().is_empty());
        // FTS syntax typed into the box is just words.
        assert!(idx.list(search("\"capacitor OR NEAR(")).await.is_ok());
    }

    #[tokio::test]
    async fn search_rows_follow_the_file() {
        let (_dir, idx, path) = setup();
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(user("u1", None, "first question", "2026-01-01T00:00:00Z").as_bytes())
            .unwrap();
        f.flush().unwrap();
        idx.scan().await.unwrap();
        assert_eq!(message_rows(&idx), 1);
        // Appended: only the new message is added.
        f.write_all(assistant("a1", "u1", "an answer", "2026-01-01T00:00:01Z").as_bytes())
            .unwrap();
        f.flush().unwrap();
        idx.update(path.clone()).await.unwrap();
        assert_eq!(message_rows(&idx), 2);
        // Replaced by a shorter file: parsed from the start, old rows gone, no duplicates.
        std::fs::write(
            &path,
            user("u9", None, "a different start", "2026-01-02T00:00:00Z"),
        )
        .unwrap();
        idx.update(path.clone()).await.unwrap();
        assert_eq!(message_rows(&idx), 1);
        assert!(idx.list(search("answer")).await.unwrap().is_empty());
        // Deleted: nothing left to find.
        std::fs::remove_file(&path).unwrap();
        idx.update(path.clone()).await.unwrap();
        assert_eq!(message_rows(&idx), 0);
    }

    #[test]
    fn search_box_text_becomes_a_safe_fts_query() {
        assert_eq!(
            fts_query("flux capa").as_deref(),
            Some("\"flux\" \"capa\"*")
        );
        assert_eq!(
            fts_query("  \"OR\" NEAR( -x  ").as_deref(),
            Some("\"OR\" \"NEAR\" \"x\"*")
        );
        assert_eq!(fts_query("--- ***"), None);
    }

    #[tokio::test]
    async fn incremental_append_and_title_precedence() {
        let (_dir, idx, path) = setup();
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(
            user(
                "u1",
                None,
                "Fix the login bug\nmore detail",
                "2026-01-01T00:00:00Z",
            )
            .as_bytes(),
        )
        .unwrap();
        f.write_all(assistant("a1", "u1", "On it", "2026-01-01T00:00:01Z").as_bytes())
            .unwrap();
        // A partial line must be ignored until it is complete.
        f.write_all(br#"{"type":"ai-title","aiTitle":"Partial"#)
            .unwrap();
        f.flush().unwrap();
        idx.scan().await.unwrap();
        let s = idx.get("s1").await.unwrap().unwrap();
        assert_eq!(s.title, "Fix the login bug");
        assert_eq!(s.title_source, "prompt");
        assert_eq!(s.message_count, 2);
        assert_eq!(s.cwd.as_deref(), Some("/tmp/proj"));

        f.write_all(b" title\",\"sessionId\":\"s1\"}\n").unwrap();
        f.write_all(line(serde_json::json!({"type":"last-prompt","leafUuid":"a1","lastPrompt":"x","sessionId":"s1"})).as_bytes()).unwrap();
        f.flush().unwrap();
        idx.update(path.clone()).await.unwrap();
        let s = idx.get("s1").await.unwrap().unwrap();
        assert_eq!(s.title, "Partial title");
        assert_eq!(s.title_source, "ai");
        assert_eq!(s.leaf_uuid.as_deref(), Some("a1"));

        f.write_all(line(serde_json::json!({"type":"custom-title","customTitle":"Login fix","sessionId":"s1"})).as_bytes()).unwrap();
        f.flush().unwrap();
        idx.update(path.clone()).await.unwrap();
        let s = idx.get("s1").await.unwrap().unwrap();
        assert_eq!(
            (s.title.as_str(), s.title_source.as_str()),
            ("Login fix", "custom")
        );
        assert_eq!(
            s.message_count, 2,
            "metadata lines must not count as messages"
        );
    }

    #[tokio::test]
    async fn get_fresh_indexes_a_session_the_watcher_has_not_reported() {
        let (_dir, idx, path) = setup();
        let id = "0b6f9f1e-3c3a-4c55-9a59-2a8f3b1d7e10";
        std::fs::write(
            path.with_file_name(format!("{id}.jsonl")),
            line(serde_json::json!({"type":"user","uuid":"u1","parentUuid":null,"sessionId":id,
                "timestamp":"2026-01-01T00:00:00Z","cwd":"/tmp/proj","message":{"role":"user","content":"brand new"}})),
        )
        .unwrap();
        assert!(idx.get(id).await.unwrap().is_none(), "not scanned yet");
        assert_eq!(idx.get_fresh(id).await.unwrap().unwrap().title, "brand new");
        assert!(idx.get(id).await.unwrap().is_some(), "now indexed");
        // Only a UUID's characters reach the file system.
        assert!(idx.get_fresh("../projects").await.unwrap().is_none());
        assert!(idx.find_transcript("a/b").is_none());
        assert!(idx.find_transcript("").is_none());
    }

    #[tokio::test]
    async fn truncated_file_is_reparsed_and_deleted_file_removed() {
        let (_dir, idx, path) = setup();
        std::fs::write(
            &path,
            user("u1", None, "first", "2026-01-01T00:00:00Z")
                + &user("u2", Some("u1"), "second", "2026-01-01T00:00:02Z"),
        )
        .unwrap();
        idx.scan().await.unwrap();
        assert_eq!(idx.get("s1").await.unwrap().unwrap().message_count, 2);
        std::fs::write(&path, user("u1", None, "only", "2026-01-02T00:00:00Z")).unwrap();
        idx.update(path.clone()).await.unwrap();
        let s = idx.get("s1").await.unwrap().unwrap();
        assert_eq!((s.message_count, s.title.as_str()), (1, "only"));
        std::fs::remove_file(&path).unwrap();
        let stats = idx.scan().await.unwrap();
        assert_eq!(stats.removed, 1);
        assert!(idx.get("s1").await.unwrap().is_none());
    }

    #[test]
    fn injected_blocks_and_tool_results_are_not_prompts() {
        let html = serde_json::value::to_raw_value(&serde_json::json!({"content":[
            {"type":"text","text":"<system-reminder>x</system-reminder>"},
            {"type":"text","text":"<p>valid</p>"},
            {"type":"text","text":"<root/>"}
        ]}))
        .unwrap();
        assert_eq!(
            user_prompt_text(&html, true).as_deref(),
            Some("<p>valid</p>\n<root/>")
        );
        let raw = |v: serde_json::Value| serde_json::value::to_raw_value(&v).unwrap();
        let markup = "<command-name>build</command-name> explain this XML";
        assert_eq!(
            user_prompt_text(&raw(serde_json::json!({"content":markup})), true).as_deref(),
            Some(markup)
        );
        let user_prompt_text = |value: &RawValue| user_prompt_text(value, true);
        assert!(
            user_prompt_text(&raw(
                serde_json::json!({"content":"<command-name>/cost</command-name>"})
            ))
            .is_none()
        );
        assert!(
            user_prompt_text(&raw(
                serde_json::json!({"content":[{"type":"tool_result","content":"x"}]})
            ))
            .is_none()
        );
        assert_eq!(
            user_prompt_text(&raw(serde_json::json!({"content":[{"type":"text","text":"<system-reminder>x</system-reminder>"},{"type":"text","text":"real"}]}))).as_deref(),
            Some("real")
        );
    }
}
