//! Loads the active branch of a session transcript, page by page.
//!
//! Native Codex history is a sequence of turns. Compatibility fixtures are a tree (`parentUuid`): parallel tool calls create short side branches and
//! rewinds create real alternative branches. The active branch is walked back from the leaf
//! (`last-prompt.leafUuid`, else the last record). Tool results that hang off the chain as side
//! leaves (parallel tool calls) are included; abandoned rewind branches are not. Compaction
//! (`compact_boundary` with `logicalParentUuid`) is followed so earlier history stays visible.

use std::collections::{HashMap, HashSet};

use super::codex::{self, Event, Reader};
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

/// Tool output larger than this is truncated in pages (the UI can fetch the full record).
pub const MAX_BLOCK_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TranscriptPage {
    /// Raw transcript records (`user`, `assistant`, `system`) in chronological order.
    #[ts(type = "unknown[]")]
    pub records: Vec<Value>,
    /// Older records exist; pass `cursor` as `before` to load them.
    pub has_more: bool,
    pub cursor: Option<String>,
    pub leaf_uuid: Option<String>,
    pub total: usize,
    /// The requested cursor no longer belongs to the active branch.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cursor_reset: Option<bool>,
    /// A readable prefix must not be mistaken for the complete conversation.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub warning: Option<String>,
    /// Last surviving turn's settings, for reopening stopped native sessions.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub effort: Option<String>,
}

#[derive(Debug)]
struct Node {
    uuid: String,
    parent: Option<String>,
    offset: u64,
    len: usize,
    is_tool_result: bool,
    is_prompt: bool,
    injected_prompt: bool,
    visible: bool,
    native: bool,
    standalone: bool,
    turn: Option<String>,
    model: Option<String>,
    effort: Option<String>,
}

#[derive(Deserialize)]
struct Head<'a> {
    #[serde(rename = "type", borrow)]
    ty: Option<&'a str>,
    entrypoint: Option<&'a str>,
    #[serde(rename = "sessionId", borrow)]
    session_id: Option<&'a str>,
    uuid: Option<String>,
    #[serde(rename = "parentUuid")]
    parent_uuid: Option<String>,
    #[serde(rename = "logicalParentUuid")]
    logical_parent_uuid: Option<String>,
    #[serde(rename = "leafUuid")]
    leaf_uuid: Option<String>,
    #[serde(rename = "isSidechain")]
    is_sidechain: Option<bool>,
    #[serde(borrow)]
    subtype: Option<&'a str>,
}

/// System subtypes worth showing in the conversation.
const VISIBLE_SYSTEM: &[&str] = &[
    "compact_boundary",
    "local_command",
    "api_error",
    "informational",
];

/// Transcripts at least this big keep their parsed record heads between page requests ("load
/// older" scrolls, other clients, the reconcile after every turn) and only parse what was appended
/// since. Smaller ones are cheaper to parse again than to keep.
const CACHE_FROM_BYTES: u64 = 1 << 20;
/// How many large transcripts keep their heads (roughly 150 bytes per record each).
const CACHED_TRANSCRIPTS: usize = 4;

/// The record heads of one transcript, parsed up to `scanned` (always the end of a whole line).
#[derive(Default)]
struct Scan {
    inode: u64,
    length: u64,
    mtime: (i64, i64),
    codex: codex::State,
    turns: Vec<usize>,
    scanned: u64,
    nodes: Vec<Node>,
    index: HashMap<String, usize>,
    leaf_hint: Option<String>,
    standalone_raw: Option<String>,
    warning: Option<&'static str>,
}

/// Most recently used last.
static SCANS: LazyLock<Mutex<Vec<(PathBuf, Scan)>>> = LazyLock::new(|| Mutex::new(Vec::new()));

fn take_scan(path: &Path) -> Option<Scan> {
    let mut scans = SCANS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let i = scans.iter().position(|(p, _)| p == path)?;
    Some(scans.remove(i).1)
}

fn keep_scan(path: &Path, scan: Scan) {
    let mut scans = SCANS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    scans.retain(|(p, _)| p != path);
    scans.push((path.to_owned(), scan));
    if scans.len() > CACHED_TRANSCRIPTS {
        scans.remove(0);
    }
}

