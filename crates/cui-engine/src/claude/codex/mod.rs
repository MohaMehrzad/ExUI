//! Codex app-server v2 over private stdio with a native Antigravity (`agy acp`)
//! peer runtime and cross-engine continuity ledger. Only normalized events reach browsers.
mod approvals;
mod events;
mod forms;
mod teams;
use super::{StartSpec, Target, agy, continuity, rewind, session::MAX_LINE_BYTES};
use crate::control::usage::UsageStream;
use crate::store::Db;
use anyhow::{Context, Result, bail, ensure};
use cui_protocol::outbound;
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
pub(in crate::claude) use teams::{BridgeEvent, next_event};
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, ChildStdout};
use tokio_util::codec::{FramedRead, LinesCodec};

pub type Output = FramedRead<ChildStdout, LinesCodec>;
pub fn output(child: &mut Child) -> Result<Output> {
    Ok(FramedRead::new(
        child.stdout.take().context("Codex stdout unavailable")?,
        LinesCodec::new_with_max_length(MAX_LINE_BYTES),
    ))
}

#[derive(Debug)]
pub enum Effect {
    Team(Box<crate::team::TeamRun>),
    Wire(Value),
    Ui(Value),
    Error(String),
    /// The permission response was rejected before delivery. Keep the card pending.
    AnswerRejected(String),
    QueuedCorrection {
        uuid: String,
        preview: String,
    },
}
use Effect::{Error, Ui, Wire};
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn array(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn reply(id: &str, r: Result<Value>) -> Effect {
    let frame = match r {
        Ok(data) => outbound::control_success(id, data),
        Err(e) => outbound::control_error(id, &e.to_string()),
    };
    Ui(serde_json::from_str(&frame).expect("serialized control frame"))
}
fn lifecycle(id: &str, state: &str) -> Effect {
    Ui(json!({"type":"command_lifecycle","command_uuid":id,"state":state}))
}

async fn write(child: &mut Child, v: Value) -> Result<()> {
    let input = child.stdin.as_mut().context("missing Codex input")?;
    input.write_all(format!("{v}\n").as_bytes()).await?;
    Ok(())
}
async fn call(
    child: &mut Child,
    stdout: &mut Output,
    method: &str,
    params: Value,
) -> Result<Value> {
    let id = format!("start-{method}");
    write(child, json!({"id":id,"method":method,"params":params})).await?;
    loop {
        let v: Value = tokio::select! {
            msg=stdout.next()=>serde_json::from_str(&msg.context("Codex exited during startup")??)?,
            read=async {
                use tokio::io::AsyncReadExt;
                let mut buf=[0u8;2048];
                let n=child.stderr.as_mut().context("missing stderr")?.read(&mut buf).await?;

                Ok::<_,anyhow::Error>(n)
            }, if child.stderr.is_some()=> {
                if read?==0 {bail!("Codex closed its diagnostic stream during startup")}
                continue
            }
        };
        if v["id"] == id && v["method"].is_null() {
            if let Some(e) = v.get("error") {
                bail!("{method}: {}", text(&e["message"]))
            }
            return v.get("result").cloned().context("missing Codex response");
        }
        if v.get("method").is_some() && v.get("id").is_some() {
            write(child,json!({"id":v["id"],"error":{"code":-32601,"message":"No active session to authorize this request"}})).await?;
        }
    }
}
fn security(mode: &str, roots: &[String]) -> (&'static str, &'static str, Value) {
    match mode {
        "bypassPermissions" => (
            "danger-full-access",
            "never",
            json!({"type":"dangerFullAccess"}),
        ),
        "dontAsk" | "plan" => (
            "read-only",
            "never",
            json!({"type":"readOnly","networkAccess":false}),
        ),
        _ => (
            "workspace-write",
            if mode == "acceptEdits" {
                "never"
            } else {
                "on-request"
            },
            json!({"type":"workspaceWrite","writableRoots":roots,"networkAccess":false,"excludeTmpdirEnvVar":false,"excludeSlashTmp":false}),
        ),
    }
}
fn thread_request(spec: &StartSpec) -> (&'static str, Value) {
    let opt = &spec.options;
    let (sandbox, approval, _) = security(
        opt.permission_mode.as_deref().unwrap_or_default(),
        &opt.add_dirs,
    );
    let mut p = json!({"cwd":spec.cwd,"sandbox":sandbox,"approvalPolicy":approval,"approvalsReviewer":"user"});
    if let Some(m) = &opt.model
        && m != "default"
    {
        p["model"] = json!(m);
    }
    if !opt.add_dirs.is_empty() {
        p["config"] = json!({"sandbox_workspace_write.writable_roots":opt.add_dirs});
    }
    let method = match &spec.target {
        Target::New { .. } => "thread/start",
        Target::Resume { session_id } => {
            p["threadId"] = json!(session_id);
            p["excludeTurns"] = json!(true);
            "thread/resume"
        }
        Target::Fork { from, at, .. } => {
            p["threadId"] = json!(from);
            p["excludeTurns"] = json!(true);
            if let Some(at) = at {
                p["beforeTurnId"] = json!(at);
            }
            "thread/fork"
        }
    };
    (method, p)
}

#[derive(Clone)]
struct Settings {
    mode: String,
    model: String,
    effort: Option<String>,
    roots: Vec<String>,
}
impl Settings {
    fn params(&self, id: &str) -> Value {
        let (_, approval, sandbox) = security(&self.mode, &self.roots);
        let kind = if self.mode == "plan" {
            "plan"
        } else {
            "default"
        };
        json!({"threadId":id,"approvalPolicy":approval,"approvalsReviewer":"user","sandboxPolicy":sandbox,"model":self.model,"effort":self.effort,
            "collaborationMode":{"mode":kind,"settings":{"model":self.model,"reasoning_effort":self.effort,"developer_instructions":null}}})
    }
}
enum Request {
    WorkspaceSave(Value, tokio::time::Instant),
    Control(String),
    Settings(String, Settings),
    RefreshEffort(String, Settings, u8),
    Turn(String),
    Steer(String),
    Compact(String),
}
struct Steering {
    id: String,
    prompt: String,
    had_images: bool,
    accepted: bool,
}

#[derive(Default)]
struct CodexTurnCapture {
    steering: Vec<Steering>,
    model: String,
    was_team: bool,
    user_prompt: String,
    had_images: bool,
    files_changed: Vec<continuity::FileChangeSummary>,
    commands_run: Vec<continuity::CommandSummary>,
    assistant_answer: String,
}
impl CodexTurnCapture {
    fn accept_steer(&mut self, client: &str) {
        if let Some(note) = self.steering.iter_mut().find(|s| s.id == client) {
            note.accepted = true;
        }
    }

    fn finish_steering(&mut self) {
        for note in self.steering.drain(..).filter(|s| s.accepted) {
            continuity::append_correction(&mut self.user_prompt, &note.prompt);
            self.had_images |= note.had_images;
        }
    }
}

pub struct Bridge {
    pub id: String,
    providers: crate::team::Providers,
    team: Option<teams::Turn>,
    previous_team: Option<Value>,
    team_context: bool,
    continuity_injected: bool,
    agy: Option<agy::AgyRuntime>,
    agy_active: bool,
    ledger: continuity::SessionLedger,
    codex_capture: Option<CodexTurnCapture>,
    steering_completion: Option<(Value, tokio::time::Instant)>,
    db: Db,
    cwd: PathBuf,
    version: String,
    settings: Settings,
    initial_model: String,
    active: Option<String>,
    starting: bool,
    stop_requested: bool,
    queue: VecDeque<Value>,
    pending: HashMap<String, Value>,
    requests: HashMap<String, Request>,
    next: u64,
    usage: Value,
    account_usage: UsageStream,
    plan: Option<String>,
    stream: Option<String>,
    diff: Option<String>,
    emitted_user: Option<String>,
    messages: HashMap<String, Value>,
    changes: HashMap<String, Value>,
    skills: Vec<Value>,
    models: Vec<Value>,
    catalog_error: Option<String>,
}

async fn session_models(child: &mut Child, stdout: &mut Output) -> Result<Vec<Value>> {
    let mut params = json!({"limit":100});
    let mut models = Vec::new();
    for _ in 0..100 {
        let page = call(child, stdout, "model/list", params.clone()).await?;
        ensure!(page["data"].is_array(), "Invalid model/list response");
        models.extend(crate::control::probe::models(&page));
        let Some(cursor) = page["nextCursor"].as_str().filter(|s| !s.is_empty()) else {
            return Ok(models);
        };
        params["cursor"] = json!(cursor);
    }
    bail!("Too many pages from model/list")
}

fn check_effort(models: &[Value], model: &str, effort: &str) -> Result<()> {
    ensure!(super::valid_effort_id(effort), "Invalid reasoning effort");
    // A custom provider can have models outside the visible catalog. In that
    // case leave validation to Codex instead of imposing another model's list.
    if let Some(entry) = models.iter().find(|m| m["value"] == model) {
        ensure!(
            array(&entry["supportedEffortLevels"])
                .iter()
                .any(|v| v == effort),
            "{model} does not support {effort} reasoning effort"
        );
    }
    Ok(())
}

impl Bridge {
    pub(super) fn workspace_save_pending(&self) -> bool {
        self.requests
            .values()
            .any(|r| matches!(r, Request::WorkspaceSave(..)))
    }

    /// An approved plan can enqueue a follow-up entirely inside this bridge,
    /// without the browser ever sending a second message.
    pub(super) fn busy_for_update(&self) -> bool {
        self.starting
            || self.active.is_some()
            || self.agy_active
            || self.agy.as_ref().is_some_and(agy::AgyRuntime::is_busy)
            || !self.pending.is_empty()
            || !self.queue.is_empty()
            || self.changing_settings()
    }

    pub(in crate::claude) async fn shutdown(&mut self) {
        self.cancel_team_job();
        if let Some(rt) = self.agy.take() {
            rt.close().await;
        }
    }

    pub async fn connect(
        account_usage: UsageStream,
        providers: crate::team::Providers,
        child: &mut Child,
        stdout: &mut Output,
        spec: &StartSpec,
        db: Db,
    ) -> Result<Self> {
        let init=call(child,stdout,"initialize",json!({"clientInfo":{"name":"exui","title":"ExUI","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}})).await?;
        write(child, json!({"method":"initialized","params":{}})).await?;
        let (models, catalog_error) = match session_models(child, stdout).await {
            Ok(list) => (list, None),
            Err(e) => (vec![], Some(e.to_string())),
        };
        if let (Some(model), Some(effort)) = (&spec.options.model, &spec.options.effort) {
            check_effort(&models, model, effort)?;
        }
        let (mut method, mut params) = thread_request(spec);
        let mut history = Vec::new();
        let mut ledger = continuity::SessionLedger::default();
        if let Target::Fork { from, at, .. } = &spec.target {
            let source = call(
                child,
                stdout,
                "thread/read",
                json!({"threadId":from,"includeTurns":false}),
            )
            .await?;
            ensure!(
                &source["thread"]["id"] == from,
                "Codex returned a different source thread"
            );
            let path = PathBuf::from(
                source["thread"]["path"]
                    .as_str()
                    .context("Missing source chat history.")?,
            );
            ledger = continuity::SessionLedger::restore(
                &db,
                continuity::Source::Fork {
                    from,
                    before: at.as_deref(),
                },
                &path,
                text(&source["thread"]["model"]),
            )
            .await?;
            // Inherited injected turns retain their marker, but a child
            // thread need not have a local team report for its ancestor.
            if let Some(at) = at.clone()
                && let Some(fork) = tokio::task::spawn_blocking(move || {
                    crate::history::transcript::workspace_fork(&path, &at)
                })
                .await??
            {
                let map = params.as_object_mut().context("Invalid fork parameters.")?;
                map.remove("beforeTurnId");
                if let Some(last) = fork.last_native {
                    map.insert("lastTurnId".into(), json!(last));
                } else {
                    map.remove("threadId");
                    map.remove("excludeTurns");
                    method = "thread/start";
                }
                history = fork.messages;
            }
        }
        let result = call(child, stdout, method, params).await?;
        let providers = providers.in_workspace(&spec.cwd, text(&result["modelProvider"]));
        let id = text(&result["thread"]["id"]).to_owned();
        ensure!(
            uuid::Uuid::parse_str(&id).is_ok(),
            "Codex did not return a thread UUID"
        );
        if let Target::Resume { session_id } = &spec.target {
            ensure!(&id == session_id, "Codex resumed a different thread");
        }
        if let Some(p) = result["cwd"].as_str() {
            ensure!(
                std::fs::canonicalize(p)? == spec.cwd.canonicalize()?,
                "Codex returned a different working directory"
            );
        }
        if let Target::Fork { from, .. } = &spec.target {
            ensure!(from != &id, "Invalid workspace branch.");
        }
        if !history.is_empty() {
            call(
                child,
                stdout,
                "thread/inject_items",
                json!({"threadId":id,"items":history}),
            )
            .await?;
        }
        let model = text(&result["model"]).to_owned();
        ensure!(!model.is_empty(), "Codex did not select a model");
        let effort = if let Some(requested) = &spec.options.effort {
            check_effort(&models, &model, requested)?;
            Some(requested.clone())
        } else {
            result["reasoningEffort"]
                .as_str()
                .filter(|e| check_effort(&models, &model, e).is_ok())
                .map(str::to_owned)
        };
        if let Some(name) = &spec.options.name {
            call(
                child,
                stdout,
                "thread/name/set",
                json!({"threadId":id,"name":name}),
            )
            .await?;
        }
        let mut skills = vec![];
        if let Ok(list) = call(child, stdout, "skills/list", json!({"cwds":[spec.cwd]})).await {
            for group in array(&list["data"]) {
                for sk in array(&group["skills"]) {
                    if sk["enabled"] != false && sk["name"].is_string() {
                        skills.push(
                            json!({"name":sk["name"],"description":sk["description"],"skill":true}),
                        );
                    }
                }
            }
        }
        let usage = db
            .kv_get(&format!("usage:{id}"))
            .await?
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let mut rollout_path = result["thread"]["path"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        if matches!(spec.target, Target::Resume { .. }) && rollout_path.is_none() {
            let source = call(
                child,
                stdout,
                "thread/read",
                json!({"threadId":id,"includeTurns":false}),
            )
            .await?;
            ensure!(
                source["thread"]["id"] == id,
                "Codex returned a different chat history."
            );
            rollout_path = source["thread"]["path"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(PathBuf::from);
        }
        let (team_context, previous) =
            crate::team::previous(&db, &id, rollout_path.as_deref().and_then(|p| p.to_str()))
                .await?;
        let previous_team = previous.as_ref().and_then(crate::team::TeamRun::brief);
        if let Target::Resume { session_id } = &spec.target {
            let path = rollout_path.as_deref().context(
                "Cannot verify history for this chat. Wait for Codex to save it and retry.",
            )?;
            ledger = continuity::SessionLedger::restore(
                &db,
                continuity::Source::Resume(session_id),
                path,
                &model,
            )
            .await?;
        }
        if !matches!(spec.target, Target::New { .. }) {
            ledger.save(&db, &id).await?;
        }
        Ok(Self {
            id,
            providers,
            team: None,
            previous_team,
            team_context,
            continuity_injected: !matches!(spec.target, Target::New { .. }),
            agy: None,
            agy_active: false,
            ledger,
            codex_capture: None,
            steering_completion: None,
            db,
            skills,
            models,
            catalog_error,
            cwd: spec.cwd.clone(),
            version: text(&init["userAgent"])
                .split_whitespace()
                .next()
                .unwrap_or("Codex")
                .into(),
            initial_model: model.clone(),
            settings: Settings {
                mode: spec
                    .options
                    .permission_mode
                    .clone()
                    .unwrap_or_else(|| "default".into()),
                model,
                effort,
                roots: spec.options.add_dirs.clone(),
            },
            active: None,
            starting: false,
            stop_requested: false,
            queue: VecDeque::new(),
            pending: HashMap::new(),
            requests: HashMap::new(),
            next: 0,
            usage,
            account_usage,
            plan: None,
            stream: None,
            diff: None,
            emitted_user: None,
            messages: HashMap::new(),
            changes: HashMap::new(),
        })
    }
    fn init(&self) -> Effect {
        Ui(
            json!({"type":"system","subtype":"init","session_id":self.id,"cwd":self.cwd,"model":self.settings.model,"effort":self.settings.effort,"permissionMode":self.settings.mode,"claude_code_version":self.version,"slash_commands":["compact","review"],"capabilities":["msg_lifecycle_v1"]}),
        )
    }
    fn rpc(&mut self, method: &str, params: Value, request: Request) -> Effect {
        self.next += 1;
        let id = format!("exui-{}", self.next);
        self.requests.insert(id.clone(), request);
        Wire(json!({"id":id,"method":method,"params":params}))
    }
    fn submit(&mut self, m: Value, steer: bool) -> Vec<Effect> {
        if !steer && m.get("team").is_some() {
            return self.begin_team(m);
        }
        let id = text(&m["uuid"]).to_owned();
        let content = &m["message"]["content"];
        let input = if let Some(t) = content.as_str() {
            vec![json!({"type":"text","text":t,"text_elements":[]})]
        } else {
            array(content).iter().map(|b|match text(&b["type"]){
                "image"=>json!({"type":"image","url":format!("data:{};base64,{}",text(&b["source"]["media_type"]),text(&b["source"]["data"]))}),
                _=>json!({"type":"text","text":b["text"],"text_elements":[]}),
            }).collect()
        };
        if !steer {
            let prompt_text = if let Some(s) = content.as_str() {
                s.to_owned()
            } else {
                array(content)
                    .iter()
                    .filter_map(|b| b["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let had_images = array(content).iter().any(|b| b["type"] == "image");
            let active_model = self
                .team
                .as_ref()
                .map_or_else(|| self.settings.model.clone(), |t| t.run.executor.clone());
            self.codex_capture = Some(CodexTurnCapture {
                model: active_model,
                was_team: self.team.as_ref().is_some_and(|t| t.run.bypass.is_none()),
                user_prompt: prompt_text,
                had_images,
                ..Default::default()
            });
        }
        let cmd = text(content).trim();
        let action = if steer {
            if let Some(capture) = &mut self.codex_capture {
                let (prompt, had_images) = continuity::extract_user_text(content);
                capture.steering.push(Steering {
                    id: id.clone(),
                    prompt,
                    had_images,
                    accepted: false,
                });
            }
            if let Some(t) = &mut self.team {
                t.steered = true;
            }
            self.rpc("turn/steer",json!({"threadId":self.workspace_thread(),"clientUserMessageId":id,"expectedTurnId":self.active,"input":input}),Request::Steer(id.clone()))
        } else {
            self.starting = true;
            self.stop_requested = false;
            if cmd == "/compact" {
                self.rpc(
                    "thread/compact/start",
                    json!({"threadId":self.id}),
                    Request::Compact(id.clone()),
                )
            } else if cmd == "/review" || cmd.starts_with("/review ") {
                let target = if cmd == "/review" {
                    json!({"type":"uncommittedChanges"})
                } else {
                    json!({"type":"custom","instructions":cmd[8..].trim()})
                };
                self.rpc(
                    "review/start",
                    json!({"threadId":self.id,"target":target,"delivery":"inline"}),
                    Request::Turn(id.clone()),
                )
            } else {
                let mut params = self.turn_params();
                params["input"] = json!(input);
                params["clientUserMessageId"] = json!(id);
                self.rpc("turn/start", params, Request::Turn(id.clone()))
            }
        };
        self.messages.insert(id, m);
        vec![action]
    }
    fn cancel_queue(&mut self) -> Vec<Effect> {
        let mut out = Vec::new();
        let mut unsent = vec![];
        for m in self.queue.drain(..) {
            let content = &m["message"]["content"];
            let preview = content
                .as_str()
                .or_else(|| array(content).iter().find_map(|v| v["text"].as_str()))
                .unwrap_or("Image attachment");
            unsent.push(preview.chars().take(200).collect::<String>());
            out.push(lifecycle(text(&m["uuid"]), "cancelled"));
        }
        if !unsent.is_empty() {
            out.push(Error(format!(
                "Unsent follow-ups ({}): {}",
                unsent.len(),
                unsent.join(" · ")
            )));
        }
        out
    }
    fn changing_settings(&self) -> bool {
        self.requests
            .values()
            .any(|r| matches!(r, Request::Settings(..) | Request::RefreshEffort(..)))
    }
    pub fn expire(&mut self, id: &str) -> bool {
        let ambiguous = self
            .requests
            .values()
            .any(|r| matches!(r,Request::Settings(s,_)|Request::RefreshEffort(s,..) if s==id));
        self.requests
            .retain(|_, r| !matches!(r,Request::Control(s)|Request::Settings(s,_)|Request::RefreshEffort(s,..) if s==id));
        ambiguous
    }
    fn next_queued(&mut self) -> Vec<Effect> {
        if self.changing_settings()
            || self.starting
            || self.active.is_some()
            || self.agy_active
            || !self.pending.is_empty()
        {
            return vec![];
        }
        if let Some(m) = self.queue.pop_front() {
            return self.submit(m, false);
        }
        vec![]
    }
    fn enqueue(&mut self, m: Value) -> Vec<Effect> {
        let id = text(&m["uuid"]).to_owned();
        // An explicitly selected team always gets its own turn, even at the head of the queue.
        if self.active.is_some()
            && self.steering_completion.is_none()
            && !self.agy_active
            && m["priority"] == "now"
            && m.get("team").is_none()
            && self.team.as_ref().is_none_or(|t| !t.agy_turn)
            && !self.workspace_save_pending()
        {
            return self.submit(m, true);
        }
        if !self.changing_settings()
            && self.active.is_none()
            && !self.agy_active
            && !self.starting
            && self.pending.is_empty()
        {
            return self.submit(m, false);
        }
        if self.queue.len() >= 64 {
            return vec![
                lifecycle(&id, "cancelled"),
                Error("Queue is full. Your message was not sent.".into()),
            ];
        }
        if m["priority"] == "now" {
            self.queue.push_front(m)
        } else {
            self.queue.push_back(m)
        }
        vec![lifecycle(&id, "queued")]
    }

    pub async fn client(&mut self, line: &str) -> Vec<Effect> {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return vec![Error("Invalid host message".into())];
        };
        match text(&v["type"]) {
            "user" => self.enqueue(v),
            "control_response" => self.answer(&v["response"]).await,
            _ => self.control(text(&v["request_id"]), &v["request"]).await,
        }
    }
    async fn control(&mut self, id: &str, p: &Value) -> Vec<Effect> {
        let sub = text(&p["subtype"]);
        let ok = || reply(id, Ok(json!({})));
        let req = Request::Control(id.into());
        match sub {
            "initialize" => {
                let mut commands = vec![
                    json!({"name":"compact","description":"Summarize this thread to free context"}),
                    json!({"name":"review","description":"Review uncommitted changes or a custom target"}),
                ];
                commands.extend_from_slice(&self.skills);
                let mut out = vec![
                    self.init(),
                    reply(id, Ok(json!({"models":self.models,"commands":commands}))),
                ];
                if let Some(msg) = &self.catalog_error {
                    out.push(Error(format!("Model list unavailable: {msg}")));
                }
                out
            }
            "get_context_usage" | "get_session_cost" => {
                let used = self.usage["last"]["totalTokens"].as_u64().unwrap_or(0);
                vec![reply(
                    id,
                    Ok(
                        json!({"model":self.settings.model,"totalTokens":used,"maxTokens":self.usage["modelContextWindow"],"categories":[{"name":"Context","tokens":used,"kind":"used"}],"usage":self.usage["total"]}),
                    ),
                )]
            }
            "interrupt" => {
                let mut out = vec![];
                if self.active.is_none() {
                    let plans: Vec<_> = self
                        .pending
                        .keys()
                        .filter(|key| key.starts_with("plan:"))
                        .cloned()
                        .collect();
                    for key in plans {
                        self.pending.remove(&key);
                        out.push(Ui(
                            json!({"type":"control_cancel_request","request_id":key}),
                        ));
                        out.extend(self.cancel_queue());
                    }
                }
                if p["cancel_queued"] == true {
                    for m in self.queue.drain(..) {
                        out.push(lifecycle(text(&m["uuid"]), "cancelled"));
                    }
                }
                if self.steering_completion.is_some() {
                    out.extend(self.settle_steering(true).await);
                    out.push(ok());
                    return out;
                }
                if self.agy_active {
                    self.cancel_team_job();
                    if let Some(rt) = &mut self.agy {
                        for ev in rt.cancel_turn().await {
                            if let agy::AgyEvent::Ui(v) = ev {
                                out.push(Ui(v));
                            }
                        }
                    }
                    out.push(ok());
                    return out;
                }
                if self.team.is_some() {
                    self.cancel_team_job();
                    if self.active.is_none()
                        && !self
                            .requests
                            .values()
                            .any(|r| matches!(r, Request::Turn(_)))
                    {
                        self.end_team(crate::team::TeamPhase::Stopped, &mut out)
                            .await;
                        out.extend(self.cancel_queue());
                        out.push(ok());
                        return out;
                    }
                }
                if self.workspace_save_pending() {
                    out.extend(self.expire_workspace_save(true).await);
                    out.push(ok());
                } else if let Some(turn) = &self.active {
                    out.push(self.rpc(
                        "turn/interrupt",
                        json!({"threadId":self.workspace_thread(),"turnId":turn}),
                        req,
                    ));
                } else {
                    self.stop_requested = self.starting;
                    out.push(ok());
                }
                out
            }
            "cancel_async_message" => {
                let target = text(&p["message_uuid"]);
                if let Some(n) = self.queue.iter().position(|v| v["uuid"] == target) {
                    self.queue.remove(n);
                    vec![lifecycle(target, "cancelled"), ok()]
                } else {
                    vec![reply(
                        id,
                        Err(anyhow::anyhow!("Message has already left the queue")),
                    )]
                }
            }
            "set_permission_mode" | "set_model" | "set_effort" => {
                if self.changing_settings()
                    || self.starting
                    || self.active.is_some()
                    || self.agy_active
                    || !self.pending.is_empty()
                {
                    return vec![reply(
                        id,
                        Err(anyhow::anyhow!("Wait until the current turn has finished")),
                    )];
                }
                let mut settings = self.settings.clone();
                if sub == "set_permission_mode" {
                    settings.mode = text(&p["mode"]).into();
                } else if sub == "set_effort" {
                    settings.effort = match p.get("effort") {
                        Some(Value::Null) => None,
                        Some(Value::String(effort)) => {
                            if !super::valid_effort_id(effort) {
                                return vec![reply(
                                    id,
                                    Err(anyhow::anyhow!("Invalid reasoning effort")),
                                )];
                            }
                            if check_effort(&self.models, &settings.model, effort).is_err() {
                                settings.effort = Some(effort.clone());
                                return vec![self.rpc(
                                    "model/list",
                                    json!({"limit":100}),
                                    Request::RefreshEffort(id.into(), settings, 1),
                                )];
                            }
                            Some(effort.clone())
                        }
                        _ => {
                            return vec![reply(
                                id,
                                Err(anyhow::anyhow!("Invalid reasoning effort")),
                            )];
                        }
                    };
                } else {
                    let m = text(&p["model"]);
                    if m.is_empty() || m.len() > 200 || m.starts_with('-') {
                        return vec![reply(id, Err(anyhow::anyhow!("Invalid model")))];
                    }
                    settings.model = if m == "default" {
                        self.initial_model.clone()
                    } else {
                        m.into()
                    };
                    settings.effort = None;
                }
                vec![self.rpc(
                    "thread/settings/update",
                    settings.params(&self.id),
                    Request::Settings(id.into(), settings),
                )]
            }
            "rename_session" => vec![self.rpc(
                "thread/name/set",
                json!({"threadId":self.id,"name":p["title"]}),
                req,
            )],
            // Internal preflight only. These operations do not appear in the
            // list of permitted browser session controls.
            "update_loaded_threads" => vec![self.rpc("thread/loaded/list", json!({}), req)],
            "update_thread_state" => vec![self.rpc(
                "thread/read",
                json!({"threadId":p["threadId"],"includeTurns":false}),
                req,
            )],
            "update_terminals" => vec![self.rpc(
                "thread/backgroundTerminals/list",
                json!({"threadId":p["threadId"]}),
                req,
            )],
            "background_tasks" => vec![self.rpc(
                "thread/backgroundTerminals/list",
                json!({"threadId":self.id}),
                req,
            )],
            "stop_task" => vec![self.rpc(
                "thread/backgroundTerminals/terminate",
                json!({"threadId":self.id,"processId":p["task_id"]}),
                req,
            )],
            "mcp_status" => vec![self.rpc("mcpServerStatus/list", json!({}), req)],
            "mcp_reconnect" => vec![self.rpc("config/mcpServer/reload", json!({}), req)],
            "reload_skills" => vec![self.rpc(
                "skills/list",
                json!({"cwds":[self.cwd],"forceReload":true}),
                req,
            )],
            "reload_plugins" => vec![self.rpc("plugin/list", json!({"cwds":[self.cwd]}), req)],
            "rewind_files" if self.active.is_none() && !self.starting => {
                vec![reply(
                    id,
                    rewind::apply(
                        &self.db,
                        &self.id,
                        &self.cwd,
                        text(&p["user_message_id"]),
                        p["dry_run"] == true,
                        text(&p["previewToken"]),
                    )
                    .await,
                )]
            }
            "rewind_files" => vec![reply(
                id,
                Err(anyhow::anyhow!("Stop the current turn before rewinding")),
            )],
            _ => vec![reply(
                id,
                Err(anyhow::anyhow!("Unsupported Codex control: {sub}")),
            )],
        }
    }
}

#[cfg(test)]
mod tests;
