//! Codex rollouts on disk. A paginated rollout stores model context and presentation
//! events together. Only the latter should be rendered or indexed: raw model inputs
//! also contain instructions, tool definitions and copies of user/assistant messages.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json, value::RawValue};

pub fn compressed(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "zst")
}

pub fn thread_id(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    let stem = name
        .strip_suffix(".zst")
        .unwrap_or(name)
        .strip_suffix(".jsonl")?;
    let rid = stem.strip_prefix("rollout-")?;
    let id = rid.get(rid.len().checked_sub(36)?..)?;
    uuid::Uuid::parse_str(id).ok().map(|_| id)
}

pub fn open(path: &Path) -> io::Result<File> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("Rollout is not a regular file"));
    }
    Ok(file)
}

/// Position in the uncompressed stream. Compressed rollouts are immutable snapshots.
/// Requests read forward and skip bytes, never expanding entire files in memory.
pub struct Reader<'a> {
    file: &'a mut File,
    decoder: Option<zstd::stream::read::Decoder<'static, BufReader<File>>>,
    pos: u64,
}

impl<'a> Reader<'a> {
    pub fn new(file: &'a mut File, compressed: bool) -> io::Result<Self> {
        file.rewind()?;
        let decoder = if compressed {
            let mut d = zstd::stream::read::Decoder::new(file.try_clone()?)?;
            d.window_log_max(27)?;
            Some(d)
        } else {
            None
        };
        Ok(Self {
            file,
            decoder,
            pos: 0,
        })
    }

    pub fn position_at(&mut self, offset: u64) -> io::Result<()> {
        if let Some(d) = &mut self.decoder {
            let len = offset
                .checked_sub(self.pos)
                .ok_or_else(|| io::Error::other("Invalid rollout offset"))?;
            if io::copy(&mut d.take(len), &mut io::sink())? != len {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
            }
        } else {
            self.file.seek(SeekFrom::Start(offset))?;
        }
        self.pos = offset;
        Ok(())
    }
}

impl Read for Reader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = match &mut self.decoder {
            Some(d) => d.read(buf),
            None => self.file.read(buf),
        }?;
        self.pos += n as u64;
        Ok(n)
    }
}

#[derive(Deserialize)]
struct Line<'a> {
    #[serde(rename = "type", borrow)]
    kind: &'a str,
    #[serde(borrow)]
    payload: &'a RawValue,
    #[serde(borrow)]
    timestamp: Option<&'a str>,
}

#[derive(Deserialize)]
struct Payload<'a> {
    #[serde(rename = "type", borrow)]
    kind: &'a str,
    #[serde(borrow)]
    item: Option<&'a RawValue>,
    #[serde(borrow)]
    turn_id: Option<&'a str>,
}

/// The index only needs plain conversation text and offsets. The transcript needs
/// offsets for all displayable items, but fetches tool bodies only on their page.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct State {
    pub paginated: bool,
    pub subagent: bool,
    pub turn: Option<String>,
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub tokens: Option<i64>,
    pub seen_user: bool,
    #[serde(default)]
    pub native_open: bool,
    /// One boundary signal for both the search index and the page scanner.
    #[serde(skip)]
    pub began_turn: bool,
    legacy_last: Option<(bool, bool, u64)>,
}

pub enum Event {
    Meta(Value),
    Usage { total: i64, model: Option<String> },
    Context(Value),
    Rollback(usize),
    Entry(Entry),
    Ignore,
}

