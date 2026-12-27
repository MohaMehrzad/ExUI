use super::*;
use crate::history::codex::render;

fn stream(event: Value) -> Effect {
    Ui(json!({"type":"stream_event","event":event}))
}
fn cancelled(id: &str) -> Effect {
    Ui(json!({"type":"control_cancel_request","request_id":id}))
}

impl Bridge {
    async fn response(&mut self, v: &Value) -> Vec<Effect> {
        let Some(r) = self.requests.remove(text(&v["id"])) else {
            return vec![];
        };
        let result = &v["result"];
        let error = v.get("error").map(|e| text(&e["message"]).to_owned());
        let mut out = Vec::new();
        match r {
            Request::WorkspaceSave(mut turn, _) => {
                if let Some(e) = error {
                    turn["status"] = json!("failed");
                    turn["error"] = json!({"message":format!("Workspace actions may have completed, but saving the conversation failed. Check changes before resending. {e}")});
                }
                self.complete_agy_saved(&turn, &mut out).await;
            }
            Request::Control(id) => {
                if !id.is_empty() {
                    out.push(reply(
                        &id,
                        match error {
                            Some(e) => Err(anyhow::anyhow!(e)),
                            None => Ok(result.clone()),
                        },
                    ))
                } else if let Some(e) = error {
                    out.push(Error(e));
                }
            }
            Request::RefreshEffort(id, settings, page) => {
                // Keep the settings barrier across all pages and the update itself.
                let models = crate::control::probe::models(result);
                if error.is_none()
                    && let Some(model) = models.into_iter().find(|m| m["value"] == settings.model)
                {
                    self.models.retain(|m| m["value"] != settings.model);
                    self.models.push(model);
                    if let Err(e) = check_effort(
                        &self.models,
                        &settings.model,
                        settings.effort.as_deref().unwrap_or_default(),
                    ) {
                        out.push(reply(&id, Err(e)));
                        out.extend(self.cancel_queue());
                    } else {
                        out.push(self.rpc(
                            "thread/settings/update",
                            settings.params(&self.id),
                            Request::Settings(id, settings),
                        ));
                    }
                } else if error.is_none()
                    && page < 100
                    && result["data"].is_array()
                    && let Some(cursor) = result["nextCursor"].as_str().filter(|s| !s.is_empty())
                {
                    out.push(self.rpc(
                        "model/list",
                        json!({"limit":100,"cursor":cursor}),
                        Request::RefreshEffort(id, settings, page + 1),
                    ));
                } else {
                    out.push(reply(&id, Err(anyhow::anyhow!("Codex could not verify this model's effort. Refresh the catalog or choose another level."))));
                    out.extend(self.cancel_queue());
                }
            }
            Request::Settings(id, settings) => {
                if let Some(e) = error {
                    out.push(reply(&id, Err(anyhow::anyhow!(e))));
                    out.extend(self.cancel_queue());
                } else {
                    let mode_changed = self.settings.mode != settings.mode;
                    self.settings = settings;
                    if mode_changed
                        && let Some(rt) = &mut self.agy
                        && let Err(e) = rt.set_mode(&self.settings.mode).await
                    {
                        self.agy = None;
                        out.push(self.init());
                        out.push(reply(&id, Err(anyhow::anyhow!("Codex changed permissions but Antigravity rejected the switch and was disconnected: {e}"))));
                        out.extend(self.cancel_queue());
                        return out;
                    }
                    out.push(self.init());
                    out.push(reply(&id, Ok(result.clone())));
                    out.extend(self.next_queued());
                }
            }
            Request::Turn(ref id) | Request::Compact(ref id) | Request::Steer(ref id) => {
                let steer = matches!(r, Request::Steer(_));
                let turn = result["turn"]["id"]
                    .as_str()
                    .or_else(|| result["turnId"].as_str());
                let error = error.or_else(|| {
                    (steer && turn.is_some_and(|t| self.active.as_deref() != Some(t))).then(|| {
                        "This correction was not confirmed for the current turn.".to_owned()
                    })
                });
                if let Some(e) = error {
                    self.messages.remove(id);
                    if steer && let Some(cap) = &mut self.codex_capture {
                        cap.steering.retain(|note| &note.id != id);
                    }
                    out.push(lifecycle(id, "cancelled"));
                    out.push(Error(e.clone()));
                    if !steer {
                        self.starting = false;
                        if let Some(t) = &mut self.team {
                            t.run.warnings.push(e);
                            self.end_team(crate::team::TeamPhase::Failed, &mut out)
                                .await;
                        } else {
                            out.push(Ui(
                                json!({"type":"result","subtype":"error","is_error":true}),
                            ));
                        }
                        out.extend(self.cancel_queue());
                    }
                } else {
                    out.push(lifecycle(id, "started"));
                    if steer
                        && turn.is_none_or(|t| self.active.as_deref() == Some(t))
                        && let Some(cap) = &mut self.codex_capture
                    {
                        cap.accept_steer(id);
                    }
                    if let Some(t) = turn
                        && !steer
                    {
                        self.activate(t, &mut out);
                    }
                    if matches!(r, Request::Compact(_)) {
                        self.messages.remove(id);
                    }
                }
            }
        }
        out
    }
    fn activate(&mut self, id: &str, out: &mut Vec<Effect>) {
        if self.active.as_deref() == Some(id) {
            return;
        }
        self.active = Some(id.into());
        if let Some(t) = &mut self.team {
            t.run.turn_id = Some(id.into());
            out.push(Effect::Team(Box::new(t.run.clone())));
        }
        self.starting = false;
        self.emitted_user = None;
        self.diff = None;
        self.plan = None;
        out.push(Ui(
            json!({"type":"system","subtype":"status","status":"requesting"}),
        ));
        if self.stop_requested {
            self.stop_requested = false;
            out.push(self.rpc(
                "turn/interrupt",
                json!({"threadId":self.workspace_thread(),"turnId":id}),
                Request::Control(String::new()),
            ));
        }
    }
    fn item(&mut self, p: &Value, done: bool, out: &mut Vec<Effect>) {
        let item = &p["item"];
        let kind = text(&item["type"]);
        let turn = text(&p["turnId"]);
        let id = text(&item["id"]);
        let line = json!({"payload":item});
        if kind == "commandExecution" && done {
            if crate::history::codex::command_ran(
                &item["status"],
                crate::history::codex::command_exit(item),
            ) && let Some(cap) = &mut self.codex_capture
            {
                let cmd = match &item["command"] {
                    Value::Array(a) => a
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" "),
                    Value::String(s) => s.clone(),
                    _ => String::new(),
                };
                if !cmd.is_empty() {
                    let output = item["aggregatedOutput"]
                        .as_str()
                        .or_else(|| item["aggregated_output"].as_str())
                        .or_else(|| item["output"].as_str())
                        .unwrap_or_default();
                    cap.commands_run.push(continuity::CommandSummary {
                        command: cmd,
                        exit_code: crate::history::codex::command_exit(item),
                        output_tail: (!output.trim().is_empty())
                            .then(|| continuity::tail_chars(output, 400)),
                    });
                }
            }
            if let Some(t) = &mut self.team
                && t.run.options.share_changes == Some(true)
                && t.run.turn_id.as_deref() == Some(turn)
                && let Some(checks) = t.changes["exits"].as_array_mut()
                && checks.len() < 100
            {
                checks.push(json!({"id":id,"exitCode":item["exitCode"],"status":item["status"]}));
            }
        }
        if kind == "userMessage" {
            if !done {
                return;
            }
            let client = item["clientId"]
                .as_str()
                .or_else(|| {
                    if self.messages.len() == 1 {
                        self.messages.keys().next().map(String::as_str)
                    } else {
                        None
                    }
                })
                .map(str::to_owned);
            let uuid = if self.emitted_user.as_deref() == Some(turn) {
                id
            } else {
                turn
            };
            self.emitted_user = Some(turn.into());
            if let Some(mut msg) = render(&line, uuid, Some(turn), None, false) {
                if let Some(c) = client {
                    if self.active.as_deref() == Some(turn)
                        && item["clientId"].as_str() == Some(c.as_str())
                        && let Some(cap) = &mut self.codex_capture
                    {
                        cap.accept_steer(&c);
                    }
                    if let Some(orig) = self.messages.remove(&c) {
                        msg["message"]["content"] = orig["message"]["content"].clone();
                    }
                    msg["clientUuid"] = json!(c);
                }
                out.push(Ui(msg));
            }
            return;
        }
        if kind == "fileChange" {
            self.changes.insert(id.into(), item["changes"].clone());
            if done
                && crate::history::codex::applied_change(item)
                && let Some(cap) = &mut self.codex_capture
            {
                for change in array(&item["changes"]) {
                    if let Some(path) = change["path"].as_str() {
                        let k = change
                            .pointer("/kind/type")
                            .and_then(Value::as_str)
                            .or_else(|| change["type"].as_str())
                            .unwrap_or("edit");
                        let norm_kind = match k {
                            "add" => "add",
                            "delete" => "delete",
                            _ => "edit",
                        };
                        cap.files_changed.push(continuity::FileChangeSummary {
                            path: path.to_owned(),
                            kind: norm_kind.into(),
                            detail: None,
                        });
                    }
                }
            }
        }
        if matches!(kind, "agentMessage" | "reasoning" | "plan") {
            if !done {
                return;
            }
            if self.stream.take().is_some() {
                out.push(stream(json!({"type":"message_stop"})));
            }
            if kind == "plan" && self.settings.mode == "plan" {
                self.plan = Some(id.into());
                self.changes.insert(id.into(), item["text"].clone());
            }
        }
        if kind == "contextCompaction" && done {
            out.push(Ui(
                json!({"type":"system","subtype":"compact_boundary","uuid":id}),
            ));
            return;
        }
        if kind == "exitedReviewMode" && done {
            out.push(Ui(json!({"type":"assistant","uuid":id,"turnId":turn,"message":{"role":"assistant","content":[{"type":"text","text":item["review"]}]}})));
            return;
        }
        let model = self
            .team
            .as_ref()
            .map_or(&self.settings.model, |t| &t.run.executor);
        if let Some(msg) = render(&line, id, Some(turn), Some(model), false) {
            let tool = msg["message"]["content"][0]["type"] == "tool_use";
            if done && kind == "agentMessage" && crate::team::final_answer(item) {
                self.team_response(turn, id, &msg);
                if let Some(cap) = &mut self.codex_capture
                    && let Some(txt) = item["text"]
                        .as_str()
                        .or_else(|| msg["message"]["content"][0]["text"].as_str())
                {
                    cap.assistant_answer = txt.to_owned();
                }
            }
            out.push(Ui(msg));
            if done
                && tool
                && kind != "plan"
                && let Some(result) = render(&line, &format!("{id}-result"), Some(turn), None, true)
            {
                out.push(Ui(result));
            }
        }
    }
    fn has_unconfirmed_steering(&self) -> bool {
        self.codex_capture
            .as_ref()
            .is_some_and(|cap| cap.steering.iter().any(|n| !n.accepted))
    }

    /// The native completion notification and a successful steering RPC
    /// can cross in transit. Keep the queue blocked for the acknowledgement,
    /// but never restart the turn from a reply after its terminal result.
    pub(in crate::claude) async fn settle_steering(&mut self, stop: bool) -> Vec<Effect> {
        let Some((_, deadline)) = &self.steering_completion else {
            return Vec::new();
        };
        if !stop && self.has_unconfirmed_steering() && tokio::time::Instant::now() < *deadline {
            return Vec::new();
        }
        let (mut turn, _) = self.steering_completion.take().expect("checked above");
        let mut out = vec![];
        if stop {
            turn["status"] = json!("interrupted");
        } else if self.has_unconfirmed_steering() {
            out.push(Error(
                "Codex did not confirm the correction. Check the conversation before sending more."
                    .into(),
            ));
            out.extend(self.cancel_queue());
        }
        self.complete(&turn, &mut out).await;
        out
    }

    async fn complete(&mut self, turn: &Value, out: &mut Vec<Effect>) {
        let id = text(&turn["id"]);
        if self.active.as_deref().is_some_and(|active| active != id)
            || (self.team.is_some() && self.active.is_none())
        {
            return;
        }
        let failed = turn["status"] == "failed";
        let stopped =
            turn["status"] == "interrupted" || self.team.as_ref().is_some_and(|t| t.cancelled);
        if stopped || failed {
            self.plan = None;
        }
        // A matching userMessage can be the only acknowledgement.
        self.requests.retain(|_, r| {
            match r {
                Request::Steer(client) => {
                    let accepted = self.codex_capture.as_ref().is_some_and(|cap| {
                        cap.steering.iter().any(|s| s.id == *client && s.accepted)
                    });
                    out.push(lifecycle(
                        client,
                        if accepted { "started" } else { "cancelled" },
                    ));
                }
                Request::Turn(client) | Request::Compact(client) => {
                    out.push(lifecycle(client, "started"))
                }
                _ => return true,
            }
            false
        });
        if let Some(mut cap) = self.codex_capture.take() {
            cap.finish_steering();
            self.ledger.record_turn(continuity::TurnRecord {
                turn_id: id.to_owned(),
                engine: continuity::EngineKind::Codex,
                model: cap.model,
                was_team: cap.was_team,
                user_prompt: cap.user_prompt,
                had_images: cap.had_images,
                files_changed: cap.files_changed,
                commands_run: cap.commands_run,
                assistant_answer: cap.assistant_answer,
                incomplete: failed || stopped,
                team_plan: self.team.as_ref().map(|t| t.run.plan.clone()),
                team_findings: self
                    .team
                    .as_ref()
                    .map(|t| {
                        crate::team::findings(&t.run)
                            .into_iter()
                            .filter_map(|f| f["report"].as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default(),
            });
            let _ = self.ledger.save(&self.db, &self.id).await;
        }
        if let Some(message) = turn["error"]["message"].as_str() {
            out.push(Error(message.to_owned()));
        }
        for (key, _) in self.pending.drain() {
            out.push(cancelled(&key));
        }
        if let Some(t) = &mut self.team
            && t.run.options.share_changes == Some(true)
            && let Some(diff) = &self.diff
        {
            if diff.len() <= 64 * 1024 && crate::team::memory::safe_text(diff) {
                t.changes["diff"] = Value::String(diff.clone());
            } else {
                t.run.warnings.push("Workspace patch exceeded the sharing limit or appeared sensitive. It was withheld.".into());
            }
        }
        if let Err(e) = rewind::record(&self.db, &self.id, id, self.diff.take()).await {
            out.push(Error(format!("Cannot save rewind checkpoint: {e}")));
        }
        if !failed
            && !stopped
            && let Some(plan) = self.plan.take()
        {
            let key = format!("plan:{id}");
            let followup = self.team.as_ref().map(|t| t.run.options.direct_followup());
            self.pending.insert(
                key.clone(),
                json!({"method":"plan","toolId":plan,"followup":followup,"planText":self.changes.get(&plan),"soloOrigin":self.team.as_ref().is_some_and(|t|t.solo)}),
            );
            out.push(Ui(json!({"type":"control_request","request_id":key,"request":{"subtype":"can_use_tool","tool_name":"ExitPlanMode","tool_use_id":plan,"input":{"plan":self.changes.get(&plan)}}})));
        }
        self.active = None;
        self.starting = false;
        self.stream = None;
        self.messages.clear();
        self.changes.clear();
        if self.team.is_some() {
            self.workspace_complete(failed, stopped, out).await;
            return;
        }
        out.push(Ui(json!({"type":"result","subtype":if failed{"error"}else if stopped{"interrupted"}else{"success"},"is_error":failed,"duration_ms":turn["durationMs"],"num_turns":1})));
        if failed || stopped {
            out.extend(self.cancel_queue());
        } else {
            out.extend(self.next_queued());
        }
    }
    pub async fn receive(&mut self, line: &str) -> Result<Vec<Effect>> {
        let v: Value = serde_json::from_str(line).context("Invalid JSON on app-server stdout")?;
        ensure!(v.is_object(), "Invalid app-server envelope");
        let Some(method) = v["method"].as_str() else {
            ensure!(
                v.get("id").is_some() && (v.get("result").is_some() || v.get("error").is_some()),
                "Invalid app-server response"
            );
            let mut effects = self.response(&v).await;
            effects.extend(self.settle_steering(false).await);
            return Ok(effects);
        };
        let p = &v["params"];
        if let Some(t) = p["threadId"].as_str()
            && t != self.workspace_thread()
        {
            if v.get("id").is_some() {
                return Ok(vec![Wire(
                    json!({"id":v["id"],"error":{"code":-32602,"message":"Unexpected thread"}}),
                )]);
            }
            return Ok(vec![]);
        }
        if v.get("id").is_some() {
            return Ok(self.request(v));
        }
        if (method.starts_with("item/") || matches!(method, "turn/plan/updated" | "model/rerouted"))
            && p["turnId"]
                .as_str()
                .is_some_and(|id| Some(id) != self.active.as_deref())
        {
            return Ok(vec![]);
        }
        let mut out = vec![];
        match method{
            "turn/started" if self.active.is_none() && !self.agy_active=>self.activate(p["turn"]["id"].as_str().context("Missing turn id")?,&mut out),
            "turn/completed" if self.steering_completion.is_none() && self.active.as_deref().is_some_and(|id|p["turn"]["id"]==id)=>{
                if self.has_unconfirmed_steering(){
                    self.steering_completion=Some((p["turn"].clone(),tokio::time::Instant::now()+std::time::Duration::from_secs(3)));
                } else {
                    self.complete(&p["turn"],&mut out).await;
                }
            },
            "model/rerouted"=>if let Some(t)=&mut self.team {
                if let Some(model)=p["toModel"].as_str() {t.run.executor=model.into();}
                t.run.warnings.push("Codex changed the workspace model during this turn.".into());
            },
            "turn/diff/updated" if p["threadId"]==self.workspace_thread() && self.active.as_deref().is_some_and(|id| p["turnId"]==id) => self.diff=p["diff"].as_str().map(str::to_owned),
            "account/rateLimits/updated"=>self.account_usage.update(&p["rateLimits"]),
            "account/updated" if p["reason"]!="workspaceRoutingReady"=>self.account_usage.account_changed(),
            "thread/tokenUsage/updated" if self.workspace_thread()==self.id=>{
                self.usage=p["tokenUsage"].clone();
                if self.db.kv_set(&format!("usage:{}",self.id),&self.usage.to_string()).await.is_err(){out.push(Error("Cannot save token usage".into()));}
            }
            "thread/name/updated"=>out.push(Ui(json!({"type":"system","subtype":"session_title_changed","title":p["threadName"]}))),
            "item/started"|"item/completed"=>self.item(p,method=="item/completed",&mut out),
            "item/fileChange/patchUpdated"=>{self.changes.insert(text(&p["itemId"]).into(),p["changes"].clone());}
            "item/agentMessage/delta"|"item/plan/delta"|"item/reasoning/summaryTextDelta"=>{
                let id=text(&p["itemId"]);
                let kind=if method.contains("reasoning"){"thinking"}else{"text"};
                if self.stream.as_deref()!=Some(id){
                    self.stream=Some(id.into());
                    out.push(stream(json!({"type":"message_start","message":{"id":id}})));
                    out.push(stream(json!({"type":"content_block_start","index":0,"content_block":{"type":kind}})));
                }
                out.push(stream(json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":p["delta"]}})));
            }
            "turn/plan/updated"=>{
                let todos:Vec<_>=array(&p["plan"]).iter().map(|s|json!({"content":s["step"],"status":if s["status"]=="inProgress"{"in_progress"}else{text(&s["status"])}})).collect();
                let id=format!("tasks-{}",text(&p["turnId"]));
                out.push(Ui(json!({"type":"assistant","uuid":id,"message":{"role":"assistant","content":[{"type":"tool_use","id":id,"name":"TodoWrite","input":{"todos":todos}}]}})));
                out.push(Ui(json!({"type":"user","uuid":format!("{id}-result"),"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":id,"content":""}]}})));
            }
            "serverRequest/resolved"=>{
                let id=format!("rpc:{}",p["requestId"]);
                if self.pending.remove(&id).is_some(){out.push(cancelled(&id));}
            }
            "error" if p["willRetry"]!=true=>out.push(Error(text(&p["error"]["message"]).into())),
            "warning"=>out.push(Ui(json!({"type":"system","subtype":"informational","content":p["message"],"uuid":uuid::Uuid::new_v4().to_string()}))),
            _=>{}
        }
        out.extend(self.settle_steering(false).await);
        Ok(out)
    }
}