impl Scan {
    /// Parses the lines appended since the last call. A partial last line (still being written)
    /// is left for the next one.
    fn native(&mut self, event: Event, offset: u64, len: usize) {
        if self.codex.began_turn {
            self.turns.push(self.nodes.len());
        }
        match event {
            Event::Rollback(n) => {
                let cut = self.turns.len().saturating_sub(n);
                if let Some(&first) = self.turns.get(cut) {
                    self.nodes.truncate(first);
                    self.index.retain(|_, i| *i < first);
                    self.turns.truncate(cut);
                }
            }
            Event::Entry(e) => {
                if self.index.contains_key(&e.id) {
                    return;
                }
                for result in [false, true].into_iter().take(1 + usize::from(e.result)) {
                    let uuid = if result {
                        format!("{}-result", e.id)
                    } else {
                        e.id.clone()
                    };
                    self.index.insert(uuid.clone(), self.nodes.len());
                    let is_prompt = !result
                        && e.text.as_ref().is_some_and(|(role, _)| *role == "user")
                        && self.codex.turn.as_ref().is_none_or(|t| t == &uuid);
                    self.nodes.push(Node {
                        is_prompt,
                        injected_prompt: is_prompt && !self.codex.native_open,
                        uuid,
                        offset,
                        len,
                        is_tool_result: result,
                        visible: true,
                        native: true,
                        standalone: false,
                        parent: self.nodes.last().map(|n| n.uuid.clone()),
                        turn: self.codex.turn.clone(),
                        model: self.codex.model.clone(),
                        effort: self.codex.effort.clone(),
                    });
                }
            }
            _ => {}
        }
    }

    fn extend(&mut self, file: &mut Reader<'_>, path: &Path) -> Result<()> {
        file.position_at(self.scanned)?;
        let mut reader = BufReader::with_capacity(1 << 20, file);
        let mut buf = Vec::with_capacity(64 * 1024);
        loop {
            buf.clear();
            let n = reader.read_until(b'\n', &mut buf)?;
            if n == 0 {
                break;
            }
            if buf.last() != Some(&b'\n') {
                // Keep a complete standalone message even if its terminating
                // newline did not reach disk. Never cache a torn write.
                let complete = serde_json::from_slice::<Head>(&buf)
                    .is_ok_and(|h| h.entrypoint == Some("antigravity"));
                if self.standalone_raw.is_some() || complete {
                    self.warning = Some(
                        "The last save was interrupted. Only complete messages are shown. The original file is unchanged.",
                    );
                }
                if !complete {
                    break;
                }
            }
            let line_offset = self.scanned;
            self.scanned += n as u64;
            let Ok(text) = std::str::from_utf8(&buf) else {
                continue;
            };
            if let Some((_, event)) = self.codex.parse(text, line_offset, false) {
                anyhow::ensure!(self.standalone_raw.is_none(), "Mixed conversation history");
                self.native(event, line_offset, n);
                continue;
            }
            let Ok(head) = serde_json::from_str::<Head>(text) else {
                continue;
            };
            let ty = head.ty.unwrap_or_default();
            if ty == "last-prompt" {
                if head.leaf_uuid.is_some() && !self.nodes.last().is_some_and(|n| n.standalone) {
                    self.leaf_hint = head.leaf_uuid;
                }
                continue;
            }
            if !matches!(
                ty,
                "user" | "assistant" | "system" | "attachment" | "progress"
            ) || head.is_sidechain == Some(true)
            {
                continue;
            }
            let Some(mut uuid) = head.uuid else { continue };
            let visible = match ty {
                "user" | "assistant" => true,
                "system" => head.subtype.is_some_and(|s| VISIBLE_SYSTEM.contains(&s)),
                _ => false,
            };
            let is_tool_result = ty == "user" && text.contains("\"tool_result\"");
            let standalone = head.entrypoint == Some("antigravity");
            anyhow::ensure!(
                self.nodes
                    .last()
                    .is_none_or(|prev| prev.standalone == standalone),
                "Mixed conversation history"
            );
            let parent = if standalone {
                if path.extension().is_some_and(|ext| ext == "jsonl") {
                    anyhow::ensure!(
                        head.session_id == path.file_stem().and_then(|s| s.to_str()),
                        "Conversation ID changed in standalone history"
                    );
                }
                let parent = self.nodes.last().map(|n| n.uuid.clone());
                check_standalone_parent(
                    head.parent_uuid.as_deref(),
                    parent.as_deref(),
                    self.standalone_raw.as_deref(),
                    ty == "user" && !is_tool_result,
                )?;
                self.standalone_raw = Some(uuid.clone());
                // Standalone history is linear. Branches always have their own
                // files. Old versions lost the parent when resuming the CLI.
                if text.contains("\"tool_use\"") || is_tool_result {
                    let mut record = serde_json::from_str(text)?;
                    normalize_standalone_tool(&mut record);
                    if let Some(corrected) = record["uuid"].as_str() {
                        uuid = corrected.to_owned();
                    }
                }
                anyhow::ensure!(
                    !self.index.contains_key(&uuid),
                    "Duplicate conversation record"
                );
                self.leaf_hint = None;
                parent
            } else {
                head.parent_uuid.or(head.logical_parent_uuid)
            };
            self.index.insert(uuid.clone(), self.nodes.len());
            self.nodes.push(Node {
                uuid,
                parent,
                offset: line_offset,
                len: n,
                is_tool_result,
                is_prompt: ty == "user" && !is_tool_result,
                injected_prompt: false,
                native: false,
                standalone,
                turn: None,
                model: None,
                effort: None,
                visible,
            });
        }
        Ok(())
    }
}