pub struct Entry {
    pub id: String,
    pub result: bool,
    pub text: Option<(&'static str, String)>,
}

fn usage(payload: &Value, path: &str) -> Event {
    let Some(total) = payload
        .pointer(path)
        .and_then(Value::as_i64)
        .filter(|n| *n >= 0)
    else {
        return Event::Ignore;
    };
    let model = payload["model"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Event::Usage { total, model }
}

impl State {
    fn start(&mut self, turn: Option<&str>) {
        self.turn = turn.filter(|id| !id.trim().is_empty()).map(str::to_owned);
        self.seen_user = false;
        self.legacy_last = None;
    }

    fn native_start(&mut self, id: Option<&str>, explicit: bool) {
        let id = id.filter(|id| !id.trim().is_empty());
        if !explicit && self.native_open {
            if id.is_none() || self.turn.as_deref() == id {
                return;
            }
            // The start event can lack the ID supplied by its first context.
            if self.turn.is_none() && !self.seen_user {
                self.turn = id.map(str::to_owned);
                return;
            }
        }
        if explicit && id.is_some() && self.turn.as_deref() == id && self.native_open {
            return;
        }
        self.start(id);
        self.native_open = true;
        self.began_turn = true;
    }

    pub fn parse(
        &mut self,
        line: &str,
        offset: u64,
        for_index: bool,
    ) -> Option<(Option<String>, Event)> {
        self.began_turn = false;
        let rec: Line = serde_json::from_str(line).ok()?;
        let raw = rec.payload.get();
        let event = match rec.kind {
            "session_meta" => {
                let p: Value = serde_json::from_str(raw).ok()?;
                self.paginated = p["history_mode"] == "paginated";
                self.subagent |=
                    !p["parent_thread_id"].is_null() || p["source"].get("subagent").is_some();
                Event::Meta(p)
            }
            "turn_context" => {
                let p: Value = serde_json::from_str(raw).ok()?;
                self.native_start(p["turn_id"].as_str(), false);
                self.model = p["model"].as_str().map(str::to_owned);
                self.effort = p["effort"]
                    .as_str()
                    .or_else(|| {
                        p.pointer("/collaboration_mode/settings/reasoning_effort")
                            .and_then(Value::as_str)
                    })
                    .filter(|e| crate::claude::valid_effort_id(e))
                    .map(str::to_owned);
                Event::Context(p)
            }
            "token_usage_record" if for_index => {
                let p: Value = serde_json::from_str(raw).ok()?;
                usage(&p, "/thread_token_usage/total_tokens")
            }
            "event_msg" => {
                let payload: Payload = serde_json::from_str(raw).ok()?;
                match payload.kind {
                    "task_started" | "turn_started" => {
                        self.native_start(payload.turn_id, true);
                        Event::Ignore
                    }
                    "token_count" if for_index => {
                        let p: Value = serde_json::from_str(raw).ok()?;
                        usage(&p, "/info/total_token_usage/total_tokens")
                    }
                    "thread_rolled_back" => {
                        let p: Value = serde_json::from_str(raw).ok()?;
                        self.start(None);
                        self.native_open = false;
                        Event::Rollback(p["num_turns"].as_u64()?.try_into().ok()?)
                    }
                    "item_completed" => {
                        let item = payload.item?.get();
                        if payload.turn_id.is_some_and(|id| !id.trim().is_empty()) {
                            self.native_start(payload.turn_id, false);
                        }
                        if for_index
                            && !matches!(
                                serde_json::from_str::<Payload>(item).ok()?.kind,
                                "UserMessage" | "AgentMessage" | "userMessage" | "agentMessage"
                            )
                        {
                            Event::Ignore
                        } else {
                            self.item(serde_json::from_str(item).ok()?, offset, false)?
                        }
                    }
                    "user_message" | "agent_message" if !self.paginated => {
                        self.item(serde_json::from_str(raw).ok()?, offset, true)?
                    }
                    "turn_aborted" | "error" if !for_index => simple_entry(offset),
                    _ => Event::Ignore,
                }
            }
            "response_item" => {
                // thread/inject_items has no presentation events. Only the
                // marked messages of an ExUI workspace turn are visible.
                if self.paginated && !raw.contains("msg_exui_") {
                    return None;
                }
                let v: Value = serde_json::from_str(raw).ok()?;
                let id = v["id"].as_str().unwrap_or_default();
                if let Some((turn, _)) = id
                    .strip_prefix("msg_exui_u_")
                    .and_then(|s| s.split_once('_'))
                    && uuid::Uuid::parse_str(turn).is_ok()
                    && v["role"] == "user"
                {
                    self.start(Some(turn));
                    self.native_open = false;
                    // Keep the native model and effort for solo resume. The
                    // team report carries the actual workspace model.
                } else if self.paginated
                    && !(id.starts_with("msg_exui_a_") && v["role"] == "assistant")
                    && !(id.starts_with("msg_exui_note_") && v["role"] == "user")
                {
                    return None;
                }
                self.item(v, offset, false)?
            }
            "compacted" if !for_index => simple_entry(offset),
            _ => Event::Ignore,
        };
        Some((rec.timestamp.map(str::to_owned), event))
    }

    fn item(&mut self, v: Value, offset: u64, legacy_event: bool) -> Option<Event> {
        let kind = kind(&v)?;
        let mut id = v["call_id"]
            .as_str()
            .or(v["id"].as_str())
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("item-{offset}"));
        let mut text = None;
        let mut result = false;
        match kind {
            "user" | "assistant" => {
                let user = kind == "user";
                let plain = message_text(&v);
                // Legacy JSONL repeats each user_message/agent_message as a response_item.
                if !self.paginated {
                    use std::hash::{DefaultHasher, Hash, Hasher};
                    let mut h = DefaultHasher::new();
                    plain.hash(&mut h);
                    let key = h.finish();
                    if self.legacy_last == Some((!legacy_event, user, key)) {
                        self.legacy_last = None;
                        return None;
                    }
                    self.legacy_last = Some((legacy_event, user, key));
                }
                if user {
                    if v["type"] == "message" && injected(&plain) {
                        return None;
                    }
                    if self.turn.is_none() && (!self.native_open || self.seen_user) {
                        // Legacy rollouts can have neither start events nor turn IDs.
                        self.began_turn = true;
                        self.native_open = true;
                    }
                    if !self.seen_user
                        && let Some(turn) = &self.turn
                    {
                        id = turn.clone();
                    }
                    self.seen_user = true;
                }
                text = Some((kind, plain));
            }
            "result" => id.push_str("-result"),
            "command" | "file" | "mcp" | "agent" | "web" | "image" | "generate" | "sleep"
            | "dynamic" => result = true,
            "reasoning" if reasoning(&v).is_empty() => return None,
            _ => {}
        }
        Some(Event::Entry(Entry { id, text, result }))
    }
}

fn simple_entry(offset: u64) -> Event {
    Event::Entry(Entry {
        id: format!("item-{offset}"),
        text: None,
        result: false,
    })
}

fn kind(v: &Value) -> Option<&'static str> {
    Some(match v["type"].as_str()? {
        "UserMessage" | "userMessage" | "user_message" => "user",
        "AgentMessage" | "agentMessage" | "agent_message" => "assistant",
        "message" => match v["role"].as_str()? {
            "user" => "user",
            "assistant" => "assistant",
            _ => return None,
        },
        "CommandExecution" | "commandExecution" => "command",
        "FileChange" | "fileChange" => "file",
        "McpToolCall" | "mcpToolCall" => "mcp",
        "DynamicToolCall" | "dynamicToolCall" => "dynamic",
        "SubAgentActivity" | "CollabAgentToolCall" | "collabAgentToolCall" | "subAgentActivity" => {
            "agent"
        }
        "WebSearch" | "webSearch" | "web_search_call" => "web",
        "Extension" if v["kind"] == "web.search" => "web",
        "ImageView" | "imageView" => "image",
        "ImageGeneration" | "imageGeneration" => "generate",
        "Extension" if v["kind"] == "image_gen.generation" => "generate",
        "sleep" | "Sleep" => "sleep",
        "enteredReviewMode" | "exitedReviewMode" | "EnteredReviewMode" | "ExitedReviewMode" => {
            "review"
        }
        "Plan" | "plan" => "plan",
        "Reasoning" | "reasoning" => "reasoning",
        "function_call" | "custom_tool_call" | "local_shell_call" => "call",
        "function_call_output" | "custom_tool_call_output" | "functionCallOutput" => "result",
        "ContextCompaction" | "contextCompaction" => "compacted",
        "turn_aborted" | "error" => "notice",
        _ => return None,
    })
}

