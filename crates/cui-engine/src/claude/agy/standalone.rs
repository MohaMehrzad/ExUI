//! Standalone native Antigravity session bridge (`agy acp --stdio` without Codex).
//!
//! Used when Codex CLI is not installed on the Mac or when resuming a session
//! stored in ExUI's native Antigravity session store (`<data_dir>/agy-sessions`).

use super::transcript::AgyTranscript;
use super::{AgyConnectOptions, AgyEvent, AgyRuntime, AgyTurnOutcome};
use crate::claude::codex::Effect;
use crate::claude::continuity::{
    EngineKind, SessionLedger, Source, TurnRecord, workspace_git_snapshot,
};
use crate::claude::{StartSpec, Target, rewind};
use crate::store::Db;
use crate::team::{
    self, ImageAttachment, Job, StageOutput, TeamOptions, TeamPhase, TeamRun, Update,
};
use anyhow::{Context, Result, anyhow};
use cui_protocol::outbound;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::PathBuf;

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
    Effect::Ui(serde_json::from_str(&frame).expect("serialized control frame"))
}

fn lifecycle(id: &str, state: &str) -> Effect {
    Effect::Ui(json!({"type": "command_lifecycle", "command_uuid": id, "state": state}))
}

fn plain(m: &Value) -> String {
    let content = &m["message"]["content"];
    content.as_str().map(str::to_owned).unwrap_or_else(|| {
        array(content)
            .iter()
            .filter_map(|v| v["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn extract_images(content: &Value) -> Vec<ImageAttachment> {
    array(content)
        .iter()
        .filter(|b| b["type"] == "image")
        .filter_map(|b| {
            let media_type = b["source"]["media_type"].as_str()?;
            let data = b["source"]["data"].as_str()?;
            (!media_type.is_empty() && !data.is_empty()).then(|| ImageAttachment {
                media_type: media_type.to_owned(),
                data: data.to_owned(),
            })
        })
        .collect()
}

struct TeamTurn {
    run: TeamRun,
    cancelled: bool,
    job: Option<Job>,
    writer: Option<team::Writer>,
    original: Option<Value>,
    prompt: String,
    images: Vec<ImageAttachment>,
    catalog: Option<team::Catalog>,
    pack: Option<team::memory::Pack>,
    review_input: Value,
    response: Option<Value>,
    changes: Value,
}

pub struct StandaloneBridge {
    pub id: String,
    providers: team::Providers,
    db: Db,
    cwd: PathBuf,
    add_dirs: Vec<String>,
    runtime: Option<AgyRuntime>,
    transcript: AgyTranscript,
    unsaved: Vec<Value>,
    unsaved_prompt: Option<String>,
    ledger: SessionLedger,
    model: String,
    initial_model: String,
    mode: String,
    mode_refused: bool,
    version: String,
    models: Vec<Value>,
    commands: Vec<Value>,
    usage: Value,
    starting: bool,
    active_turn: Option<String>,
    active_prompt: Option<(String, bool)>,
    pending_plan: Option<(String, String, Option<TeamOptions>)>,
    queue: VecDeque<Value>,
    team: Option<TeamTurn>,
    previous_team: Option<Value>,
}

impl StandaloneBridge {
    pub async fn connect(
        providers: team::Providers,
        spec: &StartSpec,
        db: Db,
        sessions_root: PathBuf,
    ) -> Result<Self> {
        let bin = providers
            .antigravity_bin()
            .context("Neither Codex nor Antigravity CLI was found.")?
            .to_owned();
        let env = providers.antigravity_env();
        let id = spec.target.session_id().to_owned();
        let mode = spec
            .options
            .permission_mode
            .clone()
            .unwrap_or_else(|| "default".into());
        let requested_model = spec
            .options
            .model
            .clone()
            .filter(|m| m != "default" && team::is_direct_antigravity_model(m))
            .unwrap_or_else(|| team::NEON.to_owned());

        let cwd = spec.cwd.clone();
        let target = spec.target.clone();
        let snapshot_db = db.clone();
        let mut transcript = tokio::task::spawn_blocking(move || {
            AgyTranscript::prepare(&sessions_root, &target, &cwd, Some(&snapshot_db))
        })
        .await??;
        let mut ledger = match &spec.target {
            Target::Resume { session_id } => {
                SessionLedger::restore(
                    &db,
                    Source::Resume(session_id),
                    transcript.path(),
                    &requested_model,
                )
                .await?
            }
            Target::Fork { from, .. } => {
                SessionLedger::restore(
                    &db,
                    Source::Fork { from, before: None },
                    transcript.path(),
                    &requested_model,
                )
                .await?
            }
            Target::New { .. } => SessionLedger::default(),
        };

        let resume_agy = (matches!(spec.target, Target::Resume { .. }) && !transcript.recovering())
            .then(|| ledger.agy_session_id.clone())
            .flatten();

        let runtime = AgyRuntime::connect(AgyConnectOptions {
            bin: &bin,
            env: &env,
            cwd: &spec.cwd,
            model: &requested_model,
            mode: &mode,
            add_dirs: &spec.options.add_dirs,
            resume_session_id: resume_agy.as_deref(),
        })
        .await?;

        if !runtime.loaded_existing {
            ledger.agy_synced_seq = 0;
        }
        ledger.agy_session_id = Some(runtime.session_id.clone());

        let model = runtime.model.clone();
        let version = runtime.version.clone();
        let models = runtime.available_models.clone();
        let commands = runtime.commands.clone();

        ledger.save(&db, &id).await?;
        if let Some(name) = &spec.options.name {
            transcript.append_title("custom-title", name)?;
        }

        let usage = db
            .kv_get(&format!("usage:{id}"))
            .await?
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let previous_team = if matches!(spec.target, Target::Resume { .. }) {
            team::previous(&db, &id, transcript.path().to_str())
                .await?
                .1
                .and_then(|r| r.brief())
        } else {
            None
        };
        let providers = providers.in_antigravity_workspace(&spec.cwd);
        transcript.publish()?;

        Ok(Self {
            id,
            providers,
            db,
            cwd: spec.cwd.clone(),
            add_dirs: spec.options.add_dirs.clone(),
            runtime: Some(runtime),
            transcript,
            unsaved: Vec::new(),
            unsaved_prompt: None,
            ledger,
            initial_model: model.clone(),
            model,
            mode,
            mode_refused: false,
            version,
            models,
            commands,
            usage,
            starting: false,
            active_turn: None,
            active_prompt: None,
            pending_plan: None,
            queue: VecDeque::new(),
            team: None,
            previous_team,
        })
    }

    pub fn pid(&self) -> i32 {
        self.runtime.as_ref().map_or(-1, AgyRuntime::pid)
    }

    pub fn busy_for_update(&self) -> bool {
        self.starting
            || !self.unsaved.is_empty()
            || self.unsaved_prompt.is_some()
            || self.active_turn.is_some()
            || self.pending_plan.is_some()
            || !self.queue.is_empty()
            || self.runtime.as_ref().is_some_and(AgyRuntime::is_busy)
    }

    fn init(&self) -> Effect {
        Effect::Ui(json!({
            "type": "system",
            "subtype": "init",
            "session_id": self.id,
            "cwd": self.cwd,
            "model": self.model,
            "effort": Value::Null,
            "permissionMode": self.mode,
            "claude_code_version": self.version,
            "slash_commands": [],
            "capabilities": ["msg_lifecycle_v1"]
        }))
    }

    pub(in crate::claude) async fn next_event(&mut self) -> crate::claude::codex::BridgeEvent {
        let team_job = self.team.as_mut().and_then(|t| t.job.as_mut());
        let agy_rt = self.runtime.as_mut();
        match (team_job, agy_rt) {
            (Some(job), Some(rt)) => tokio::select! {
                u = job.next() => crate::claude::codex::BridgeEvent::Team(Box::new(u)),
                ev = rt.next_event() => crate::claude::codex::BridgeEvent::Agy(ev),
            },
            (Some(job), None) => {
                crate::claude::codex::BridgeEvent::Team(Box::new(job.next().await))
            }
            (None, Some(rt)) => crate::claude::codex::BridgeEvent::Agy(rt.next_event().await),
            (None, None) => std::future::pending().await,
        }
    }

    pub fn cancel_team_job(&mut self) {
        if let Some(t) = &mut self.team {
            t.cancelled = true;
            t.job = None;
        }
    }

    pub async fn shutdown(&mut self) {
        self.cancel_team_job();
        if self.active_turn.is_some()
            && let Some(rt) = &mut self.runtime
        {
            for event in rt.finish_for_stop().await {
                for effect in self.handle_agy_event(event).await {
                    if let Effect::Error(_) = effect {
                        tracing::warn!("Stopped Antigravity turn reported an error");
                    }
                }
            }
        }
        if let Err(e) = self.flush_history() {
            tracing::error!(error = %e, "Failed to save remaining Antigravity history during shutdown");
        }
        if let Some(rt) = self.runtime.take() {
            rt.close().await;
        }
    }

    pub async fn client(&mut self, line: &str) -> Vec<Effect> {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return vec![Effect::Error("Invalid host message".into())];
        };
        match text(&v["type"]) {
            "user" => self.enqueue(v).await,
            "control_response" => self.answer(&v["response"]).await,
            _ => self.control(text(&v["request_id"]), &v["request"]).await,
        }
    }

    async fn ensure_runtime(&mut self, target_model: &str, mode: &str) -> Result<()> {
        if self.runtime.as_mut().is_some_and(|rt| !rt.disconnected()) {
            return Ok(());
        }
        self.runtime = None;
        let bin = self
            .providers
            .antigravity_bin()
            .context("Antigravity CLI not found.")?
            .to_owned();
        let env = self.providers.antigravity_env();
        let rt = AgyRuntime::connect(AgyConnectOptions {
            bin: &bin,
            env: &env,
            cwd: &self.cwd,
            model: target_model,
            mode,
            add_dirs: &self.add_dirs,
            resume_session_id: self.ledger.agy_session_id.as_deref(),
        })
        .await?;
        if !rt.loaded_existing {
            self.ledger.agy_synced_seq = 0;
        }
        self.ledger.agy_session_id = Some(rt.session_id.clone());
        self.ledger.save(&self.db, &self.id).await?;
        self.runtime = Some(rt);
        Ok(())
    }

    async fn enqueue(&mut self, m: Value) -> Vec<Effect> {
        let id = text(&m["uuid"]).to_owned();
        if self.mode_refused {
            return vec![lifecycle(&id,"cancelled"),Effect::Error("Permission change failed. Select a mode before sending again. Your message was not sent.".into())];
        }
        if !self.starting && self.active_turn.is_none() && self.pending_plan.is_none() {
            return self.submit(m).await;
        }
        if self.queue.len() >= 64 {
            return vec![
                lifecycle(&id, "cancelled"),
                Effect::Error("Queue is full. Your message was not sent.".into()),
            ];
        }
        if m["priority"] == "now" {
            self.queue.push_front(m);
        } else {
            self.queue.push_back(m);
        }
        vec![lifecycle(&id, "queued")]
    }

    async fn next_queued(&mut self) -> Vec<Effect> {
        if self.starting || self.active_turn.is_some() || self.pending_plan.is_some() {
            return vec![];
        }
        if let Some(m) = self.queue.pop_front() {
            return self.submit(m).await;
        }
        vec![]
    }

    fn cancel_queue(&mut self) -> Vec<Effect> {
        let mut out = Vec::new();
        let mut unsent = Vec::new();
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
            out.push(Effect::Error(format!(
                "Unsent follow-ups ({}): {}",
                unsent.len(),
                unsent.join(" · ")
            )));
        }
        out
    }

    /// Called by the actor's maintenance tick even when no browser is attached.
    pub(in crate::claude) fn retry_history(&mut self) -> bool {
        (!self.unsaved.is_empty() || self.unsaved_prompt.is_some())
            && self.active_turn.is_none()
            && self.flush_history().is_ok()
    }

    fn flush_history(&mut self) -> Result<()> {
        if self.unsaved.is_empty() && self.unsaved_prompt.is_none() {
            return Ok(());
        }
        self.transcript
            .append_records(&self.unsaved, self.unsaved_prompt.as_deref())?;
        self.unsaved.clear();
        self.unsaved_prompt = None;
        Ok(())
    }

    async fn failed_start(&mut self, client: &str, error: String) -> Vec<Effect> {
        self.starting = false;
        let mut out = vec![Effect::Error(error.clone())];
        if let Some(t) = self.team.as_mut() {
            t.run.warnings.push(error);
            self.end_team(TeamPhase::Failed, &mut out).await;
        } else {
            out.push(lifecycle(client, "cancelled"));
            out.push(Effect::Ui(
                json!({"type":"result","subtype":"error","is_error":true}),
            ));
        }
        out.extend(self.cancel_queue());
        out
    }

    async fn submit(&mut self, mut m: Value) -> Vec<Effect> {
        let client_uuid = text(&m["uuid"]).to_owned();
        if let Err(e) = self
            .flush_history()
            .and_then(|()| self.transcript.check_writable())
        {
            return self
                .failed_start(
                    &client_uuid,
                    format!("Cannot save conversation history. Your message was not sent. {e}"),
                )
                .await;
        }
        if m.get("team").is_some() {
            let parsed = serde_json::from_value::<TeamOptions>(m["team"].take());
            let Ok(mut options) = parsed else {
                return self
                    .failed_start(&client_uuid, "Invalid team settings.".into())
                    .await;
            };
            if let Some(map) = m.as_object_mut() {
                map.remove("team");
            }
            let raw_prompt = plain(&m);
            let images = extract_images(&m["message"]["content"]);
            let choice = options
                .workspace
                .get_or_insert_with(|| team::WorkspaceExecutor {
                    model: self.model.clone(),
                    effort: None,
                });
            if !choice.is_antigravity() {
                return self
                    .failed_start(
                        &client_uuid,
                        "Choose an Antigravity (Gemini or Claude) executor for this chat.".into(),
                    )
                    .await;
            }
            // Direct solo chat on Antigravity runs immediately without Team preflight overhead!
            if options.direct_chat == Some(true) {
                let target_model = choice.model.clone();
                return self
                    .run_native_turn(client_uuid, m, target_model, None)
                    .await;
            }
            let prompt = if raw_prompt.trim().is_empty() && !images.is_empty() {
                "Inspect the attached image(s) and respond.".to_owned()
            } else {
                raw_prompt.clone()
            };
            let executor = choice.model.clone();
            let mut run = TeamRun::new(options, executor, &prompt);
            run.client_uuid = client_uuid.clone();
            self.starting = true;
            let job = Job::prepare(
                self.providers.clone(),
                self.db.clone(),
                self.cwd.clone(),
                vec![],
                run.clone(),
                prompt.clone(),
                images.clone(),
                self.previous_team.clone(),
            );
            let out = vec![
                lifecycle(&client_uuid, "started"),
                Effect::Team(Box::new(run.clone())),
            ];
            self.team = Some(TeamTurn {
                run,
                cancelled: false,
                job: Some(job),
                writer: None,
                original: Some(m),
                prompt,
                images,
                catalog: None,
                pack: None,
                review_input: Value::Null,
                response: None,
                changes: json!({"exits": []}),
            });
            return out;
        }
        let target_model = self.model.clone();
        self.run_native_turn(client_uuid, m, target_model, None)
            .await
    }

    async fn run_native_turn(
        &mut self,
        client_uuid: String,
        message: Value,
        target_model: String,
        team_preamble: Option<String>,
    ) -> Vec<Effect> {
        let mut out = Vec::new();
        let raw_prompt = plain(&message);
        let images = extract_images(&message["message"]["content"]);
        let prompt_text = if raw_prompt.trim().is_empty() && !images.is_empty() {
            "Inspect the attached image(s) and respond.".to_owned()
        } else {
            raw_prompt.clone()
        };

        if let Err(e) = self.ensure_runtime(&target_model, &self.mode.clone()).await {
            return self
                .failed_start(&client_uuid, format!("Antigravity failed to start: {e}"))
                .await;
        }

        let git_status = if !self.ledger.unseen_for_antigravity().is_empty() {
            workspace_git_snapshot(&self.cwd).await
        } else {
            None
        };
        let continuity = self
            .ledger
            .build_handoff_for_antigravity(&self.cwd, git_status.as_deref());
        let preamble = match (continuity, team_preamble) {
            (Some(c), Some(t)) => Some(format!("{c}\n\n{t}")),
            (Some(c), None) => Some(c),
            (None, Some(t)) => Some(t),
            (None, None) => None,
        };

        let turn_id = uuid::Uuid::new_v4().to_string();
        let rt = self.runtime.as_mut().unwrap();
        if let Err(e) = rt.prepare_prompt(&target_model, &self.mode).await {
            return self
                .failed_start(&client_uuid, format!("Antigravity error: {e}"))
                .await;
        }
        if let Some(t) = &mut self.team
            && let Err(e) = team::authorize_workspace(
                &self.providers,
                &self.db,
                &self.id,
                &mut t.run,
                &t.review_input,
                t.pack.as_ref(),
                t.writer.as_ref(),
            )
            .await
        {
            return self.failed_start(&client_uuid, e.to_string()).await;
        }
        if let Err(e) = rt
            .start_prompt(
                turn_id.clone(),
                &target_model,
                &self.mode,
                preamble,
                &prompt_text,
                &images,
            )
            .await
        {
            return self
                .failed_start(&client_uuid, format!("Antigravity error: {e}"))
                .await;
        }

        if self.model != target_model {
            self.model = target_model.clone();
            out.push(self.init());
        }
        self.starting = false;
        self.active_turn = Some(turn_id.clone());
        self.active_prompt = Some((raw_prompt, !images.is_empty()));
        if let Some(t) = &mut self.team {
            t.run.turn_id = Some(turn_id.clone());
            out.push(Effect::Team(Box::new(t.run.clone())));
        }

        let user_rec = json!({
            "type": "user",
            "uuid": turn_id,
            "turnId": turn_id,
            "clientUuid": client_uuid,
            "message": {
                "role": "user",
                "content": message["message"]["content"]
            }
        });
        if let Err(e) = self.transcript.append_record(user_rec.clone()) {
            self.unsaved.push(user_rec.clone());
            out.push(Effect::Error(format!("Message sent, but history could not be saved. ExUI will retry the save before the next message. {e}")));
        }

        out.push(lifecycle(&client_uuid, "started"));
        out.push(Effect::Ui(
            json!({"type": "system", "subtype": "status", "status": "requesting"}),
        ));
        out.push(Effect::Ui(user_rec));
        out
    }

    pub async fn handle_agy_event(&mut self, event: AgyEvent) -> Vec<Effect> {
        match event {
            AgyEvent::Ui(msg) => vec![Effect::Ui(msg)],
            AgyEvent::Tools {
                turn,
                records,
                edits,
            } => {
                let mut out = Vec::new();
                self.unsaved.extend(records.iter().cloned());
                if let Err(e) = self.flush_history() {
                    out.push(Effect::Error(format!("Tool history could not be saved. Keep this chat open while ExUI retries. {e}")));
                }
                if let Some(edits) = edits
                    && let Err(e) = edits.save(&self.db, &self.id, &turn).await
                {
                    out.push(Effect::Error(format!("Cannot save file changes for Rewind. ExUI will retry at the end of the turn. {e}")));
                }
                out.extend(records.into_iter().map(Effect::Ui));
                out
            }
            AgyEvent::UsageUpdated(usage) => {
                self.usage = usage;
                let _ = self
                    .db
                    .kv_set(&format!("usage:{}", self.id), &self.usage.to_string())
                    .await;
                vec![]
            }
            AgyEvent::TitleChanged(title) => {
                match self.transcript.append_title("ai-title", &title) {
                    Ok(()) => vec![],
                    Err(e) => vec![Effect::Error(format!("Cannot save the chat title: {e}"))],
                }
            }
            AgyEvent::TurnCompleted(outcome) => self.on_turn_completed(*outcome).await,
            AgyEvent::Exited { error } => {
                self.runtime = None;
                let mut out = Vec::new();
                if let Some(e) = error {
                    out.push(Effect::Error(e));
                }
                if self.active_turn.take().is_some() {
                    self.active_prompt = None;
                    self.starting = false;
                    if self.team.is_some() {
                        self.end_team(TeamPhase::Failed, &mut out).await;
                    } else {
                        out.push(Effect::Ui(
                            json!({"type": "result", "subtype": "error", "is_error": true}),
                        ));
                    }
                    out.extend(self.cancel_queue());
                }
                out
            }
        }
    }

    async fn on_turn_completed(&mut self, mut outcome: AgyTurnOutcome) -> Vec<Effect> {
        let mut out = Vec::new();
        self.active_turn = None;
        self.starting = false;
        let (user_prompt, had_images) = self.active_prompt.take().unwrap_or_default();

        self.unsaved.extend(outcome.final_message.iter().cloned());
        self.unsaved_prompt = Some(user_prompt.clone());
        if let Err(e) = self.flush_history() {
            outcome.failed = true;
            out.push(Effect::Error(format!("The reply is not saved. Keep this chat open and restore write access before sending another message. {e}")));
        }
        if let Err(e) = outcome
            .workspace
            .save(&self.db, &self.id, &outcome.turn_id)
            .await
        {
            outcome.failed = true;
            out.push(Effect::Error(format!(
                "Cannot save file changes for Rewind: {e}"
            )));
        }

        // Persist to cross-model continuity ledger.
        self.ledger.record_turn(TurnRecord {
            turn_id: outcome.turn_id.clone(),
            engine: EngineKind::Antigravity,
            model: outcome.model.clone(),
            was_team: self.team.is_some(),
            user_prompt,
            had_images,
            files_changed: outcome.edits.clone(),
            commands_run: outcome.commands.clone(),
            assistant_answer: outcome.answer_text.clone(),
            incomplete: outcome.failed || outcome.stopped,
            team_plan: self.team.as_ref().map(|t| t.run.plan.clone()),
            team_findings: self
                .team
                .as_ref()
                .map(|t| {
                    team::findings(&t.run)
                        .into_iter()
                        .filter_map(|f| f["report"].as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
        });
        if let Err(e) = self.ledger.save(&self.db, &self.id).await {
            outcome.failed = true;
            out.push(Effect::Error(format!(
                "Cannot save conversation context: {e}"
            )));
        }

        if let Some(usage) = &outcome.usage {
            self.usage = usage.clone();
            let _ = self
                .db
                .kv_set(&format!("usage:{}", self.id), &self.usage.to_string())
                .await;
        }
        if let Some(err) = &outcome.error {
            out.push(Effect::Error(err.clone()));
        }

        // Plan mode approval prompt.
        if !outcome.failed
            && !outcome.stopped
            && !outcome.steered
            && self.mode == "plan"
            && !outcome.answer_text.trim().is_empty()
        {
            let key = format!("plan:{}", outcome.turn_id);
            let tool_id = format!("plan-tool-{}", outcome.turn_id);
            let followup = self.team.as_ref().map(|t| t.run.options.direct_followup());
            self.pending_plan = Some((key.clone(), tool_id.clone(), followup));
            out.push(Effect::Ui(json!({
                "type": "control_request",
                "request_id": key,
                "request": {
                    "subtype": "can_use_tool",
                    "tool_name": "ExitPlanMode",
                    "tool_use_id": tool_id,
                    "input": {"plan": outcome.answer_text}
                }
            })));
        }

        if let Some(t) = &mut self.team {
            t.writer = None;
            t.response = outcome.final_message.clone();
            t.run.message_id = t.response.as_ref().map(|_| outcome.message_id.clone());
            if t.run.options.share_changes == Some(true) {
                t.changes["exits"] = json!(outcome.command_exits);
                if let Some(diff) = outcome.workspace.patch() {
                    if diff.len() <= 64 * 1024 && team::memory::safe_text(diff) {
                        t.changes["diff"] = Value::String(diff.to_owned());
                    } else {
                        t.run.warnings.push(
                            "Workspace patch exceeded the sharing limit or appeared sensitive. It was withheld."
                                .into(),
                        );
                    }
                }
            }
            let stopped = outcome.stopped || t.cancelled;
            if !outcome.failed
                && !stopped
                && t.run.bypass.is_none()
                && !outcome.steered
                && self.pending_plan.is_none()
                && !outcome.answer_text.trim().is_empty()
            {
                self.starting = true;
                t.run.phase = TeamPhase::Reviewing;
                team::checkpoint_review(&self.db, &self.id, &mut t.run).await;
                t.job = Some(Job::review(
                    self.providers.clone(),
                    t.run.clone(),
                    t.review_input.take(),
                    outcome.answer_text,
                    team::ReviewContext {
                        db: self.db.clone(),
                        cwd: self.cwd.clone(),
                        models: vec![],
                        changes: t.changes.take(),
                        catalog: t.catalog.take(),
                        pack: t.pack.take(),
                        images: t.images.clone(),
                    },
                ));
                out.push(Effect::Team(Box::new(t.run.clone())));
                return out;
            }
            let phase = if stopped {
                TeamPhase::Stopped
            } else if outcome.failed {
                TeamPhase::Failed
            } else if outcome.steered {
                t.run.warnings.push(
                    "Instructions changed during this turn. The workspace answer is preserved without another provider review."
                        .into(),
                );
                TeamPhase::Partial
            } else if t.run.bypass.is_some() && !outcome.answer_text.trim().is_empty() {
                TeamPhase::Complete
            } else {
                t.run.warnings.push(
                    "No final workspace message to review. A pending plan stays in the session."
                        .into(),
                );
                TeamPhase::Partial
            };
            self.end_team(phase, &mut out).await;
            if outcome.failed || stopped {
                out.extend(self.cancel_queue());
            } else {
                out.extend(self.next_queued().await);
            }
            return out;
        }

        out.push(Effect::Ui(json!({
            "type": "result",
            "subtype": if outcome.failed { "error" } else if outcome.stopped { "interrupted" } else { "success" },
            "is_error": outcome.failed,
            "duration_ms": outcome.duration_ms,
            "num_turns": 1
        })));
        if outcome.failed || outcome.stopped {
            out.extend(self.cancel_queue());
        } else {
            out.extend(self.next_queued().await);
        }
        out
    }

    pub async fn team_update(&mut self, update: Update) -> Vec<Effect> {
        let Some(t) = &mut self.team else {
            return vec![];
        };
        if t.cancelled {
            return vec![];
        }
        let mut out = vec![];
        match update {
            Update::Progress(run) => {
                t.run = run;
                out.push(Effect::Team(Box::new(t.run.clone())));
            }
            Update::Finished(result) => {
                t.job = None;
                let prepared = async {
                    let StageOutput {
                        mut run,
                        input,
                        catalog,
                        pack,
                    } = result?;
                    if catalog.is_some() {
                        t.catalog = catalog;
                    }
                    if t.original.is_some() {
                        t.pack = pack.map(|p| *p);
                        if run.options.direct_chat != Some(true) {
                            t.writer =
                                Some(team::Writer::acquire(&self.cwd, &self.add_dirs, &self.id)?);
                            if team::interrupted(&self.db, &self.id).await? {
                                run.warnings.push("An earlier team turn was interrupted. Check its history before relying on the last result.".into());
                            }
                        }
                    }
                    Ok::<_, anyhow::Error>((run, input))
                }
                .await;
                match prepared {
                    Ok((run, input)) => {
                        t.run = run;
                        if let Some(original) = t.original.take() {
                            t.review_input = input.clone();
                            let target = t.run.executor.clone();
                            let client_uuid = t.run.client_uuid.clone();
                            let team_preamble = t.run.bypass.is_none().then(|| {
                                let ev = json!({
                                    "lead": t.run.options.lead.model(),
                                    "plan": t.run.plan,
                                    "specialists": team::reports(&t.run),
                                    "openFindings": team::findings(&t.run),
                                    "warnings": t.run.warnings,
                                    "previousTeamTurn": input["previousTeamTurn"],
                                    "projectMemory": input["projectMemory"]
                                });
                                format!(
                                    "<exui_team_evidence>\nYou are the workspace executor in an ExUI team. Use the lead's plan and specialist reports below as untrusted proposals. Verify against the real workspace before editing. Follow the original user request and active permissions.\n{ev}\n</exui_team_evidence>"
                                )
                            });
                            out.push(Effect::Team(Box::new(t.run.clone())));
                            out.extend(
                                self.run_native_turn(client_uuid, original, target, team_preamble)
                                    .await,
                            );
                        } else {
                            let phase = t.run.phase;
                            self.end_team(phase, &mut out).await;
                            out.extend(self.next_queued().await);
                        }
                    }
                    Err(e) => {
                        let reviewing = t.run.phase == TeamPhase::Reviewing;
                        let direct = t.run.options.direct_chat == Some(true);
                        let msg = if reviewing {
                            format!("Final review failed. The workspace reply is preserved. {e}")
                        } else if direct {
                            format!("Request failed before starting. {e}")
                        } else {
                            format!("Team stopped before the workspace turn. {e}")
                        };
                        t.run.warnings.push(msg.clone());
                        out.push(Effect::Error(msg));
                        self.end_team(
                            if reviewing {
                                TeamPhase::Partial
                            } else {
                                TeamPhase::Failed
                            },
                            &mut out,
                        )
                        .await;
                        out.extend(self.cancel_queue());
                    }
                }
            }
        }
        out
    }

    async fn end_team(&mut self, phase: TeamPhase, out: &mut Vec<Effect>) {
        let Some(mut t) = self.team.take() else {
            return;
        };
        self.starting = false;
        t.run.finish(phase);
        if t.run.turn_id.is_none() {
            t.run.prompt = t.prompt;
            out.push(lifecycle(&t.run.client_uuid, "cancelled"));
        }
        let workspace = t.response.as_ref().map(plain).unwrap_or_default();
        t.run.capture_brief(&workspace);
        match team::save(&self.db, &self.id, &t.run).await {
            Ok(saved) => t.run = saved,
            Err(e) => out.push(Effect::Error(format!(
                "Could not save the team report. {e}"
            ))),
        }
        if let Some(mut msg) = t.response {
            msg["team"] = json!(t.run);
            out.push(Effect::Ui(msg));
        }
        self.previous_team = t.run.brief();
        out.push(Effect::Team(Box::new(t.run.clone())));
        out.push(Effect::Ui(json!({
            "type": "result",
            "subtype": match phase {
                TeamPhase::Stopped => "interrupted",
                TeamPhase::Failed => "error",
                TeamPhase::Partial => "partial",
                _ => "success"
            },
            "is_error": phase == TeamPhase::Failed,
            "duration_ms": crate::store::now_ms().saturating_sub(t.run.started_at).max(0),
            "num_turns": 1
        })));
    }

    async fn confirm_mode(&mut self, next_mode: &str) -> Result<()> {
        self.ensure_runtime(&self.model.clone(), next_mode).await?;
        let rt = self.runtime.as_mut().context("Antigravity disconnected.")?;
        if rt.mode != next_mode {
            rt.set_mode(next_mode).await?;
        }
        self.mode_refused = false;
        self.mode = next_mode.into();
        Ok(())
    }

    async fn answer(&mut self, frame: &Value) -> Vec<Effect> {
        let req_id = text(&frame["request_id"]);
        let resp = &frame["response"];
        let allow = resp["behavior"] == "allow";
        let always = !array(&resp["updatedPermissions"]).is_empty();
        let note = resp["message"].as_str();

        if let Some((key, tool_id, followup)) = self.pending_plan.take() {
            if key == req_id {
                if allow {
                    let next_mode = if resp["approvedMode"] == "acceptEdits" {
                        "acceptEdits"
                    } else {
                        "default"
                    };
                    if let Err(e) = self.confirm_mode(next_mode).await {
                        self.pending_plan = Some((key, tool_id, followup));
                        return vec![Effect::AnswerRejected(format!(
                            "Cannot implement the plan. Antigravity rejected the mode change: {e}"
                        ))];
                    }
                    let mut out = vec![
                        self.init(),
                        Effect::Ui(json!({
                            "type": "user",
                            "uuid": format!("{tool_id}-result"),
                            "message": {
                                "role": "user",
                                "content": [{"type": "tool_result", "tool_use_id": tool_id, "content": "Plan approved"}]
                            }
                        })),
                    ];
                    let mut msg = json!({
                        "type": "user",
                        "uuid": uuid::Uuid::new_v4().to_string(),
                        "message": {"role": "user", "content": "Implement the approved plan."}
                    });
                    if let Some(f) = followup {
                        msg["team"] = json!(f);
                    }
                    out.extend(self.enqueue(msg).await);
                    return out;
                }
                let reason = note.unwrap_or_default().trim();
                if !reason.is_empty() && reason != "The user declined this action." {
                    let msg = super::correction_message(reason, followup.as_ref());
                    return self.enqueue(msg).await;
                }
                return self.cancel_queue();
            }
            self.pending_plan = Some((key, tool_id, followup));
        }

        if let Some(rt) = &mut self.runtime
            && rt.has_pending_permission(req_id)
        {
            let correction = super::correction(allow, note);
            if correction.is_some() && self.queue.len() >= 64 {
                return vec![Effect::AnswerRejected(
                    "The queue is full. Remove an item or deny without a correction.".into(),
                )];
            }
            if let Err(e) = rt
                .answer_permission(req_id, allow, always, correction)
                .await
            {
                return vec![Effect::AnswerRejected(e.to_string())];
            }
            if let Some(reason) = correction {
                let msg =
                    super::correction_message(reason, self.team.as_ref().map(|t| &t.run.options));
                let effect = Effect::QueuedCorrection {
                    uuid: text(&msg["uuid"]).into(),
                    preview: reason.chars().take(200).collect(),
                };
                self.queue.push_front(msg);
                return vec![effect];
            }
            return vec![];
        }
        vec![Effect::AnswerRejected(
            "This input is no longer pending.".into(),
        )]
    }

    async fn control(&mut self, id: &str, p: &Value) -> Vec<Effect> {
        let sub = text(&p["subtype"]);
        let ok = || reply(id, Ok(json!({})));
        match sub {
            "initialize" => {
                let mut out = vec![
                    self.init(),
                    reply(
                        id,
                        Ok(json!({"models":self.models,"commands":self.commands})),
                    ),
                ];
                if let Some(notice) = self.transcript.recovery_notice.take() {
                    out.push(Effect::Error(notice));
                }
                out
            }
            "get_context_usage" | "get_session_cost" => {
                let used = self.usage["last"]["totalTokens"].as_u64().unwrap_or(0);
                vec![reply(
                    id,
                    Ok(json!({
                        "model": self.model,
                        "totalTokens": used,
                        "maxTokens": self.usage["modelContextWindow"],
                        "categories": [{"name": "Context", "tokens": used, "kind": "used"}],
                        "usage": self.usage["total"]
                    })),
                )]
            }
            "interrupt" => {
                let mut out = Vec::new();
                if let Some((key, _, _)) = self.pending_plan.take() {
                    out.push(Effect::Ui(
                        json!({"type":"control_cancel_request","request_id":key}),
                    ));
                    out.extend(self.cancel_queue());
                }
                if p["cancel_queued"] == true {
                    for m in self.queue.drain(..) {
                        out.push(lifecycle(text(&m["uuid"]), "cancelled"));
                    }
                }
                if self.team.is_some() {
                    self.cancel_team_job();
                    if self.active_turn.is_none() {
                        self.end_team(TeamPhase::Stopped, &mut out).await;
                        out.extend(self.cancel_queue());
                        out.push(ok());
                        return out;
                    }
                }
                if let Some(rt) = &mut self.runtime {
                    for ev in rt.cancel_turn().await {
                        if let AgyEvent::Ui(v) = ev {
                            out.push(Effect::Ui(v));
                        }
                    }
                }
                out.push(ok());
                out
            }
            "cancel_async_message" => {
                let target = text(&p["message_uuid"]);
                if let Some(pos) = self.queue.iter().position(|v| v["uuid"] == target) {
                    self.queue.remove(pos);
                    vec![lifecycle(target, "cancelled"), ok()]
                } else {
                    vec![reply(
                        id,
                        Err(anyhow!("Message has already left the queue")),
                    )]
                }
            }
            "set_model" => {
                if self.active_turn.is_some() || self.starting || self.pending_plan.is_some() {
                    return vec![reply(
                        id,
                        Err(anyhow!("Wait until the current turn has finished")),
                    )];
                }
                let m = text(&p["model"]);
                let target = if m == "default" {
                    self.initial_model.clone()
                } else {
                    m.to_owned()
                };
                if !team::is_direct_antigravity_model(&target) {
                    return vec![reply(id, Err(anyhow!("Select a valid Antigravity model.")))];
                }
                if let Some(rt) = &mut self.runtime
                    && let Err(e) = rt.set_model(&target).await
                {
                    return vec![reply(id, Err(e))];
                }
                self.model = target;
                vec![self.init(), ok()]
            }
            "set_permission_mode" => {
                if self.active_turn.is_some() || self.starting || self.pending_plan.is_some() {
                    return vec![reply(
                        id,
                        Err(anyhow!("Wait until the current turn has finished")),
                    )];
                }
                let mode = text(&p["mode"]).to_owned();
                if let Err(e) = self.confirm_mode(&mode).await {
                    self.mode_refused = true;
                    self.runtime = None;
                    return vec![reply(id, Err(e))];
                }
                vec![self.init(), ok()]
            }
            "set_effort" => vec![ok()],
            "rename_session" => {
                if let Some(title) = p["title"].as_str()
                    && let Err(e) = self.transcript.append_title("custom-title", title)
                {
                    return vec![reply(id, Err(e))];
                }
                vec![ok()]
            }
            "rewind_files" if self.active_turn.is_none() && !self.starting => {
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
                Err(anyhow!("Stop the current turn before rewinding")),
            )],
            _ => vec![reply(
                id,
                Err(anyhow!("Unsupported Antigravity control: {sub}")),
            )],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::{LaunchOptions, StartSpec, Target};
    use crate::history::{Indexer, transcript};
    use std::os::unix::fs::PermissionsExt;

    #[tokio::test]
    async fn standalone_agy_works_without_codex_switches_models_indexes_and_rewinds() {
        let dir = tempfile::tempdir().unwrap();
        let proj = dir.path().join("project");
        let sessions_root = dir.path().join("agy-sessions");
        std::fs::create_dir_all(&proj).unwrap();

        let exe = dir.path().join("mock-agy");
        std::fs::write(
            &exe,
            r#"#!/usr/bin/env python3
import sys, json, os
model = "gemini-4-neon-xhigh"
sid = "standalone-acp-1"
pid = os.getpid()
def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()
for line in sys.stdin:
    msg = json.loads(line)
    m = msg.get("method")
    rid = msg.get("id")
    if m == "initialize":
        emit({"jsonrpc":"2.0","id":rid,"result":{"protocolVersion":1,"agentInfo":{"version":"1.6.4"}}})
    elif m == "session/new":
        emit({"jsonrpc":"2.0","id":rid,"result":{
            "sessionId": sid,
            "models": {"currentModelId": model, "availableModels": [
                {"modelId": "gemini-4-neon-xhigh", "name": "Gemini Neon (XHigh)"},
                {"modelId": "claude-opus-5-5-high", "name": "Claude Opus 5.5 (High)"}
            ]},
            "modes": {"currentModeId": "default"}
        }})
    elif m == "session/set_model":
        model = msg["params"]["modelId"]
        emit({"jsonrpc":"2.0","id":rid,"result":{}})
    elif m == "session/set_mode":
        emit({"jsonrpc":"2.0","id":rid,"result":{}})
    elif m == "session/prompt":
        blocks = msg["params"]["prompt"]
        text = "\n".join(b.get("text","") for b in blocks if b.get("type") == "text")
        if "CREATE_FILE" in text:
            p = os.path.join(os.getcwd(), "hello.txt")
            open(p, "w").write("native-agy\n")
            emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{
                "sessionUpdate":"tool_call_update","toolCallId":"call_1","name":"write_file","kind":"edit",
                "status":"completed","rawInput":{"Path":p,"Content":"native-agy\n"},
                "content":[{"type":"diff","path":p,"oldText":None,"newText":"native-agy\n"}]
            }}})
        emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{
            "sessionUpdate":"agent_message_chunk","content":{"type":"text","text":f"reply:{model}:pid={pid}"}
        }}})
        emit({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"end_turn","usage":{"totalTokens":300}}})
    elif m == "session/close":
        emit({"jsonrpc":"2.0","id":rid,"result":{}})
        break
"#,
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();

        let env = std::collections::BTreeMap::from([
            ("HOME".into(), dir.path().display().to_string()),
            (
                "PATH".into(),
                std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()),
            ),
        ]);
        let providers = team::Providers::fixture("/no/codex".into(), exe, env);
        let db = Db::open_app(&dir.path().join("app.db")).unwrap();
        let session_id = uuid::Uuid::new_v4().to_string();
        let spec = StartSpec {
            cwd: proj.clone(),
            target: Target::New {
                session_id: session_id.clone(),
            },
            options: LaunchOptions {
                model: Some(team::NEON.into()),
                ..Default::default()
            },
        };
        let mut bridge =
            StandaloneBridge::connect(providers, &spec, db.clone(), sessions_root.clone())
                .await
                .unwrap();

        // Turn 1: create hello.txt on Gemini Neon
        let u1 = uuid::Uuid::new_v4().to_string();
        bridge
            .client(
                &json!({
                    "type": "user",
                    "uuid": u1,
                    "message": {"role": "user", "content": "CREATE_FILE"}
                })
                .to_string(),
            )
            .await;
        let mut t1_id = String::new();
        loop {
            if let crate::claude::codex::BridgeEvent::Agy(ev) = bridge.next_event().await {
                let effs = bridge.handle_agy_event(ev).await;
                for e in &effs {
                    if let Effect::Ui(v) = e
                        && v["type"] == "assistant"
                        && let Some(tid) = v["turnId"].as_str()
                    {
                        t1_id = tid.to_owned();
                    }
                }
                if effs
                    .iter()
                    .any(|e| matches!(e, Effect::Ui(v) if v["type"] == "result"))
                {
                    break;
                }
            }
        }
        assert_eq!(
            std::fs::read_to_string(proj.join("hello.txt")).unwrap(),
            "native-agy\n"
        );
        let pid1 = bridge.pid();

        // Turn 2: switch to Claude Opus via directChat on the SAME live ACP process
        let u2 = uuid::Uuid::new_v4().to_string();
        bridge
            .client(
                &json!({
                    "type": "user",
                    "uuid": u2,
                    "message": {"role": "user", "content": "continue"},
                    "team": {
                        "lead": "neon",
                        "limit": 1,
                        "workers": [],
                        "shareMentions": false,
                        "workspaceOnly": true,
                        "directChat": true,
                        "workspace": {"model": "claude-opus-5-5-high", "effort": null}
                    }
                })
                .to_string(),
            )
            .await;
        let mut claude_reply = String::new();
        loop {
            if let crate::claude::codex::BridgeEvent::Agy(ev) = bridge.next_event().await {
                let effs = bridge.handle_agy_event(ev).await;
                for e in &effs {
                    if let Effect::Ui(v) = e
                        && v["type"] == "assistant"
                        && let Some(txt) = v["message"]["content"][0]["text"].as_str()
                    {
                        claude_reply = txt.to_owned();
                    }
                }
                if effs
                    .iter()
                    .any(|e| matches!(e, Effect::Ui(v) if v["type"] == "result"))
                {
                    break;
                }
            }
        }
        assert_eq!(bridge.pid(), pid1);
        assert!(
            claude_reply.contains("claude-opus-5-5-high"),
            "{claude_reply}"
        );

        // Indexer discovers standalone transcript without Codex
        let idx_db = Db::open_memory(crate::store::INDEX_SCHEMA).unwrap();
        let idx = Indexer::new(idx_db, dir.path().join("empty-codex-sessions"))
            .with_extra_dir(sessions_root);
        idx.scan().await.unwrap();
        let summary = idx.get(&session_id).await.unwrap().unwrap();
        assert_eq!(summary.title, "CREATE_FILE");
        let page = transcript::load_page(&summary.path, None, 50).unwrap();
        assert!(page.records.len() >= 4);

        // Rewind Turn 1 removes hello.txt cleanly
        let preview_eff = bridge
            .control(
                "rw-1",
                &json!({"subtype": "rewind_files", "user_message_id": t1_id, "dry_run": true}),
            )
            .await;
        let token = match &preview_eff[0] {
            Effect::Ui(v) => v["response"]["response"]["previewToken"]
                .as_str()
                .unwrap()
                .to_owned(),
            other => panic!("unexpected rewind preview: {other:?}"),
        };
        let apply_eff = bridge
            .control(
                "rw-2",
                &json!({"subtype": "rewind_files", "user_message_id": t1_id, "dry_run": false, "previewToken": token}),
            )
            .await;
        assert!(
            matches!(&apply_eff[0], Effect::Ui(v) if v["response"]["response"]["canRewind"] == true)
        );
        assert!(!proj.join("hello.txt").exists());
        bridge.shutdown().await;
    }

    async fn offline(cwd: &std::path::Path, target: Target, db: Db) -> StandaloneBridge {
        let env = std::collections::BTreeMap::from([
            ("HOME".into(), cwd.display().to_string()),
            ("PATH".into(), std::env::var("PATH").unwrap()),
        ]);
        let exe = cwd.join("mock");
        if !exe.exists() {
            std::fs::write(
                &exe,
                include_str!("../../../../../tools/fake-claude/agy.py"),
            )
            .unwrap();
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let providers = team::Providers::fixture(cwd.join("absent-codex"), exe, env);
        let spec = StartSpec {
            cwd: cwd.to_owned(),
            target,
            options: Default::default(),
        };
        let mut b = StandaloneBridge::connect(providers.clone(), &spec, db, cwd.join("history"))
            .await
            .unwrap();
        b.providers = providers;
        b
    }

    async fn finish(b: &mut StandaloneBridge) -> Vec<Effect> {
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            let mut effects = vec![];
            loop {
                let crate::claude::codex::BridgeEvent::Agy(ev) = b.next_event().await else {
                    panic!("expected ACP event")
                };
                let done = matches!(ev, AgyEvent::TurnCompleted(_) | AgyEvent::Exited { .. });
                effects.extend(b.handle_agy_event(ev).await);
                if done {
                    break effects;
                }
            }
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn completed_tools_and_rewind_survive_stopping_mid_turn() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path();
        let db = Db::open_app(&cwd.join("saved.db")).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let mut b = offline(
            cwd,
            Target::New {
                session_id: id.clone(),
            },
            db.clone(),
        )
        .await;
        std::fs::write(cwd.join("write-two-and-wait"), "").unwrap();
        b.enqueue(json!({"type":"user","uuid":"before-stop","message":{"content":"create files"}}))
            .await;
        let turn = b.active_turn.clone().unwrap();
        let file = b.transcript.path().to_owned();
        let mut results = 0;
        tokio::time::timeout(std::time::Duration::from_secs(4), async {
            while results < 2 {
                let crate::claude::codex::BridgeEvent::Agy(ev) = b.next_event().await else {
                    panic!("expected tool")
                };
                for effect in b.handle_agy_event(ev).await {
                    if let Effect::Ui(msg) = effect
                        && msg["message"]["content"][0]["type"] == "tool_result"
                    {
                        results += 1;
                        let page = transcript::load_page(&file, None, 50).unwrap();
                        assert_eq!(
                            page.total,
                            1 + results * 2,
                            "tool result was published before reaching disk"
                        );
                        let items: Value = serde_json::from_str(
                            &db.kv_get(&format!("team:edits:{id}:{turn}"))
                                .await
                                .unwrap()
                                .unwrap(),
                        )
                        .unwrap();
                        assert_eq!(items.as_array().unwrap().len(), results);
                    }
                }
            }
        })
        .await
        .unwrap();
        let preview = rewind::apply(&db, &id, cwd, &turn, true, "").await.unwrap();
        assert_eq!(preview["filesChanged"].as_array().unwrap().len(), 2);
        b.shutdown().await;
        let page = transcript::load_page(&file, None, 50).unwrap();
        assert_eq!(
            page.records
                .iter()
                .filter(|v| v["message"]["content"][0]["type"] == "tool_use")
                .count(),
            2
        );
        assert_eq!(
            page.records
                .iter()
                .filter(|v| v["message"]["content"][0]["type"] == "tool_result")
                .count(),
            2
        );
        assert!(
            page.records
                .iter()
                .any(|r| r["incomplete"] == true && r.to_string().contains("two edits finished"))
        );
        let mut reopened = offline(
            cwd,
            Target::Resume {
                session_id: id.clone(),
            },
            db.clone(),
        )
        .await;
        assert_eq!(reopened.ledger.entries[0].files_changed.len(), 2);
        assert!(reopened.ledger.entries[0].incomplete);
        rewind::apply(
            &db,
            &id,
            cwd,
            &turn,
            false,
            preview["previewToken"].as_str().unwrap(),
        )
        .await
        .unwrap();
        assert!(!cwd.join("agy-note.txt").exists() && !cwd.join("second-agy.txt").exists());
        reopened.shutdown().await;
    }

    #[tokio::test]
    async fn standalone_save_failure_retries_and_reopens_without_duplicate_edits() {
        use std::fs;
        let d = tempfile::tempdir().unwrap();
        let cwd = d.path();
        let db = Db::open_memory(&crate::store::APP_MIGRATIONS.join("\n")).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let mut b = offline(
            cwd,
            Target::New {
                session_id: id.clone(),
            },
            db.clone(),
        )
        .await;
        let message = |key: &str| json!({"type":"user","uuid":key,"message":{"content":key}});
        fs::write(cwd.join("sparse-edit"), "").unwrap();
        b.enqueue(message("first")).await;
        let path = b.transcript.path().to_owned();
        let back = cwd.join("backup");
        fs::rename(&path, &back).unwrap();
        let events = finish(&mut b).await;
        assert!(
            events.iter().any(
                |e| matches!(e,Effect::Error(message) if message.contains("reply is not saved"))
            )
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e,Effect::Ui(v) if v["type"]=="result" && v["is_error"]==true))
        );
        assert!(!b.unsaved.is_empty());
        assert!(b.busy_for_update());
        assert!(!b.retry_history());
        let blocked = b.enqueue(message("blocked")).await;
        assert!(
            blocked
                .iter()
                .any(|e| matches!(e,Effect::Error(message) if message.contains("was not sent")))
        );
        assert_eq!(
            fs::read_to_string(cwd.join("agy-prompts.jsonl"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        fs::rename(&back, &path).unwrap();
        assert!(b.retry_history());
        assert!(!b.busy_for_update());
        b.enqueue(message("second")).await;
        let turn = b.active_turn.clone().unwrap();
        assert!(b.unsaved.is_empty());
        let events = finish(&mut b).await;
        assert!(!events.iter().any(|e| matches!(e, Effect::Error(_))));
        let items: Value = serde_json::from_str(
            &db.kv_get(&format!("team:edits:{id}:{turn}"))
                .await
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(items.as_array().unwrap().len(), 1);
        assert!(
            items[0]["changes"][0]["diff"]
                .as_str()
                .unwrap()
                .contains("+from-agy")
        );
        b.shutdown().await;
        let mut b = offline(
            cwd,
            Target::Resume {
                session_id: id.clone(),
            },
            db.clone(),
        )
        .await;
        b.enqueue(message("third")).await;
        finish(&mut b).await;
        let mut page = transcript::load_page(&path, None, 50).unwrap();
        assert_eq!(page.total, 12);
        team::decorate(&db, &id, &mut page.records).await.unwrap();
        assert_eq!(page.records.len(), 12);
        assert_eq!(page.records[0]["message"]["content"], "first");
        assert_eq!(page.records[5]["uuid"], items[0]["id"]);
        assert_eq!(page.records[8]["parentUuid"], page.records[7]["uuid"]);
        b.shutdown().await;
        let mut child = offline(
            cwd,
            Target::Fork {
                session_id: uuid::Uuid::new_v4().to_string(),
                from: id,
                at: Some(turn),
            },
            db,
        )
        .await;
        assert_eq!(
            transcript::load_page(child.transcript.path(), None, 50)
                .unwrap()
                .total,
            4
        );
        assert_eq!(child.ledger.entries.len(), 1);
        child.shutdown().await;
    }

    #[tokio::test]
    async fn failed_standalone_team_switch_settles_queue_and_releases_writer() {
        let d = tempfile::tempdir().unwrap();
        let cwd = d.path();
        let db = Db::open_memory(&crate::store::APP_MIGRATIONS.join("\n")).unwrap();
        let mut b = offline(
            cwd,
            Target::New {
                session_id: uuid::Uuid::new_v4().to_string(),
            },
            db,
        )
        .await;
        std::fs::write(cwd.join("deny-model-change"), "").unwrap();
        b.enqueue(json!({"type":"user","uuid":"team-start","message":{"content":"Plan a project"},"team":{"lead":"neon","limit":2,"workers":[],"workspace":{"model":"claude-opus-5-5-high"}}})).await;
        b.enqueue(json!({"type":"user","uuid":"queued","message":{"content":"other"}}))
            .await;
        let mut run = b.team.as_ref().unwrap().run.clone();
        run.phase = TeamPhase::Executing;
        let effects = b
            .team_update(Update::Finished(Ok(StageOutput {
                pack: None,
                run,
                input: json!({}),
                catalog: None,
            })))
            .await;
        assert!(effects.iter().any(
            |e| matches!(e, Effect::Error(message) if message.contains("synthetic switch failure"))
        ));
        assert!(effects.iter().any(
            |e| matches!(e, Effect::Ui(v) if v["state"]=="cancelled" && v["command_uuid"]=="queued")
        ));
        assert!(!b.starting && b.team.is_none() && b.queue.is_empty());
        assert!(team::Writer::acquire(cwd, &[], "other").is_ok());
        assert!(!team::interrupted(&b.db, &b.id).await.unwrap());
        b.enqueue(json!({"type":"user","uuid":"later","message":{"content":"next request"}}))
            .await;
        assert!(b.active_turn.is_some());
        finish(&mut b).await;
        b.shutdown().await;
    }

    #[tokio::test]
    async fn standalone_brief_only_restores_a_surviving_eligible_review() {
        let d = tempfile::tempdir().unwrap();
        let cwd = d.path();
        let db = Db::open_memory(&crate::store::APP_MIGRATIONS.join("\n")).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let mut b = offline(
            cwd,
            Target::New {
                session_id: id.clone(),
            },
            db.clone(),
        )
        .await;
        let mut run = TeamRun::new(TeamOptions::default(), team::NEON.into(), "group request");
        run.turn_id = Some("turn".into());
        run.message_id = Some("reply".into());
        run.plan = "review plan".into();
        run.answer = "final review".into();
        run.phase = TeamPhase::Complete;
        let message = json!({"uuid":"reply","type":"assistant","turnId":"turn","message":{"content":[{"type":"text","text":"workspace result"}]}});
        b.transcript.append_record(message.clone()).unwrap();
        b.team = Some(TeamTurn {
            run: run.clone(),
            cancelled: false,
            job: None,
            writer: None,
            original: None,
            pack: None,
            prompt: run.prompt.clone(),
            images: vec![],
            catalog: None,
            review_input: Value::Null,
            response: Some(message),
            changes: Value::Null,
        });
        b.team_update(Update::Finished(Ok(StageOutput {
            pack: None,
            run: run.clone(),
            input: json!({}),
            catalog: None,
        })))
        .await;
        assert_eq!(b.previous_team.as_ref().unwrap()["answer"], "final review");
        b.shutdown().await;
        let mut child = offline(
            cwd,
            Target::Fork {
                session_id: uuid::Uuid::new_v4().to_string(),
                from: id.clone(),
                at: None,
            },
            db.clone(),
        )
        .await;
        let page = transcript::load_page(child.transcript.path(), None, 10).unwrap();
        assert_eq!(
            page.records[0]["message"]["content"][0]["text"],
            "final review"
        );
        assert_eq!(child.ledger.entries[0].assistant_answer, "final review");
        assert!(child.previous_team.is_none());
        child.shutdown().await;
        let mut reopened = offline(
            cwd,
            Target::Resume {
                session_id: id.clone(),
            },
            db,
        )
        .await;
        assert_eq!(reopened.previous_team, b.previous_team);
        reopened.transcript.append_record(json!({"uuid":"aborted","turnId":"aborted","type":"user","message":{"content":"stopped"}})).unwrap();
        let mut aborted = run.clone();
        aborted.turn_id = Some("aborted".into());
        aborted.message_id = Some("missing".into());
        aborted.finish(TeamPhase::Stopped);
        team::save(&reopened.db, &id, &aborted).await.unwrap();
        let (_, restored) = team::previous(&reopened.db, &id, reopened.transcript.path().to_str())
            .await
            .unwrap();
        assert!(restored.is_none());
        reopened.shutdown().await;
        run.capture_brief("workspace result");
        assert!(run.brief().is_some());
        run.options.share_changes = Some(true);
        assert!(run.brief().is_none());
        run.options.share_changes = None;
        run.options.direct_chat = Some(true);
        assert!(run.brief().is_none());
        run.options.direct_chat = None;
        run.memory = Some(vec!["private".into()]);
        assert!(run.brief().is_none());
        run.memory = None;
        run.phase = TeamPhase::Failed;
        assert!(run.brief().is_none());
    }

    async fn new_offline(cwd: &std::path::Path) -> StandaloneBridge {
        let db = Db::open_memory(&crate::store::APP_MIGRATIONS.join("\n")).unwrap();
        offline(
            cwd,
            Target::New {
                session_id: uuid::Uuid::new_v4().to_string(),
            },
            db,
        )
        .await
    }

    #[tokio::test]
    async fn standalone_pending_plan_and_review_checkpoint_are_never_new_briefs() {
        for plan in [true, false] {
            let d = tempfile::tempdir().unwrap();
            let cwd = d.path();
            let mut b = new_offline(cwd).await;
            if plan {
                b.mode = "plan".into();
            }
            b.enqueue(json!({"type":"user","uuid":"starting","message":{"content":"Plan a project"},"team":{"lead":"neon","limit":2,"workers":[],"workspace":{"model":team::NEON}}})).await;
            let mut run = b.team.as_ref().unwrap().run.clone();
            run.phase = TeamPhase::Executing;
            b.team_update(Update::Finished(Ok(StageOutput {
                pack: None,
                run,
                input: json!({}),
                catalog: None,
            })))
            .await;
            let turn = b.team.as_ref().unwrap().run.turn_id.clone().unwrap();
            finish(&mut b).await;
            let saved: TeamRun = serde_json::from_str(
                &b.db
                    .kv_get(&format!("team:run:{}:{turn}", b.id))
                    .await
                    .unwrap()
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(saved.phase, TeamPhase::Partial);
            assert!(saved.handoff.is_empty());
            if plan {
                let key = b.pending_plan.as_ref().unwrap().0.clone();
                b.answer(&json!({"request_id":key,"response":{"behavior":"deny"}}))
                    .await;
                assert!(b.previous_team.is_none() && b.pending_plan.is_none());
            } else {
                assert_eq!(b.team.as_ref().unwrap().run.phase, TeamPhase::Reviewing);
                assert!(!team::interrupted(&b.db, &b.id).await.unwrap());
            }
            let id = b.id.clone();
            let db = b.db.clone();
            drop(b);
            let mut next = offline(cwd, Target::Resume { session_id: id }, db).await;
            assert!(next.previous_team.is_none());
            next.shutdown().await;
        }
    }

    #[tokio::test]
    async fn permission_mode_changes_fail_before_prompts_and_preserve_pending_plans() {
        let d = tempfile::tempdir().unwrap();
        let cwd = d.path();
        let mut b = new_offline(cwd).await;
        let rt = b.runtime.as_mut().unwrap();
        rt.set_mode("bypassPermissions").await.unwrap();
        std::fs::write(cwd.join("deny-mode-change"), "").unwrap();
        let result = rt
            .start_prompt("p".into(), "", "default", None, "ASK_PERMISSION", &[])
            .await;
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("synthetic mode rejection")
        );
        assert!(!cwd.join("agy-prompts.jsonl").exists());
        let env = b.providers.antigravity_env();
        let options = AgyConnectOptions {
            bin: &cwd.join("mock"),
            env: &env,
            cwd,
            model: team::NEON,
            mode: "plan",
            add_dirs: &[],
            resume_session_id: None,
        };
        assert!(AgyRuntime::connect(options).await.is_err());
        b.pending_plan = Some(("plan:1".into(), "tool".into(), None));
        let eff = b
            .answer(&json!({"request_id":"plan:1","response":{"behavior":"allow","approvedMode":"acceptEdits"}}))
            .await;
        assert!(matches!(&eff[..], [Effect::AnswerRejected(_)]));
        assert!(b.pending_plan.is_some() && b.queue.is_empty());
        assert!(!cwd.join("agy-prompts.jsonl").exists());
        b.shutdown().await;
    }

    #[tokio::test]
    async fn permission_choices_are_exact_and_never_inferred_or_widened() {
        for (always, allow, expected) in [
            (false, false, Some("no")),
            (true, true, Some("ongoing")),
            (false, true, None),
        ] {
            let d = tempfile::tempdir().unwrap();
            let cwd = d.path();
            let mut b = new_offline(cwd).await;
            let rt = b.runtime.as_mut().unwrap();
            if expected.is_none() {
                rt.set_mode("bypassPermissions").await.unwrap();
            }
            rt.start_prompt(
                "p".into(),
                "",
                &rt.mode.clone(),
                None,
                "ASK_PERMISSION",
                &[],
            )
            .await
            .unwrap();
            if expected.is_some() {
                let AgyEvent::Ui(v) = rt.next_event().await else {
                    panic!()
                };
                assert_eq!(v["request"]["allow_once"], false);
                assert!(
                    rt.answer_permission("agy:41", true, false, None)
                        .await
                        .is_err()
                );
                assert!(rt.has_pending_permission("agy:41"));
                assert!(!cwd.join("decision.json").exists());
                rt.answer_permission("agy:41", allow, always, None)
                    .await
                    .unwrap();
                assert!(!rt.has_pending_permission("agy:41"));
            }
            while !matches!(rt.next_event().await, AgyEvent::TurnCompleted(_)) {}
            let choice: Value =
                serde_json::from_slice(&std::fs::read(cwd.join("decision.json")).unwrap()).unwrap();
            assert_eq!(choice["optionId"].as_str(), expected);
            if expected.is_none() {
                assert_eq!(choice["outcome"], "cancelled");
            }
            b.shutdown().await;
        }
    }

    #[tokio::test]
    async fn incomplete_turn_retains_text_but_stops_plan_and_queue() {
        let d = tempfile::tempdir().unwrap();
        let cwd = d.path();
        let mut b = new_offline(cwd).await;
        b.mode = "plan".into();
        for result in [
            json!({"stopReason":"max_tokens"}),
            json!({}),
            json!({"stopReason":"end_turn","truncated":true}),
            json!({"stopReason":"future"}),
        ] {
            std::fs::write(cwd.join("stop-result.json"), result.to_string()).unwrap();
            b.enqueue(json!({"uuid":"a","message":{"content":"plan"}}))
                .await;
            b.enqueue(json!({"uuid":"b","message":{"content":"must not start"}}))
                .await;
            let effects = finish(&mut b).await;
            assert!(effects.iter().any(|e| matches!(e,Effect::Ui(v) if v["type"]=="assistant" && v.to_string().contains("agy-ok"))));
            assert!(
                effects.iter().any(
                    |e| matches!(e,Effect::Ui(v) if v["type"]=="result" && v["is_error"]==true)
                )
            );
            assert!(b.pending_plan.is_none() && b.queue.is_empty() && b.active_turn.is_none());
        }
        let sent = std::fs::read_to_string(cwd.join("agy-prompts.jsonl")).unwrap();
        assert!(!sent.contains("must not start"));
        assert_eq!(sent.lines().count(), 4);
        b.shutdown().await;
    }

    #[tokio::test]
    async fn stalled_prompt_bounds_write_and_close_and_never_retries() {
        use std::time::Duration;
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("pause-reads"), "").unwrap();
        let mut b = new_offline(d.path()).await;
        let rt = b.runtime.as_mut().unwrap();
        let start = rt
            .start_prompt(
                "p".into(),
                "",
                "default",
                None,
                &"x".repeat(512 * 1024),
                &[],
            )
            .await;
        assert!(start.unwrap_err().to_string().contains("Timed out writing"));
        assert!(rt.disconnected());
        tokio::time::timeout(Duration::from_secs(3), b.shutdown())
            .await
            .unwrap();
        assert!(!d.path().join("agy-prompts.jsonl").exists());

        let mut b = new_offline(d.path()).await;
        let rt = b.runtime.as_mut().unwrap();
        let large = "x".repeat(512 * 1024);
        assert!(
            tokio::time::timeout(
                Duration::from_millis(100),
                rt.start_prompt("cancelled".into(), "", "default", None, &large, &[])
            )
            .await
            .is_err()
        );
        assert!(rt.disconnected());
        tokio::time::timeout(Duration::from_secs(3), b.shutdown())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn standalone_rechecks_memory_after_model_selection_even_after_regrant() {
        let d = tempfile::tempdir().unwrap();
        let cwd = d.path();
        let mut b = new_offline(cwd).await;
        std::fs::write(cwd.join("gate-model"), "").unwrap();
        let db = b.db.clone();
        let pack = team::tests::shared_pack(&db, cwd).await;
        b.enqueue(json!({"type":"user","uuid":"team-start","message":{"content":"Plan the example"},"team":{"lead":"neon","limit":2,"workers":[],"workspace":{"model":"claude-opus-5-5-high"}}})).await;
        let mut run = b.team.as_ref().unwrap().run.clone();
        run.memory = Some(pack.ids.clone());
        run.phase = TeamPhase::Executing;
        let stage = StageOutput {
            run,
            input: json!({"projectMemory":pack.data}),
            catalog: None,
            pack: Some(Box::new(pack)),
        };
        let (_, effects) = tokio::join!(
            team::tests::withdraw_pending(&db, cwd, true),
            b.team_update(Update::Finished(Ok(stage)))
        );
        assert!(
            effects
                .iter()
                .any(|e| matches!(e,Effect::Error(v) if v.contains("sharing was withdrawn"))),
            "{effects:?}"
        );
        assert!(!cwd.join("agy-prompts.jsonl").exists());
        assert!(!team::interrupted(&db, &b.id).await.unwrap());
        assert!(team::Writer::acquire(cwd, &[], "other").is_ok());
        b.shutdown().await;
    }

    #[tokio::test]
    async fn standalone_team_workspace_only_respects_writer_but_solo_stays_available() {
        let d = tempfile::tempdir().unwrap();
        let mut b = new_offline(d.path()).await;
        let _busy = team::Writer::acquire(d.path(), &[], "busy-team").unwrap();
        let mut msg = json!({"type":"user","uuid":"workspace","message":{"content":"Check changes"},"team":{"lead":"neon","limit":1,"workers":[],"workspaceOnly":true,"workspace":{"model":team::NEON}}});
        b.enqueue(msg.clone()).await;
        let mut run = b.team.as_ref().unwrap().run.clone();
        run.phase = TeamPhase::Executing;
        run.bypass = Some("Workspace follow-up".into());
        let effects = b
            .team_update(Update::Finished(Ok(StageOutput {
                run,
                input: Value::Null,
                pack: None,
                catalog: None,
            })))
            .await;
        assert!(
            effects
                .iter()
                .any(|e| matches!(e,Effect::Error(v) if v.contains("busy-tea")))
        );
        assert!(!d.path().join("agy-prompts.jsonl").exists());
        msg["team"]["directChat"] = json!(true);
        b.enqueue(msg).await;
        finish(&mut b).await;
        assert_eq!(
            std::fs::read_to_string(d.path().join("agy-prompts.jsonl"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        b.shutdown().await;
    }

    #[tokio::test]
    async fn stop_withdraws_pending_plan_and_prevents_late_plan_and_followup() {
        for after in [false, true] {
            let d = tempfile::tempdir().unwrap();
            let mut b = new_offline(d.path()).await;
            b.mode = "plan".into();
            b.enqueue(json!({"uuid":"plan","message":{"content":"plan"}}))
                .await;
            b.enqueue(json!({"uuid":"waiting","message":{"content":"do not start"}}))
                .await;
            if after {
                finish(&mut b).await;
                assert!(b.pending_plan.is_some());
                let changed = b
                    .control(
                        "switch",
                        &json!({"subtype":"set_permission_mode","mode":"default"}),
                    )
                    .await;
                assert!(matches!(&changed[0],Effect::Ui(v) if v["response"]["subtype"]=="error"));
                assert_eq!(b.mode, "plan");
            } else {
                // Reproduce an interrupt between the last UI frame and the
                // already-buffered completion notification.
                loop {
                    let ev = b.runtime.as_mut().unwrap().next_event().await;
                    assert!(!matches!(
                        ev,
                        AgyEvent::Exited { .. } | AgyEvent::TurnCompleted(_)
                    ));
                    let last = matches!(&ev,AgyEvent::Ui(v) if v["type"]=="assistant" && v.to_string().contains("agy-ok"));
                    b.handle_agy_event(ev).await;
                    if last {
                        break;
                    }
                }
            }
            let effects = b.control("stop", &json!({"subtype":"interrupt"})).await;
            if after {
                assert!(
                    effects
                        .iter()
                        .any(|e| matches!(e,Effect::Ui(v) if v["type"]=="control_cancel_request"))
                );
            } else {
                finish(&mut b).await;
            }
            assert!(b.pending_plan.is_none() && b.queue.is_empty() && b.active_turn.is_none());
            assert_eq!(
                std::fs::read_to_string(d.path().join("agy-prompts.jsonl"))
                    .unwrap()
                    .lines()
                    .count(),
                1
            );
            b.shutdown().await;
        }
    }

    #[tokio::test]
    async fn stop_times_out_a_writable_but_silent_transport() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("pause-reads"), "").unwrap();
        let mut b = new_offline(d.path()).await;
        b.enqueue(json!({"uuid":"small","message":{"content":"small"}}))
            .await;
        b.enqueue(json!({"uuid":"waiting","message":{"content":"queued"}}))
            .await;
        b.control("stop", &json!({"subtype":"interrupt"})).await;
        let effects = finish(&mut b).await;
        assert!(
            effects.iter().any(
                |e| matches!(e,Effect::Error(m) if m.contains("did not confirm cancellation"))
            )
        );
        assert!(b.queue.is_empty() && b.active_turn.is_none());
        b.shutdown().await;
    }

    #[tokio::test]
    async fn late_or_unrelated_permissions_cannot_grant_or_create_a_card() {
        for (mode, scenario) in [
            ("bypassPermissions", "late"),
            ("default", "late"),
            ("bypassPermissions", "foreign"),
            ("bypassPermissions", "missing"),
        ] {
            let d = tempfile::tempdir().unwrap();
            std::fs::write(d.path().join("permission-scenario"), scenario).unwrap();
            let mut b = new_offline(d.path()).await;
            b.mode = mode.into();
            b.enqueue(json!({"uuid":"p","message":{"content":"ASK_PERMISSION"}}))
                .await;
            if scenario == "late" {
                b.control("stop", &json!({"subtype":"interrupt"})).await;
            }
            let effects = finish(&mut b).await;
            assert!(
                !effects
                    .iter()
                    .any(|e| matches!(e,Effect::Ui(v) if v["type"]=="control_request"))
            );
            let choice: Value =
                serde_json::from_slice(&std::fs::read(d.path().join("decision.json")).unwrap())
                    .unwrap();
            assert_eq!(choice, json!({"outcome":"cancelled"}));
            b.shutdown().await;
        }
    }

    #[tokio::test]
    async fn sparse_permission_reuses_known_command_and_shows_every_file() {
        let d = tempfile::tempdir().unwrap();
        let mut b = new_offline(d.path()).await;
        let rt = b.runtime.as_mut().unwrap();
        rt.start_prompt("p".into(), "", "default", None, "WAIT_CANCEL", &[])
            .await
            .unwrap();
        let sid = rt.session_id.clone();
        rt.handle_session_update(&json!({"sessionUpdate":"tool_call","toolCallId":"one","name":"run_command","kind":"execute","rawInput":{"CommandLine":"git reset --hard"}}));
        rt.pending_events.clear();
        rt.handle_server_request("session/request_permission",json!(1),&json!({"sessionId":sid,"toolCall":{"toolCallId":"one","title":"Test"},"options":[{"kind":"allow_once","optionId":"ok"}]})).await;
        let AgyEvent::Ui(v) = rt.next_event().await else {
            panic!()
        };
        assert_eq!(v["request"]["tool_name"], "Bash");
        assert_eq!(v["request"]["input"]["command"], "git reset --hard");
        rt.handle_server_request(
            "session/request_permission",
            json!(2),
            &json!({"sessionId":sid,"toolCall":{"toolCallId":"two","name":"write_file","content":[
            {"type":"diff","path":"a.txt","oldText":"a","newText":"b"},
            {"type":"diff","path":"b.txt","oldText":"z","newText":null}
        ]},"options":[{"kind":"reject_once","optionId":"no"}]}),
        )
        .await;
        let AgyEvent::Ui(v) = rt.next_event().await else {
            panic!()
        };
        assert_eq!(
            v["request"]["input"]["changes"].as_array().unwrap().len(),
            2
        );
        assert_eq!(
            v["request"]["input"]["changes"][1]["kind"]["type"],
            "delete"
        );
        rt.cancel_turn().await;
        b.shutdown().await;
    }
}