pub fn load_page(path: &Path, before: Option<&str>, limit: usize) -> Result<TranscriptPage> {
    read_page(path, before, limit, None)
}

/// Display and export can show a verified standalone prefix. Recovery,
/// ledger hydration and other mutations require the complete chain.
pub fn load_view(path: &Path, before: Option<&str>, limit: usize) -> Result<TranscriptPage> {
    with_scan(path, true, |scan, file| {
        page_from(scan, file, before, limit, None)
    })
}

/// Injected messages have no native turn boundary. To edit one, fork at the
/// last real turn, then append the preceding ExUI messages as history only.
pub(crate) struct WorkspaceFork {
    pub last_native: Option<String>,
    pub messages: Vec<Value>,
}

pub(crate) fn workspace_fork(path: &Path, at: &str) -> Result<Option<WorkspaceFork>> {
    let mut file = codex::open(path)?;
    let compressed = codex::compressed(path);
    let mut scan = Scan::default();
    scan.extend(&mut Reader::new(&mut file, compressed)?, path)?;
    let end = *scan
        .index
        .get(at)
        .context("The original turn is no longer in this conversation.")?;
    if !scan.nodes[end].injected_prompt {
        return Ok(None);
    }
    let mut start = end;
    let mut last_native = None;
    for (idx, node) in scan.nodes[..end].iter().enumerate().rev() {
        if !node.native || !node.is_prompt {
            continue;
        }
        // Native turns have a task or inferred start. ExUI's injected turns
        // have only response items, even in paginated rollouts.
        if !node.injected_prompt {
            last_native = Some(node.uuid.clone());
            break;
        }
        start = idx;
    }
    let mut reader = Reader::new(&mut file, compressed)?;
    let mut messages = vec![];
    let mut bytes = 0;
    for node in &scan.nodes[start..=end] {
        reader.position_at(node.offset)?;
        let mut raw = vec![0; node.len];
        reader.read_exact(&mut raw)?;
        let record: Value = serde_json::from_slice(&raw)?;
        let p = &record["payload"];
        let id = p["id"].as_str().unwrap_or_default();
        if node.uuid == at {
            if record["type"] != "response_item"
                || p["role"] != "user"
                || !id.starts_with(&format!("msg_exui_u_{at}_"))
            {
                return Ok(None);
            }
            break;
        }
        if record["type"] == "response_item"
            && p["type"] == "message"
            && ((p["role"] == "assistant" && id.starts_with("msg_exui_a_"))
                || (p["role"] == "user"
                    && (id.starts_with("msg_exui_u_") || id.starts_with("msg_exui_note_"))))
        {
            bytes += node.len;
            anyhow::ensure!(
                bytes <= 8 * 1024 * 1024,
                "Conversation is too large to branch here."
            );
            messages.push(serde_json::json!({"type":"message","id":id,"role":p["role"],"content":p["content"]}));
        }
    }
    Ok(Some(WorkspaceFork {
        last_native,
        messages,
    }))
}