fn injected(s: &str) -> bool {
    let t = s.trim_start();
    [
        "<environment_context>",
        "<turn_aborted>",
        "<permissions instructions>",
        "<skill>",
        "<subagent_notification>",
        "<user_instructions>",
    ]
    .iter()
    .any(|p| t.starts_with(p))
        || (t.starts_with("# AGENTS.md instructions") && t.contains("<INSTRUCTIONS>"))
}

fn message_text(v: &Value) -> String {
    if let Some(t) = v["message"]
        .as_str()
        .or(v["text"].as_str())
        .or(v["content"].as_str())
    {
        return t.to_owned();
    }
    v["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn reasoning(v: &Value) -> String {
    // Only UI summaries. Never return raw_content, encrypted_content or additional context.
    v["summary_text"]
        .as_array()
        .or_else(|| v["summary"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|s| s.as_str().or(s["text"].as_str()))
        .collect::<Vec<_>>()
        .join("\n")
}

fn flatten(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .map(|b| flatten(b.get("text").unwrap_or(b)))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => v.to_string(),
    }
}

fn user_content(v: &Value) -> Value {
    let mut content = Vec::new();
    for b in v["content"].as_array().into_iter().flatten() {
        if let Some(text) = b["text"].as_str() {
            content.push(json!({"type":"text","text":text}));
        } else if let Some(url) = b["image_url"].as_str().or(b["url"].as_str())
            && let Some((mime, data)) = url
                .strip_prefix("data:")
                .and_then(|s| s.split_once(";base64,"))
            && matches!(
                mime,
                "image/png" | "image/jpeg" | "image/webp" | "image/gif"
            )
        {
            content.push(
                json!({"type":"image","source":{"type":"base64","media_type":mime,"data":data}}),
            );
        } else if matches!(
            b["type"].as_str(),
            Some("local_image" | "localImage" | "input_image" | "image")
        ) {
            // Never read arbitrary files or fetch external URLs referenced by history.
            content.push(json!({"type":"text","text":"[Image attachment]"}));
        }
    }
    if content.is_empty() {
        json!(message_text(v))
    } else {
        Value::Array(content)
    }
}

fn diff_parts(patch: &str) -> (String, String) {
    let (mut old, mut new) = (String::new(), String::new());
    let mut hunk = false;
    for line in patch.lines() {
        if line.starts_with("@@") {
            hunk = true;
            continue;
        }
        if !hunk && (line.starts_with("--- ") || line.starts_with("+++ ")) {
            continue;
        }
        if let Some(line) = line.strip_prefix('-') {
            old.push_str(line);
            old.push('\n');
        } else if let Some(line) = line.strip_prefix('+') {
            new.push_str(line);
            new.push('\n');
        } else if let Some(line) = line.strip_prefix(' ') {
            for side in [&mut old, &mut new] {
                side.push_str(line);
                side.push('\n');
            }
        }
    }
    (old, new)
}

fn changes(v: &Value) -> Vec<(String, Value)> {
    let files: Vec<_> = match &v["changes"] {
        Value::Array(a) => a
            .iter()
            .filter_map(|f| Some((f["path"].as_str()?, f)))
            .collect(),
        Value::Object(m) => m.iter().map(|(key, f)| (key.as_str(), f)).collect(),
        _ => Vec::new(),
    };
    files.into_iter().map(|(path, f)| {
        let kind = f["type"].as_str().or_else(|| f.pointer("/kind/type").and_then(Value::as_str));
        let content = f["content"].as_str().or(f["diff"].as_str()).unwrap_or_default();
        match kind {
            Some("add") => ("Write".into(),json!({"file_path":path,"content":content})),
            _ => {
                let (old,new) = if kind == Some("delete") {
                    (content.to_owned(),String::new())
                } else {
                    diff_parts(f["unified_diff"].as_str().unwrap_or(content))
                };
                ("Edit".into(),json!({"file_path":path, "old_string":old, "new_string":new, "move_path":f["move_path"],"changeKind":kind}))
            }
        }
    }).collect()
}

fn call(v: &Value) -> (String, Value) {
    let name = v["name"].as_str().unwrap_or("Tool");
    let raw = v
        .get("arguments")
        .or(v.get("input"))
        .or(v.get("action"))
        .unwrap_or(&Value::Null);
    let input = raw
        .as_str()
        .map(|s| serde_json::from_str(s).unwrap_or_else(|_| json!({"input":s})))
        .unwrap_or_else(|| raw.clone());
    match name {
        "exec_command" | "shell_command" | "shell" => (
            "Bash".into(),
            json!({"command":input["cmd"].as_str().unwrap_or_default()}),
        ),
        "update_plan" => {
            let todos: Vec<_> = input["plan"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|t| json!({"content":t["step"],"status":t["status"]}))
                .collect();
            ("TodoWrite".into(), json!({"todos":todos}))
        }
        "spawn_agent" => (
            "Agent".into(),
            json!({"description":input["message"],"subagent_type":input["agent_type"]}),
        ),
        _ => (name.to_owned(), input),
    }
}

fn tools(kind: &str, v: &Value) -> Vec<(String, Value)> {
    let pair = match kind {
        "file" => return changes(v),
        "command" => {
            let cmd = match &v["command"] {
                Value::Array(a) => a
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" "),
                other => flatten(other),
            };
            ("Bash".into(), json!({"command":cmd,"cwd":v["cwd"]}))
        }
        "mcp" => (
            format!("mcp__{}__{}", flatten(&v["server"]), flatten(&v["tool"])),
            v["arguments"].clone(),
        ),
        "dynamic" => (flatten(&v["tool"]), v["arguments"].clone()),
        "agent" => (
            "Agent".into(),
            json!({"description":v["kind"].as_str().unwrap_or("Agent activity"),
            "prompt":v["prompt"],"subagent_type":v.get("agentPath").unwrap_or(&v["agent_path"]),
            "agent_id":v.get("agentThreadId").unwrap_or(&v["agent_thread_id"])}),
        ),
        "web" => (
            "WebSearch".into(),
            json!({"query":v.get("query").unwrap_or(&v["action"]["query"])}),
        ),
        "image" => ("Read".into(), json!({"file_path":v["path"]})),
        "sleep" => (
            "Sleep".into(),
            json!({"durationMs":v.get("durationMs").unwrap_or(&v["duration_ms"])}),
        ),
        "generate" => (
            "ImageGeneration".into(),
            json!({"file_path":v.get("savedPath").unwrap_or(&v["saved_path"]),
            "prompt":v.get("revisedPrompt").unwrap_or(&v["revised_prompt"])}),
        ),
        "plan" => ("ExitPlanMode".into(), json!({"plan":message_text(v)})),
        _ => call(v),
    };
    vec![pair]
}

