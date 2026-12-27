//! A deterministic stand-in for `claude -p --input-format stream-json --output-format stream-json`.
//!
//! It speaks the same wire protocol as the real CLI (see docs/PROTOCOL.md and the recorded
//! fixtures) so the driver, the UI and end-to-end tests can run without API calls.
//!
//! Behaviour is chosen by keywords in the prompt:
//!   "permission" / "write" → a Write tool call that needs approval
//!   "edit"                 → an Edit tool call that needs approval
//!   "question"             → AskUserQuestion
//!   "todo"                 → two TodoWrite calls (a list, then progress on it)
//!   "task"                 → an Agent (subagent) call with four subagent messages
//!   "plan"                 → ExitPlanMode
//!   "slow"                 → a long streamed answer (for interrupt tests)
//!   "crash"                → exits with an error mid-turn
//!   anything else          → a streamed markdown echo
//! When CODEX_HOME is set, a transcript is written like the real CLI does, so the
//! history index, titles and resume work in tests. Allowed writes and edits are remembered per
//! turn, so `rewind_files` answers like the real CLI (counts describe the undo).
//! FAKE_CLAUDE_VERSION pretends to be another CLI version (compatibility-check tests);
//! FAKE_CLAUDE_BREAK=hooks makes `get_hooks_listing` fail like a changed CLI would.

use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use serde_json::{Value, json};

mod manage;

struct Fake {
    session_id: String,
    cwd: String,
    model: String,
    effort: Option<String>,
    mode: String,
    rx: Receiver<Option<Value>>,
    queue: VecDeque<Value>,
    transcript: Option<std::path::PathBuf>,
    last_uuid: Option<String>,
    turns: u32,
    eof: bool,
    req: u64,
    chunk_delay: Duration,
    mgmt: manage::State,
    /// User message uuids in order (what `rewind_files` can point at).
    turn_order: Vec<String>,
    /// (turn uuid, file, lines Claude added) for every allowed Write/Edit.
    writes: Vec<(String, String, u64)>,
    /// Started in a mode that pre-approves edits ("Try N ways" attempts): writes go to disk
    /// without asking, like the real CLI. Sessions switched to such a mode later keep asking
    /// (and never touch the disk), which is what the existing tests expect.
    writes_files: bool,
}

fn uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn now_iso() -> String {
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = d.as_secs() as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60,
        d.subsec_millis()
    )
}