fn read_page(
    path: &Path,
    before: Option<&str>,
    limit: usize,
    single: Option<&str>,
) -> Result<TranscriptPage> {
    with_scan(path, false, |scan, file| {
        page_from(scan, file, before, limit, single)
    })
}

fn with_scan<T>(
    path: &Path,
    allow_prefix: bool,
    read: impl FnOnce(&Scan, &mut Reader<'_>) -> Result<T>,
) -> Result<T> {
    let mut file = codex::open(path).with_context(|| format!("open {}", path.display()))?;
    let compressed = codex::compressed(path);
    let meta = file.metadata()?;
    let cacheable = meta.len() >= CACHE_FROM_BYTES || compressed;
    let mtime = (meta.mtime(), meta.mtime_nsec());
    // Transcripts are append-only: a cached scan of the same file (inode) that isn't longer than the
    // file is extended. A replaced or shrunk file is parsed from the start.
    let mut scan = match take_scan(path) {
        Some(s)
            if cacheable
                && s.inode == meta.ino()
                && ((!compressed && s.length < meta.len())
                    || (s.length == meta.len() && s.mtime == mtime)) =>
        {
            s
        }
        _ => Scan {
            inode: meta.ino(),
            ..Scan::default()
        },
    };
    if scan.length != meta.len() || scan.mtime != mtime {
        if let Err(error) = scan.extend(&mut Reader::new(&mut file, compressed)?, path) {
            if !allow_prefix
                || !error.is::<MissingParent>()
                || !scan.nodes.last().is_some_and(|n| n.standalone)
            {
                return Err(error);
            }
            scan.warning = Some(
                "An earlier save is missing a message. Only the intact part is shown. You can export it or branch from an earlier message. The original file is unchanged.",
            );
        }
        scan.length = meta.len();
        scan.mtime = mtime;
    }
    let page = read(&scan, &mut Reader::new(&mut file, compressed)?);
    if cacheable && scan.warning.is_none() {
        keep_scan(path, scan);
    }
    page
}

fn active_chain(scan: &Scan) -> (Option<String>, Vec<usize>) {
    let Scan {
        nodes,
        index,
        leaf_hint,
        ..
    } = scan;
    let leaf_hint = leaf_hint.clone();
    let leaf = leaf_hint.filter(|l| index.contains_key(l)).or_else(|| {
        nodes
            .iter()
            .rev()
            .find(|n| n.visible)
            .map(|n| n.uuid.clone())
    });
    let mut chain: HashSet<usize> = HashSet::new();
    let mut cursor = leaf.as_ref().and_then(|l| index.get(l).copied());
    while let Some(i) = cursor {
        if !chain.insert(i) {
            break; // cycle guard
        }
        cursor = nodes[i].parent.as_ref().and_then(|p| index.get(p).copied());
    }
    // Records appended after the leaf hint (the CLI writes last-prompt before the reply).
    if let Some(l) = leaf.as_ref().and_then(|l| index.get(l).copied()) {
        let mut tail_parent = nodes[l].uuid.clone();
        for (i, n) in nodes.iter().enumerate().skip(l + 1) {
            if n.parent.as_deref() == Some(tail_parent.as_str()) {
                chain.insert(i);
                tail_parent = n.uuid.clone();
            }
        }
    }
    // Side leaves: tool results whose parent is on the chain (parallel tool calls).
    let has_children: HashSet<&str> = nodes.iter().filter_map(|n| n.parent.as_deref()).collect();
    for (i, n) in nodes.iter().enumerate() {
        if n.is_tool_result
            && !chain.contains(&i)
            && !has_children.contains(n.uuid.as_str())
            && n.parent
                .as_ref()
                .and_then(|p| index.get(p))
                .is_some_and(|p| chain.contains(p))
        {
            chain.insert(i);
        }
    }

    let mut ordered: Vec<usize> = chain.into_iter().filter(|i| nodes[*i].visible).collect();
    ordered.sort_unstable();
    (leaf, ordered)
}

fn visit_records(
    nodes: &[Node],
    file: &mut Reader<'_>,
    selected: &[usize],
    truncate: bool,
    mut visit: impl FnMut(Value),
) -> Result<()> {
    let mut previous = None;
    let mut line = Value::Null;
    for &i in selected {
        let node = &nodes[i];
        if previous != Some(node.offset) {
            file.position_at(node.offset)?;
            let mut raw = vec![0u8; node.len];
            file.read_exact(&mut raw)?;
            line = serde_json::from_slice(&raw)?;
            previous = Some(node.offset);
        }
        let mut record = if node.native {
            let Some(record) = codex::render(
                &line,
                &node.uuid,
                node.turn.as_deref(),
                node.model.as_deref(),
                node.is_tool_result,
            ) else {
                continue;
            };
            record
        } else {
            line.take()
        };
        if node.standalone {
            normalize_standalone_tool(&mut record);
            record["parentUuid"] = serde_json::json!(node.parent);
        }
        if truncate {
            truncate_large_blocks(&mut record);
        }
        visit(record);
    }
    Ok(())
}

/// Reconstruct the same surviving branch as the browser. A single tool-heavy
/// turn can span many pages, so count turns and release each body immediately.
pub(crate) fn visit_recent_turns(
    path: &Path,
    before: Option<&str>,
    limit: usize,
    visit: impl FnMut(Value),
) -> Result<()> {
    with_scan(path, false, |scan, file| {
        let (_, ordered) = active_chain(scan);
        let end = if let Some(id) = before {
            ordered
                .iter()
                .position(|&i| scan.nodes[i].is_prompt && scan.nodes[i].uuid == id)
                .context("The conversation has changed. Reload before editing this turn.")?
        } else {
            ordered.len()
        };
        let start = (0..end)
            .rev()
            .filter(|&n| scan.nodes[ordered[n]].is_prompt)
            .nth(limit.saturating_sub(1))
            .unwrap_or(0);
        visit_records(&scan.nodes, file, &ordered[start..end], false, visit)
    })
}

fn page_from(
    scan: &Scan,
    file: &mut Reader<'_>,
    before: Option<&str>,
    limit: usize,
    single: Option<&str>,
) -> Result<TranscriptPage> {
    let nodes = &scan.nodes;
    let index = &scan.index;
    let (leaf, mut ordered) = active_chain(scan);
    if let Some(id) = single {
        ordered.retain(|&i| nodes[i].uuid == id);
    }
    let total = ordered.len();
    let boundary = before
        .and_then(|b| index.get(b))
        .and_then(|pos| ordered.binary_search(pos).ok());
    let end = boundary.unwrap_or(ordered.len());
    let start = end.saturating_sub(limit.max(1));
    let selected = &ordered[start..end];

    let mut records = Vec::with_capacity(selected.len());
    visit_records(nodes, file, selected, single.is_none(), |record| {
        records.push(record)
    })?;
    let latest = ordered.last().map(|&i| &nodes[i]);
    Ok(TranscriptPage {
        cursor_reset: (before.is_some() && boundary.is_none()).then_some(true),
        warning: scan.warning.map(str::to_owned),
        model: latest.and_then(|n| n.model.clone()),
        effort: latest.and_then(|n| n.effort.clone()),
        cursor: selected.first().map(|i| nodes[*i].uuid.clone()),
        has_more: start > 0,
        records,
        leaf_uuid: leaf,
        total,
    })
}

#[derive(Debug, thiserror::Error)]
#[error("Standalone conversation has an invalid parent record")]
struct MissingParent;

pub(crate) fn check_standalone_parent(
    supplied: Option<&str>,
    previous: Option<&str>,
    previous_raw: Option<&str>,
    prompt: bool,
) -> Result<()> {
    // Older standalone resumes could start an ordinary user turn with
    // no parent. They never started a branch inside the same file.
    anyhow::ensure!(
        supplied == previous || supplied == previous_raw || (prompt && supplied.is_none()),
        MissingParent
    );
    Ok(())
}

/// Older standalone frames used provider-local tool IDs as record keys.
/// Repair both halves on read so paging, export and edits see the same ID.
pub(crate) fn normalize_standalone_tool(record: &mut Value) {
    if record["agyCallId"].is_string() {
        return;
    }
    let Some(turn) = record["turnId"].as_str() else {
        return;
    };
    let Some(block) = record.pointer("/message/content/0") else {
        return;
    };
    let (field, result) = match block["type"].as_str() {
        Some("tool_use") => ("id", false),
        Some("tool_result") => ("tool_use_id", true),
        _ => return,
    };
    let Some(call) = block[field].as_str() else {
        return;
    };
    let tool = crate::claude::agy::translate::tool_id(turn, call);
    let uuid = if result {
        format!("{tool}-result")
    } else {
        tool.clone()
    };
    let raw_id = call.to_owned();
    record["agyCallId"] = Value::String(raw_id);
    record["uuid"] = Value::String(uuid.clone());
    record["message"]["id"] = Value::String(uuid);
    record["message"]["content"][0][field] = Value::String(tool);
}

/// Older standalone transcripts saved only the first diff in a tool frame.
/// Join the remaining files to that exact pair, even when the two halves
/// are on different pages. Never insert synthetic rows at a page boundary.
pub(crate) fn restore_legacy_edits(record: &mut Value, items: &[Value]) {
    let (Some(turn), Some(raw)) = (record["turnId"].as_str(), record["agyCallId"].as_str()) else {
        return;
    };
    let Some(first) = items.iter().position(|item| item["id"] == raw) else {
        // Current sidecars already have scoped IDs and their own file frames.
        return;
    };
    let tool = crate::claude::agy::translate::tool_id(turn, raw);
    let result = record["type"] == "user";
    let id_field = if result { "tool_use_id" } else { "id" };
    if record["message"]["content"][0][id_field] != tool
        || items.iter().any(|item| item["id"] == tool)
    {
        return;
    }
    let mut extra = Vec::new();
    let mut primary = None;
    for (n, item) in items[first..].iter().enumerate() {
        if (n > 0 && item["id"] != format!("{raw}-{n}"))
            || item["type"] != "fileChange"
            || !codex::applied_change(item)
        {
            break;
        }
        let original = &record["message"]["content"][0];
        if n == 0
            && (result
                || (matches!(
                    original["name"].as_str(),
                    Some("Write" | "Edit" | "MultiEdit")
                ) && original["input"]["file_path"] == item["changes"][0]["path"]))
        {
            continue;
        }
        let mut key = if n == 0 {
            tool.clone()
        } else {
            format!("{tool}-file-{n}")
        };
        if result {
            key.push_str("-result");
        }
        let line = serde_json::json!({"payload":item});
        if let Some(mut frame) = codex::render(&line, &key, Some(turn), None, result) {
            let block = frame["message"]["content"][0].take();
            if n == 0 {
                primary = Some(block);
            } else {
                extra.push(block);
            }
        }
    }
    if let Some(blocks) = record["message"]["content"].as_array_mut() {
        if let Some(primary) = primary {
            blocks[0] = primary;
        }
        for block in extra {
            if !blocks.iter().any(|b| b[id_field] == block[id_field]) {
                blocks.push(block);
            }
        }
    }
}

/// Reads one full record by uuid (used for "load full output").
pub fn load_record(path: &Path, uuid: &str) -> Result<Option<Value>> {
    Ok(read_page(path, None, 1, Some(uuid))?.records.pop())
}

fn truncate_large_blocks(record: &mut Value) {
    let Some(content) = record
        .pointer_mut("/message/content")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for block in content {
        if block.get("type").and_then(Value::as_str) != Some("tool_result") {
            continue;
        }
        let truncated = match block.get_mut("content") {
            Some(Value::String(s)) if s.len() > MAX_BLOCK_BYTES => {
                let cut = floor_char_boundary(s, MAX_BLOCK_BYTES);
                s.truncate(cut);
                true
            }
            Some(Value::Array(parts)) => {
                let mut any = false;
                for part in parts.iter_mut() {
                    if let Some(Value::String(s)) = part.get_mut("text")
                        && s.len() > MAX_BLOCK_BYTES
                    {
                        let cut = floor_char_boundary(s, MAX_BLOCK_BYTES);
                        s.truncate(cut);
                        any = true;
                    }
                    // Large inline images in tool results are replaced by a placeholder.
                    if part.get("type").and_then(Value::as_str) == Some("image") {
                        let big = part
                            .pointer("/source/data")
                            .and_then(Value::as_str)
                            .is_some_and(|d| d.len() > MAX_BLOCK_BYTES * 8);
                        if big {
                            *part = serde_json::json!({"type": "text", "text": "[image omitted]"});
                            any = true;
                        }
                    }
                }
                any
            }
            _ => false,
        };
        if truncated {
            block["truncated"] = Value::Bool(true);
        }
    }
    // The CLI duplicates tool output in `toolUseResult`; the UI doesn't need it in pages.
    if let Some(obj) = record.as_object_mut() {
        obj.remove("toolUseResult");
    }
}

fn floor_char_boundary(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn write(lines: &[Value]) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let body: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(&path, body).unwrap();
        (dir, path)
    }

    fn rec(ty: &str, uuid: &str, parent: Option<&str>, content: Value) -> Value {
        json!({"type": ty, "uuid": uuid, "parentUuid": parent, "message": {"content": content}})
    }

    fn uuids(page: &TranscriptPage) -> Vec<&str> {
        page.records
            .iter()
            .map(|r| r["uuid"].as_str().unwrap())
            .collect()
    }

    #[test]
    fn follows_leaf_and_skips_abandoned_branch() {
        let (_d, p) = write(&[
            rec("user", "u1", None, json!("hello")),
            rec(
                "assistant",
                "a1",
                Some("u1"),
                json!([{"type":"text","text":"hi"}]),
            ),
            rec("user", "u2", Some("a1"), json!("old question")),
            rec(
                "assistant",
                "a2",
                Some("u2"),
                json!([{"type":"text","text":"old answer"}]),
            ),
            rec("user", "u3", Some("a1"), json!("rewound question")),
            rec(
                "assistant",
                "a3",
                Some("u3"),
                json!([{"type":"text","text":"new answer"}]),
            ),
            json!({"type": "last-prompt", "leafUuid": "a3"}),
        ]);
        let page = load_page(&p, None, 100).unwrap();
        assert_eq!(uuids(&page), vec!["u1", "a1", "u3", "a3"]);
    }

    #[test]
    fn includes_parallel_tool_results_and_follows_compaction() {
        let (_d, p) = write(&[
            rec("user", "u1", None, json!("run two")),
            rec(
                "assistant",
                "t1",
                Some("u1"),
                json!([{"type":"tool_use","id":"A"}]),
            ),
            rec(
                "assistant",
                "t2",
                Some("t1"),
                json!([{"type":"tool_use","id":"B"}]),
            ),
            rec(
                "user",
                "r1",
                Some("t1"),
                json!([{"type":"tool_result","tool_use_id":"A","content":"a"}]),
            ),
            rec(
                "user",
                "r2",
                Some("t2"),
                json!([{"type":"tool_result","tool_use_id":"B","content":"b"}]),
            ),
            rec(
                "assistant",
                "a1",
                Some("r2"),
                json!([{"type":"text","text":"done"}]),
            ),
            json!({"type":"system","subtype":"compact_boundary","uuid":"cb","parentUuid":null,"logicalParentUuid":"a1"}),
            rec("user", "u2", Some("cb"), json!("after compact")),
        ]);
        let page = load_page(&p, None, 100).unwrap();
        assert_eq!(
            uuids(&page),
            vec!["u1", "t1", "t2", "r1", "r2", "a1", "cb", "u2"]
        );
    }

    #[test]
    fn pages_backwards_with_cursor() {
        let mut lines = vec![rec("user", "m0", None, json!("0"))];
        for i in 1..10 {
            lines.push(rec(
                "user",
                &format!("m{i}"),
                Some(&format!("m{}", i - 1)),
                json!(i.to_string()),
            ));
        }
        let (_d, p) = write(&lines);
        let first = load_page(&p, None, 4).unwrap();
        assert_eq!(uuids(&first), vec!["m6", "m7", "m8", "m9"]);
        assert!(first.has_more);
        let second = load_page(&p, first.cursor.as_deref(), 4).unwrap();
        assert_eq!(uuids(&second), vec!["m2", "m3", "m4", "m5"]);
        let third = load_page(&p, second.cursor.as_deref(), 4).unwrap();
        assert_eq!(uuids(&third), vec!["m0", "m1"]);
        assert!(!third.has_more);
    }

    /// A chain of `n` user records whose text pads the file past the cache threshold.
    fn big_chain(prefix: &str, n: usize, parent: Option<&str>) -> Vec<Value> {
        let pad = "x".repeat((CACHE_FROM_BYTES as usize / n) + 64);
        let mut out = Vec::new();
        let mut prev = parent.map(str::to_owned);
        for i in 0..n {
            let id = format!("{prefix}{i}");
            out.push(rec("user", &id, prev.as_deref(), json!(pad.clone())));
            prev = Some(id);
        }
        out
    }

    fn append(path: &std::path::Path, lines: &[Value]) {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(path).unwrap();
        for l in lines {
            writeln!(f, "{l}").unwrap();
        }
    }

    #[test]
    fn a_growing_large_transcript_is_extended_not_reparsed() {
        let (_d, p) = write(&big_chain("a", 20, None));
        assert!(std::fs::metadata(&p).unwrap().len() >= CACHE_FROM_BYTES);
        let first = load_page(&p, None, 5).unwrap();
        assert_eq!(first.total, 20);
        // Codex writes more: the cached scan picks up only the new lines.
        append(&p, &big_chain("b", 3, Some("a19")));
        let after = load_page(&p, None, 5).unwrap();
        assert_eq!(after.total, 23);
        assert_eq!(uuids(&after), vec!["a18", "a19", "b0", "b1", "b2"]);
        // Paging back through the cached scan matches a fresh parse.
        let older = load_page(&p, after.cursor.as_deref(), 5).unwrap();
        let fresh = {
            take_scan(&p);
            load_page(&p, after.cursor.as_deref(), 5).unwrap()
        };
        assert_eq!(uuids(&older), uuids(&fresh));
    }

    #[test]
    fn a_partial_last_line_waits_for_the_next_page() {
        let (_d, p) = write(&big_chain("a", 10, None));
        load_page(&p, None, 3).unwrap();
        // Half a record (the CLI is still writing it).
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
            f.write_all(
                br#"{"type":"user","uuid":"late","parentUuid":"a9","message":{"content":"hi"#,
            )
            .unwrap();
        }
        assert_eq!(load_page(&p, None, 3).unwrap().total, 10);
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
            f.write_all(b"\"}}\n").unwrap();
        }
        let page = load_page(&p, None, 3).unwrap();
        assert_eq!(page.total, 11);
        assert_eq!(uuids(&page).last(), Some(&"late"));
    }

    #[test]
    fn a_replaced_transcript_is_parsed_again() {
        let (_d, p) = write(&big_chain("a", 10, None));
        assert_eq!(load_page(&p, None, 3).unwrap().total, 10);
        // Same path, new file (a new inode): nothing from the old scan may leak in.
        let tmp = p.with_extension("new");
        let body: String = big_chain("z", 12, None)
            .iter()
            .map(|l| format!("{l}\n"))
            .collect();
        std::fs::write(&tmp, body).unwrap();
        std::fs::rename(&tmp, &p).unwrap();
        let page = load_page(&p, None, 3).unwrap();
        assert_eq!(page.total, 12);
        assert_eq!(uuids(&page), vec!["z9", "z10", "z11"]);
    }

    #[test]
    fn truncates_huge_tool_output() {
        let big = "x".repeat(MAX_BLOCK_BYTES * 2);
        let (_d, p) = write(&[rec(
            "user",
            "u1",
            None,
            json!([{"type":"tool_result","tool_use_id":"A","content": big}]),
        )]);
        let page = load_page(&p, None, 10).unwrap();
        let block = &page.records[0]["message"]["content"][0];
        assert_eq!(block["content"].as_str().unwrap().len(), MAX_BLOCK_BYTES);
        assert_eq!(block["truncated"], true);
    }
}