pub(crate) fn command_ran(status: &Value, exit: Option<i64>) -> bool {
    match status.as_str() {
        Some("completed") => true,
        Some("declined" | "denied" | "inProgress" | "cancelled" | "canceled") => false,
        _ => exit.is_some(),
    }
}

pub(crate) fn command_exit(item: &Value) -> Option<i64> {
    item["exitCode"]
        .as_i64()
        .or_else(|| item["exit_code"].as_i64())
}

pub(crate) fn applied_change(item: &Value) -> bool {
    item["status"] == "completed" && item["success"] != false && item["result"]["isError"] != true
}

fn tool_blocks(kind: &str, v: &Value, id: &str, result: bool) -> Value {
    let mut entries = tools(kind, v);
    if entries.is_empty() {
        entries.push(("FileChange".into(), json!({})));
    }
    let failed = (kind == "file" && !applied_change(v))
        || matches!(
            v["status"].as_str(),
            Some("failed" | "declined" | "denied" | "cancelled" | "canceled")
        )
        || v.get("exitCode")
            .unwrap_or(&v["exit_code"])
            .as_i64()
            .is_some_and(|c| c != 0)
        || v["success"] == false
        || v["result"]["isError"] == true;
    let text = if result && kind == "generate" {
        // Image generation responses can contain an entire base64-encoded image.
        flatten(
            v.get("savedPath")
                .or(v.get("saved_path"))
                .or(v.get("failure"))
                .unwrap_or(&v["status"]),
        )
    } else if result {
        let output = [
            "aggregated_output",
            "aggregatedOutput",
            "output",
            "stderr",
            "stdout",
            "contentItems",
            "error",
            "results",
        ]
        .into_iter()
        .filter_map(|k| v.get(k))
        .find(|o| !o.is_null() && o.as_str() != Some(""))
        .or_else(|| v.pointer("/result/content"))
        .or_else(|| v.get("result"))
        .unwrap_or(&Value::Null);
        flatten(output)
    } else {
        String::new()
    };

    let blocks:Vec<_> = entries.into_iter().enumerate().map(|(i,(name,input))| {
        let call_id = if i == 0 {id.to_owned()} else {format!("{id}-{i}")};
        if result {
            let mut block=json!({"type":"tool_result","tool_use_id":call_id,"content":if i==0 {&text} else {""}, "is_error":failed});
            if kind=="command" {
                block["status"]=v["status"].clone();
                block["exitCode"]=json!(command_exit(v));
            }
            block
        } else {
            json!({"type":"tool_use","name":name,"id":call_id,"input":input})
        }
    }).collect();
    Value::Array(blocks)
}