fn emit(v: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

impl Fake {
    fn record(&mut self, mut v: Value) {
        let Some(path) = &self.transcript else { return };
        if let Some(obj) = v.as_object_mut() {
            obj.insert("sessionId".into(), json!(self.session_id));
            obj.insert("cwd".into(), json!(self.cwd));
            obj.insert("timestamp".into(), json!(now_iso()));
            obj.insert("version".into(), json!("fake"));
            obj.insert("entrypoint".into(), json!("sdk-cli"));
        }
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(f, "{v}");
        }
    }

    fn record_meta(&self, v: Value) {
        let Some(path) = &self.transcript else { return };
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(f, "{v}");
        }
    }

    fn base(&self, mut v: Value) -> Value {
        v["session_id"] = json!(self.session_id);
        v["uuid"] = json!(uuid());
        v
    }

    // The Codex adapter publishes the confirmed settings before acknowledging
    // a successful control. The browser reconciles the running model here.
    fn emit_init(&self) {
        emit(&self.base(json!({"type":"system","subtype":"init","cwd":self.cwd,"model":self.model,"effort":self.effort,"permissionMode":self.mode,
            "tools":["Bash","Edit","Read","Write","AskUserQuestion","ExitPlanMode"],"slash_commands":["compact","cost","context","review"],
            "claude_code_version":"fake","capabilities":["msg_lifecycle_v1"],"mcp_servers":[]})));
    }

    fn respond(&self, request_id: &str, response: Value) {
        emit(
            &json!({"type":"control_response","response":{"subtype":"success","request_id":request_id,"response":response}}),
        );
    }

    fn respond_error(&self, request_id: &str, error: &str) {
        emit(
            &json!({"type":"control_response","response":{"subtype":"error","request_id":request_id,"error":error}}),
        );
    }

    /// Handles control requests that can arrive at any time. Returns true for `interrupt`.
    fn handle_control(&mut self, msg: &Value) -> bool {
        let id = msg["request_id"].as_str().unwrap_or_default().to_owned();
        let req = &msg["request"];
        match req["subtype"].as_str().unwrap_or_default() {
            "initialize" => self.respond(&id, json!({
                "commands": [
                    {"name":"compact","description":"Clear history but keep a summary in context","argumentHint":"[instructions]","builtin":true},
                    {"name":"cost","description":"Show the cost of this session","argumentHint":"","builtin":true},
                    {"name":"context","description":"Show context usage","argumentHint":"","builtin":true},
                    {"name":"review","description":"Review a pull request","argumentHint":"[pr]","builtin":false}
                ],
                "agents": [{"name":"general-purpose","description":"General agent"}],
                "models": [
                    {"value":"default","displayName":"Default","description":"Recommended"},
                    {"value":"opus","displayName":"Opus","description":"Most capable"},
                    {"value":"haiku","displayName":"Haiku","description":"Fastest"}
                ],
                "account": {"subscriptionType":"max"},
                "output_style": "default",
                "claude_code_version": version()
            })),
            "interrupt" => {
                let still: Vec<Value> = self.queue.iter().map(|q| q["uuid"].clone()).collect();
                self.respond(&id, json!({"still_queued": still}));
                return true;
            }
            "set_permission_mode" => {
                self.mode = req["mode"].as_str().unwrap_or("default").to_owned();
                self.respond(&id, json!({"mode": self.mode}));
                emit(&self.base(json!({"type":"system","subtype":"status","status":null,"permissionMode":self.mode})));
            }
            "set_model" => {
                self.effort = None;
                self.model = req["model"].as_str().unwrap_or("fake-model").to_owned();
                self.emit_init();
                self.respond(&id, Value::Null);
            }
            "set_effort" => {
                self.effort = req["effort"].as_str().map(str::to_owned);
                self.emit_init();
                self.respond(&id, Value::Null);
            }
            "rename_session" => {
                let title = req["title"].as_str().unwrap_or_default().to_owned();
                self.record_meta(json!({"type":"custom-title","customTitle":title,"sessionId":self.session_id}));
                emit(&self.base(json!({"type":"system","subtype":"session_title_changed","title":title})));
                self.respond(&id, Value::Null);
            }
            "cancel_async_message" => {
                let target = req["message_uuid"].as_str().unwrap_or_default();
                let before = self.queue.len();
                self.queue.retain(|q| q["uuid"].as_str() != Some(target));
                let cancelled = self.queue.len() != before;
                if cancelled {
                    emit(&self.base(json!({"type":"command_lifecycle","command_uuid":target,"state":"cancelled"})));
                }
                self.respond(&id, json!({"cancelled": cancelled, "message_uuid": target}));
            }
            "get_context_usage" => {
                let reply = self.context_usage();
                self.respond(&id, reply);
            }
            "get_session_cost" => self.respond(&id, json!({"text":"Estimated cost: $0.0000 (fake)"})),
            "rewind_files" => {
                let reply = self.rewind(
                    req["user_message_id"].as_str().unwrap_or_default(),
                    req["dry_run"].as_bool().unwrap_or(false),
                );
                self.respond(&id, reply);
            }
            other => match manage::control(other, req, &self.cwd, &mut self.mgmt) {
                Some(Ok(v)) => self.respond(&id, v),
                Some(Err(e)) => self.respond_error(&id, &e),
                None => self.respond_error(&id, &format!("fake-claude: unsupported {other}")),
            },
        }
        false
    }

    /// Next stdin message; control requests are handled inline, user messages are queued.
    /// Returns Some(true) if an interrupt arrived.
    fn pump(&mut self, timeout: Duration) -> Option<bool> {
        match self.rx.recv_timeout(timeout) {
            Ok(Some(msg)) => match msg["type"].as_str() {
                Some("control_request") => Some(self.handle_control(&msg)),
                Some("user") => {
                    emit(&self.base(json!({"type":"command_lifecycle","command_uuid":msg["uuid"],"state":"queued"})));
                    self.queue.push_back(msg);
                    Some(false)
                }
                _ => Some(false),
            },
            Ok(None) => {
                self.eof = true;
                None
            }
            Err(RecvTimeoutError::Timeout) => Some(false),
            Err(RecvTimeoutError::Disconnected) => {
                self.eof = true;
                None
            }
        }
    }

    /// Waits for the host's answer to one of our control requests.
    fn wait_response(&mut self, request_id: &str) -> Option<Value> {
        loop {
            let msg = match self.rx.recv() {
                Ok(Some(m)) => m,
                _ => {
                    self.eof = true;
                    return None;
                }
            };
            match msg["type"].as_str() {
                Some("control_response")
                    if msg["response"]["request_id"].as_str() == Some(request_id) =>
                {
                    emit(&msg); // the real CLI echoes host replies
                    return Some(msg["response"]["response"].clone());
                }
                Some("control_request") => {
                    if self.handle_control(&msg) {
                        return None; // interrupted while waiting
                    }
                }
                Some("user") => {
                    emit(&self.base(json!({"type":"command_lifecycle","command_uuid":msg["uuid"],"state":"queued"})));
                    self.queue.push_back(msg);
                }
                _ => {}
            }
        }
    }

    fn assistant(&mut self, content: Value) {
        let msg_id = format!("msg_{}", &uuid()[..8]);
        let u = uuid();
        let v = json!({"type":"assistant","message":{"id":msg_id,"type":"message","role":"assistant","model":self.model,"content":content,"usage":{"input_tokens":10,"output_tokens":20}},"parent_tool_use_id":null,"session_id":self.session_id,"uuid":u});
        emit(&v);
        let parent = self.last_uuid.replace(u.clone());
        self.record(
            json!({"type":"assistant","uuid":u,"parentUuid":parent,"message":v["message"].clone()}),
        );
    }

    fn tool_result(&mut self, tool_use_id: &str, content: &str, is_error: bool) {
        let u = uuid();
        let message = json!({"role":"user","content":[{"type":"tool_result","tool_use_id":tool_use_id,"content":content,"is_error":is_error}]});
        emit(
            &json!({"type":"user","message":message,"parent_tool_use_id":null,"session_id":self.session_id,"uuid":u}),
        );
        let parent = self.last_uuid.replace(u.clone());
        self.record(json!({"type":"user","uuid":u,"parentUuid":parent,"message":message}));
    }

    /// Streams `text` as partial events, then the final assistant message. Returns false if interrupted.
    fn stream_text(&mut self, text: &str) -> bool {
        let msg_id = format!("msg_{}", &uuid()[..8]);
        let sid = self.session_id.clone();
        let mid = msg_id.clone();
        let ev = move |e: Value| json!({"type":"stream_event","event":e,"parent_tool_use_id":null,"session_id":sid,"uuid":uuid(),"api_message_id":mid});
        emit(&ev(
            json!({"type":"message_start","message":{"id":msg_id,"type":"message","role":"assistant","model":self.model,"content":[],"usage":{"input_tokens":10,"output_tokens":1}}}),
        ));
        emit(&ev(
            json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        ));
        let words: Vec<&str> = text.split_inclusive(' ').collect();
        for chunk in words.chunks(3) {
            if let Some(true) = self.pump(self.chunk_delay) {
                emit(&ev(json!({"type":"content_block_stop","index":0})));
                return false;
            }
            emit(&ev(
                json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":chunk.concat()}}),
            ));
        }
        emit(&ev(json!({"type":"content_block_stop","index":0})));
        self.assistant(json!([{"type":"text","text":text}]));
        emit(&ev(
            json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":20}}),
        ));
        emit(&ev(json!({"type":"message_stop"})));
        true
    }

    /// One tool call needing approval. Returns the host decision, or None if interrupted.
    fn ask_tool(&mut self, name: &str, input: Value, suggestions: Value) -> Option<Value> {
        let tool_use_id = format!("toolu_{}", &uuid()[..12]);
        self.assistant(json!([{"type":"tool_use","id":tool_use_id,"name":name,"input":input}]));
        self.req += 1;
        let request_id = format!("fake-req-{}", self.req);
        emit(
            &json!({"type":"control_request","request_id":request_id,"request":{
            "subtype":"can_use_tool","tool_name":name,"display_name":name,"input":input,
            "description": input.get("file_path").and_then(Value::as_str).unwrap_or(name),
            "permission_suggestions":suggestions,"tool_use_id":tool_use_id}}),
        );
        let decision = self.wait_response(&request_id)?;
        Some(json!({"decision": decision, "tool_use_id": tool_use_id}))
    }

    /// `get_context_usage` in the shape Claude Code 2.1.337 answers with; messages grow per turn.
    fn context_usage(&self) -> Value {
        let max: u64 = 200_000;
        let used = [
            ("system_prompt", "System prompt", 3_600u64),
            ("system_tools", "System tools", 9_900),
            ("messages", "Messages", 400 + 600 * u64::from(self.turns)),
        ];
        let total: u64 = used.iter().map(|c| c.2).sum();
        let buffer = 33_000u64;
        let mut categories: Vec<Value> = used
            .iter()
            .map(|(id, name, tokens)| json!({"id": id, "name": name, "tokens": tokens, "kind": "used"}))
            .collect();
        categories.push(json!({"id":"system_tools_deferred","name":"System tools (deferred)","tokens":21_000,"isDeferred":true,"kind":"deferred"}));
        categories.push(json!({"id":"autocompact_buffer","name":"Autocompact buffer","tokens":buffer,"kind":"buffer"}));
        categories.push(json!({"id":"free_space","name":"Free space","tokens":max - total - buffer,"kind":"free"}));
        json!({"categories": categories, "totalTokens": total, "maxTokens": max, "rawMaxTokens": max,
            "percentage": total * 100 / max, "autoCompactThreshold": max - buffer, "isAutoCompactEnabled": true, "model": self.model})
    }

    /// Files written at or after `user_message_id`. A dry run reports the undo (lines Claude added
    /// are `deletions`); applying forgets those writes.
    fn rewind(&mut self, user_message_id: &str, dry_run: bool) -> Value {
        let Some(from) = self.turn_order.iter().position(|u| u == user_message_id) else {
            return json!({"canRewind": false, "error": "No file checkpoint for that message."});
        };
        let later: std::collections::HashSet<&str> =
            self.turn_order[from..].iter().map(String::as_str).collect();
        let hit: Vec<&(String, String, u64)> = self
            .writes
            .iter()
            .filter(|w| later.contains(w.0.as_str()))
            .collect();
        if dry_run {
            let mut files: Vec<&str> = hit.iter().map(|w| w.1.as_str()).collect();
            files.sort_unstable();
            files.dedup();
            let deletions: u64 = hit.iter().map(|w| w.2).sum();
            return json!({"canRewind": true, "filesChanged": files, "insertions": 0, "deletions": deletions});
        }
        let keep: Vec<(String, String, u64)> = self
            .writes
            .iter()
            .filter(|w| !later.contains(w.0.as_str()))
            .cloned()
            .collect();
        self.writes = keep;
        json!({"canRewind": true, "skippedLinks": 0})
    }

    /// A tool call that needs no approval: the call, then its result.
    fn use_tool(&mut self, name: &str, input: Value, result: &str) -> String {
        let tool_use_id = format!("toolu_{}", &uuid()[..12]);
        self.assistant(json!([{"type":"tool_use","id":tool_use_id,"name":name,"input":input}]));
        self.tool_result(&tool_use_id, result, false);
        tool_use_id
    }

    /// A message a subagent sends while it works (shown live, never written to the transcript).
    fn subagent_message(&self, parent: &str, kind: &str, content: Value) {
        let message = if kind == "assistant" {
            json!({"id": format!("msg_{}", &uuid()[..8]), "type":"message","role":"assistant","model":self.model,"content":content})
        } else {
            json!({"role":"user","content":content})
        };
        emit(
            &json!({"type": kind, "message": message, "parent_tool_use_id": parent, "session_id": self.session_id, "uuid": uuid()}),
        );
    }

    fn run_turn(&mut self, msg: Value) {
        let user_uuid = msg["uuid"].as_str().unwrap_or_default().to_owned();
        let content = msg["message"]["content"].clone();
        let text = match &content {
            Value::String(s) => s.clone(),
            Value::Array(blocks) => blocks
                .iter()
                .filter_map(|b| b["text"].as_str())
                .collect::<Vec<_>>()
                .join(" "),
            _ => String::new(),
        };
        if text == "simulate refusal before echo" {
            emit(&self.base(
                json!({"type":"command_lifecycle","command_uuid":user_uuid,"state":"cancelled"}),
            ));
            emit(&self.base(json!({"type":"result","subtype":"error","is_error":true})));
            return;
        }
        emit(
            &self.base(
                json!({"type":"command_lifecycle","command_uuid":user_uuid,"state":"started"}),
            ),
        );
        self.emit_init();
        emit(&self.base(json!({"type":"system","subtype":"status","status":"requesting","user_message_uuids":[user_uuid]})));
        let message = json!({"role":"user","content":content});
        emit(
            &json!({"type":"user","message":message,"session_id":self.session_id,"parent_tool_use_id":null,"uuid":user_uuid,"timestamp":now_iso(),"isReplay":true}),
        );
        let parent = self.last_uuid.replace(user_uuid.clone());
        self.record(json!({"type":"user","uuid":user_uuid,"parentUuid":parent,"message":message}));
        self.turn_order.push(user_uuid.clone());

        let lower = text.to_lowercase();
        let interrupted;
        if lower.contains("crash") {
            eprintln!("fake-claude: simulated crash");
            std::process::exit(3);
        } else if lower.contains("question") {
            let input = json!({"questions":[{"question":"Which color do you prefer?","header":"Color","multiSelect":false,
                "options":[{"label":"Red","description":"Warm and bold."},{"label":"Blue","description":"Calm and cool."}]}]});
            match self.ask_tool("AskUserQuestion", input, json!([])) {
                Some(r) => {
                    let d = &r["decision"];
                    let answer = d["updatedInput"]["answers"]
                        .as_object()
                        .and_then(|a| a.values().next())
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "nothing".into());
                    let tid = r["tool_use_id"].as_str().unwrap_or_default().to_owned();
                    if d["behavior"] == "allow" {
                        self.tool_result(&tid, &format!("User answered: {answer}"), false);
                        interrupted = !self.stream_text(&format!("You picked {answer}."));
                    } else {
                        self.tool_result(&tid, "User declined to answer", true);
                        interrupted = !self.stream_text("No problem, skipping the question.");
                    }
                }
                None => interrupted = true,
            }
        } else if lower.contains("todo") {
            let first = json!({"todos":[
                {"content":"Read the code","status":"in_progress","activeForm":"Reading the code"},
                {"content":"Make the change","status":"pending","activeForm":"Making the change"},
                {"content":"Run the tests","status":"pending","activeForm":"Running the tests"}]});
            self.use_tool("TodoWrite", first, "Todos have been modified successfully.");
            let second = json!({"todos":[
                {"content":"Read the code","status":"completed","activeForm":"Reading the code"},
                {"content":"Make the change","status":"completed","activeForm":"Making the change"},
                {"content":"Run the tests","status":"in_progress","activeForm":"Running the tests"}]});
            self.use_tool(
                "TodoWrite",
                second,
                "Todos have been modified successfully.",
            );
            interrupted = !self.stream_text("Two of three done; running the tests next.");
        } else if lower.contains("task") {
            let tid = format!("toolu_{}", &uuid()[..12]);
            self.assistant(json!([{"type":"tool_use","id":tid,"name":"Agent","input":{
                "description":"Count lines","subagent_type":"general-purpose",
                "prompt":"Count the lines in README.md and reply with the number.","run_in_background":false}}]));
            let read = format!("toolu_{}", &uuid()[..12]);
            self.subagent_message(&tid, "assistant", json!([{"type":"tool_use","id":read,"name":"Read","input":{"file_path": format!("{}/README.md", self.cwd)}}]));
            self.subagent_message(
                &tid,
                "user",
                json!([{"type":"tool_result","tool_use_id":read,"content":"(12 lines)"}]),
            );
            self.subagent_message(
                &tid,
                "assistant",
                json!([{"type":"text","text":"Counting…"}]),
            );
            self.subagent_message(&tid, "assistant", json!([{"type":"text","text":"12"}]));
            self.tool_result(&tid, "README.md has 12 lines.", false);
            interrupted = !self.stream_text("The subagent counted 12 lines in README.md.");
        } else if lower.contains("edit") {
            let path = format!("{}/fake-output.txt", self.cwd);
            let input = json!({"file_path": path, "old_string": "hello", "new_string": "hello again\nand a new line", "replace_all": false});
            match self.ask_tool(
                "Edit",
                input,
                json!([{"type":"setMode","mode":"acceptEdits","destination":"session"}]),
            ) {
                Some(r) => {
                    let tid = r["tool_use_id"].as_str().unwrap_or_default().to_owned();
                    if r["decision"]["behavior"] == "allow" {
                        self.writes.push((user_uuid.clone(), path.clone(), 2));
                        self.tool_result(
                            &tid,
                            &format!("The file {path} has been updated."),
                            false,
                        );
                        interrupted = !self.stream_text("Edited `fake-output.txt`.");
                    } else {
                        self.tool_result(
                            &tid,
                            r["decision"]["message"].as_str().unwrap_or("denied"),
                            true,
                        );
                        interrupted = !self.stream_text("ok, skipped");
                    }
                }
                None => interrupted = true,
            }
        } else if lower.contains("plan") {
            let plan = "# Plan: add a README\n\n1. Draft sections: intro, setup, usage.\n2. Write `README.md`.\n\n## Verification\nOpen the file and check it renders.";
            match self.ask_tool("ExitPlanMode", json!({"plan": plan}), json!([])) {
                Some(r) => {
                    let tid = r["tool_use_id"].as_str().unwrap_or_default().to_owned();
                    if r["decision"]["behavior"] == "allow" {
                        self.mode = "default".into();
                        emit(&self.base(json!({"type":"system","subtype":"status","status":null,"permissionMode":"default"})));
                        self.tool_result(&tid, "User has approved your plan.", false);
                        interrupted = !self.stream_text("Plan approved. Starting now.");
                    } else {
                        let why = r["decision"]["message"].as_str().unwrap_or("").to_owned();
                        self.tool_result(&tid, &why, true);
                        interrupted = !self.stream_text("Understood — I'll keep planning.");
                    }
                }
                None => interrupted = true,
            }
        } else if self.writes_files && (lower.contains("permission") || lower.contains("write")) {
            // Edits pre-approved: write the file (its text tells attempts apart) and say so.
            let path = format!("{}/fake-output.txt", self.cwd);
            let content = format!("{}\n", text.trim());
            let tid = format!("toolu_{}", &uuid()[..12]);
            self.assistant(json!([{"type":"tool_use","id":tid,"name":"Write","input":{"file_path":path,"content":content}}]));
            let _ = std::fs::write(&path, &content);
            self.writes.push((
                user_uuid.clone(),
                path.clone(),
                content.lines().count() as u64,
            ));
            self.tool_result(
                &tid,
                &format!("File created successfully at: {path}"),
                false,
            );
            interrupted = !self.stream_text("Done — I created `fake-output.txt`.");
        } else if lower.contains("permission") || lower.contains("write") {
            let path = format!("{}/fake-output.txt", self.cwd);
            let suggestions =
                json!([{"type":"setMode","mode":"acceptEdits","destination":"session"}]);
            match self.ask_tool(
                "Write",
                json!({"file_path": path, "content": "hello from fake-claude\n"}),
                suggestions,
            ) {
                Some(r) => {
                    let tid = r["tool_use_id"].as_str().unwrap_or_default().to_owned();
                    if r["decision"]["behavior"] == "allow" {
                        self.writes.push((user_uuid.clone(), path.clone(), 1));
                        self.tool_result(
                            &tid,
                            &format!("File created successfully at: {path}"),
                            false,
                        );
                        interrupted = !self.stream_text("Done — I created `fake-output.txt`.");
                    } else {
                        let why = r["decision"]["message"]
                            .as_str()
                            .unwrap_or("denied")
                            .to_owned();
                        self.tool_result(&tid, &why, true);
                        interrupted = !self.stream_text("ok, skipped");
                    }
                }
                None => interrupted = true,
            }
        } else if lower.contains("slow") {
            let long: String = (1..=200)
                .map(|i| format!("Line {i} of a deliberately slow answer.\n"))
                .collect();
            let saved = self.chunk_delay;
            self.chunk_delay = Duration::from_millis(40);
            interrupted = !self.stream_text(&long);
            self.chunk_delay = saved;
        } else {
            let reply = format!(
                "You said: **{}**\n\nHere is some sample output:\n\n```rust\nfn main() {{\n    println!(\"hello\");\n}}\n```\n\n- one\n- two\n",
                text.trim()
            );
            interrupted = !self.stream_text(&reply);
        }

        if interrupted {
            let u = uuid();
            emit(
                &json!({"type":"user","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]},"parent_tool_use_id":null,"session_id":self.session_id,"uuid":u}),
            );
            emit(&self.base(json!({"type":"result","subtype":"error_during_execution","is_error":true,"num_turns":1,"duration_ms":100,"total_cost_usd":0.0,"terminal_reason":"aborted_streaming","errors":[]})));
            emit(&self.base(
                json!({"type":"command_lifecycle","command_uuid":user_uuid,"state":"cancelled"}),
            ));
        } else {
            self.turns += 1;
            if self.turns == 1 {
                let title: String = text
                    .split_whitespace()
                    .take(6)
                    .collect::<Vec<_>>()
                    .join(" ");
                self.record_meta(
                    json!({"type":"ai-title","aiTitle":title,"sessionId":self.session_id}),
                );
            }
            emit(&self.base(json!({"type":"result","subtype":"success","is_error":false,"num_turns":1,"duration_ms":420,"duration_api_ms":400,
                "total_cost_usd":0.0012 * f64::from(self.turns),"result":"ok","stop_reason":"end_turn","terminal_reason":"completed","permission_denials":[],
                "usage":{"input_tokens":10,"output_tokens":20}})));
            emit(&self.base(
                json!({"type":"command_lifecycle","command_uuid":user_uuid,"state":"completed"}),
            ));
        }
        if let Some(last) = self.last_uuid.clone() {
            self.record_meta(json!({"type":"last-prompt","leafUuid":last,"lastPrompt":text,"sessionId":self.session_id}));
        }
    }

    fn run(&mut self) {
        loop {
            if let Some(next) = self.queue.pop_front() {
                self.run_turn(next);
                continue;
            }
            if self.eof {
                break;
            }
            self.pump(Duration::from_millis(200));
        }
    }
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn encode_cwd(cwd: &str) -> String {
    cwd.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

fn interactive() {
    // Minimal TUI stand-in for terminal-mode tests.
    println!("fake codex (interactive) — type 'exit' to quit");
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim() == "exit" {
            break;
        }
        println!("echo: {line}");
    }
}

/// The CLI version this fake claims to be.
fn version() -> String {
    std::env::var("FAKE_CLAUDE_VERSION").unwrap_or_else(|_| "0.179.0".into())
}

mod mock_control;
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if mock_control::run(&args) {
        return;
    }
    if args.iter().any(|a| a == "--version" || a == "-v") {
        println!("{} (Fake Claude)", version());
        return;
    }
    if !args.iter().any(|a| a == "-p" || a == "--print")
        && let Some(code) = manage::subcommand(&args)
    {
        std::process::exit(code);
    }
    if !args.iter().any(|a| a == "-p" || a == "--print") {
        interactive();
        return;
    }
    let session_id = arg_value(&args, "--session-id")
        .or_else(|| arg_value(&args, "--resume"))
        .unwrap_or_else(uuid);
    let cwd = std::env::current_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let transcript = std::env::var_os("CODEX_HOME").map(|dir| {
        let project = std::path::Path::new(&dir)
            .join("sessions")
            .join(encode_cwd(&cwd));
        let _ = std::fs::create_dir_all(&project);
        project.join(format!("{session_id}.jsonl"))
    });
    // Resuming continues after the last record of the existing transcript.
    let last_uuid = transcript
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|body| {
            body.lines()
                .rev()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .find_map(|v| v["uuid"].as_str().map(str::to_owned))
        });

    let (tx, rx) = mpsc::channel::<Option<Value>>();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(v) = serde_json::from_str::<Value>(&line)
                && tx.send(Some(v)).is_err()
            {
                return;
            }
        }
        let _ = tx.send(None);
    });
    let delay_ms = std::env::var("FAKE_CLAUDE_CHUNK_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(15);
    let mut fake = Fake {
        session_id,
        cwd,
        effort: arg_value(&args, "--effort"),
        model: arg_value(&args, "--model").unwrap_or_else(|| "fake-sonnet".into()),
        mode: arg_value(&args, "--permission-mode").unwrap_or_else(|| "default".into()),
        rx,
        queue: VecDeque::new(),
        transcript,
        last_uuid,
        turns: 0,
        eof: false,
        req: 0,
        chunk_delay: Duration::from_millis(delay_ms),
        mgmt: manage::State::default(),
        turn_order: Vec::new(),
        writes: Vec::new(),
        writes_files: matches!(
            arg_value(&args, "--permission-mode").as_deref(),
            Some("acceptEdits" | "bypassPermissions")
        ),
    };
    fake.run();
}