pub fn render(
    line: &Value,
    id: &str,
    turn: Option<&str>,
    model: Option<&str>,
    result: bool,
) -> Option<Value> {
    let p = &line["payload"];
    let v = if p["type"] == "item_completed" {
        &p["item"]
    } else {
        p
    };
    let kind = if line["type"] == "compacted" {
        "compacted"
    } else {
        kind(v)?
    };
    // Injected workspace turns carry their actual provider on the user
    // message. Do not change the native settings used for a GPT resume.
    let model = v["id"]
        .as_str()
        .and_then(|id| id.strip_prefix("msg_exui_u_"))
        .and_then(|suffix| suffix.split_once('_'))
        .filter(|(t, _)| Some(*t) == turn && kind == "user")
        .map(|(_, provider)| provider)
        .or(model);
    let (role, content) = match kind {
        "user" => ("user", user_content(v)),
        "assistant" => ("assistant", json!([{"type":"text","text":message_text(v)}])),
        "review" => ("assistant", json!([{"type":"text","text":v["review"]}])),
        "reasoning" if reasoning(v).is_empty() => return None,
        "reasoning" => (
            "assistant",
            json!([{"type":"thinking","thinking":reasoning(v)}]),
        ),
        "compacted" => {
            return Some(
                json!({"type":"system","subtype":"compact_boundary","uuid":id,"timestamp":line["timestamp"]}),
            );
        }
        "notice" => {
            let (subtype, message) = if v["type"] == "error" {
                (
                    "api_error",
                    v["message"]
                        .as_str()
                        .unwrap_or("Codex encountered an error."),
                )
            } else {
                ("informational", "Interrupted")
            };
            return Some(
                json!({"type":"system","subtype":subtype,"uuid":id,"timestamp":line["timestamp"],"content":message}),
            );
        }
        _ if result || kind == "result" => (
            "user",
            tool_blocks(kind, v, id.strip_suffix("-result").unwrap_or(id), true),
        ),
        _ => ("assistant", tool_blocks(kind, v, id, false)),
    };
    Some(
        json!({"type":role,"uuid":id,"turnId":turn,"timestamp":line["timestamp"],
        "message":{"role":role,"content":content,"id":id,"model":model,"phase":v["phase"]},"clientUuid":v.get("clientId").unwrap_or(&v["client_id"])}),
    )
}
