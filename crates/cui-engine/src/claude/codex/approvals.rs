use super::*;
impl Bridge {
    pub(super) fn request(&mut self, v: Value) -> Vec<Effect> {
        let method = text(&v["method"]);
        let id = format!("rpc:{}", v["id"]);
        let p = &v["params"];
        let mut suggestions = vec![];
        let (name, input) = match method {
            "item/commandExecution/requestApproval" => {
                let prefix = &p["proposedExecpolicyAmendment"];
                if !array(prefix).is_empty() {
                    let description = array(prefix).iter().map(text).collect::<Vec<_>>().join(" ");
                    suggestions.push(json!({"type":"addRules","destination":"userSettings","rules":[{"toolName":"Bash","ruleContent":description}]}));
                }
                (
                    "Bash",
                    json!({"command":p["command"],"cwd":p["cwd"],"permissions":p["additionalPermissions"],"network":p["networkApprovalContext"]}),
                )
            }
            "item/fileChange/requestApproval" => (
                "Edit",
                json!({"file_path":p["grantRoot"],"changes":self.changes.get(text(&p["itemId"]))}),
            ),
            "item/permissions/requestApproval" => ("Permissions", p["permissions"].clone()),
            "item/tool/requestUserInput" => {
                ("AskUserQuestion", json!({"questions":p["questions"]}))
            }
            "mcpServer/elicitation/request" if p["mode"] == "form" => {
                let fields = &p["requestedSchema"]["properties"];
                let mut questions = Vec::new();
                if let Some(map) = fields.as_object() {
                    for (key, field) in map {
                        let options = if field["type"] == "boolean" {
                            vec![json!({"label":"true"}), json!({"label":"false"})]
                        } else {
                            array(&field["enum"])
                                .iter()
                                .map(|x| json!({"label":x}))
                                .collect()
                        };
                        questions.push(json!({"question":key,"header":field["title"].as_str().unwrap_or(key),"options":options,"multiSelect":false}));
                    }
                }
                if questions.is_empty() {
                    (
                        "MCP",
                        json!({"server":p["serverName"],"message":p["message"]}),
                    )
                } else {
                    ("AskUserQuestion", json!({"questions":questions}))
                }
            }
            "mcpServer/elicitation/request" => {
                return vec![
                    Wire(
                        json!({"id":v["id"],"result":{"action":"decline","content":null,"_meta":null}}),
                    ),
                    Error("This MCP sign-in or verification requires the Codex terminal.".into()),
                ];
            }
            _ => {
                return vec![
                    Wire(
                        json!({"id":v["id"],"error":{"code":-32601,"message":"Unsupported Codex client request"}}),
                    ),
                    Error(format!("Unsupported Codex request {method} was declined.")),
                ];
            }
        };
        let event = Ui(json!({"type":"control_request","request_id":id,"request":{
            "subtype":"can_use_tool","tool_name":name,"input":input,"tool_use_id":p["itemId"],"description":p["reason"].as_str().or_else(||p["message"].as_str()),"permission_suggestions":suggestions,"blocked_path":p["grantRoot"]}}));
        self.pending.insert(id, v);
        vec![event]
    }
    pub(super) async fn answer(&mut self, frame: &Value) -> Vec<Effect> {
        let id = text(&frame["request_id"]);
        let a = &frame["response"];
        let allow = a["behavior"] == "allow";
        if id.starts_with("agy:") {
            let always = !array(&a["updatedPermissions"]).is_empty();
            let reason = text(&a["message"]).trim();
            if let Some(rt) = &mut self.agy
                && rt.has_pending_permission(id)
            {
                let res = rt
                    .answer_permission(id, allow, always, (!reason.is_empty()).then_some(reason))
                    .await;
                if !allow
                    && !matches!(
                        reason,
                        "" | "The user declined this action." | "The user chose not to answer."
                    )
                    && let Some(t) = &mut self.team
                {
                    t.steered = true;
                }
                return match res {
                    Ok(()) => vec![],
                    Err(e) => vec![Error(e.to_string())],
                };
            }
            return vec![Error("This input is no longer pending".into())];
        }
        let Some(v) = self.pending.remove(id) else {
            return vec![Error("This input is no longer pending".into())];
        };
        let p = &v["params"];
        let answers = &a["updatedInput"]["answers"];
        let result = match text(&v["method"]) {
            "plan" => {
                // Only the bridge's pending plan can supply the follow-up route.
                let followup = |content: &str| {
                    let mut message = json!({"type":"user","uuid":uuid::Uuid::new_v4().to_string(),"message":{"role":"user","content":content}});
                    if v["followup"].is_object() {
                        message["team"] = v["followup"].clone();
                        let model = text(&v["followup"]["workspace"]["model"]);
                        if !model.starts_with("gpt-")
                            && let Some(plan) = v["planText"].as_str()
                        {
                            message["message"]["content"] =
                                json!(format!("{content}\n\nProposed plan:\n{plan}"));
                        }
                    }
                    message
                };
                if allow {
                    self.settings.mode = if a["approvedMode"] == "acceptEdits" {
                        "acceptEdits"
                    } else {
                        "default"
                    }
                    .into();
                    if let Some(rt) = &mut self.agy {
                        let _ = rt.set_mode(&self.settings.mode).await;
                    }
                    let mut out = vec![
                        self.init(),
                        Ui(
                            json!({"type":"user","uuid":format!("{}-result",v["toolId"].as_str().unwrap_or(id)),"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":v["toolId"],"content":"Plan approved"}]}}),
                        ),
                    ];
                    out.extend(self.enqueue(followup("Implement the approved plan.")));
                    return out;
                }
                let note = text(&a["message"]);
                if !note.is_empty() && note != "The user declined this action." {
                    return self.enqueue(followup(note));
                }
                return self.cancel_queue();
            }
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                // Never take an amendment from the browser. Only the exact server proposal
                // associated with this still-pending request can become a persistent rule.
                let decision = if !allow {
                    json!("decline")
                } else if !array(&a["updatedPermissions"]).is_empty()
                    && !array(&p["proposedExecpolicyAmendment"]).is_empty()
                {
                    json!({"acceptWithExecpolicyAmendment":{"execpolicy_amendment":p["proposedExecpolicyAmendment"]}})
                } else {
                    json!("accept")
                };
                json!({"decision":decision})
            }
            "item/permissions/requestApproval" => {
                let mut permissions = json!({});
                if allow {
                    for key in ["network", "fileSystem"] {
                        if !p["permissions"][key].is_null() {
                            permissions[key] = p["permissions"][key].clone();
                        }
                    }
                }
                json!({"permissions":permissions,"scope":"turn"})
            }
            "item/tool/requestUserInput" => {
                let mut mapped = json!({});
                if allow {
                    for q in array(&p["questions"]) {
                        let answer = answers
                            .get(text(&q["id"]))
                            .unwrap_or(&answers[text(&q["question"])]);
                        if let Some(s) = answer.as_str() {
                            mapped[text(&q["id"])] = json!({"answers":[s]});
                        }
                    }
                }
                json!({"answers":mapped})
            }
            "mcpServer/elicitation/request" => {
                let mut content = json!({});
                let mut valid = allow;
                if let Some(map) = p["requestedSchema"]["properties"].as_object() {
                    for (name, spec) in map {
                        let s = text(&answers[name]);
                        let val = match text(&spec["type"]) {
                            "boolean" => s.parse::<bool>().ok().map(Value::from),
                            "integer" => s.parse::<i64>().ok().map(Value::from),
                            "number" => s
                                .parse::<f64>()
                                .ok()
                                .filter(|n| n.is_finite())
                                .map(Value::from),
                            "string" => Some(json!(s)),
                            _ => None,
                        };
                        if let Some(x) = val {
                            content[name] = x;
                        } else {
                            valid = false;
                        }
                    }
                }
                if valid {
                    json!({"action":"accept","content":content,"_meta":null})
                } else {
                    json!({"action":"decline","content":null,"_meta":null})
                }
            }
            _ => return vec![Error("Unsupported request".into())],
        };
        let mut out = vec![Wire(json!({"id":v["id"],"result":result}))];
        let reason = text(&a["message"]).trim();
        if !allow
            && !matches!(
                reason,
                "" | "The user declined this action." | "The user chose not to answer."
            )
        {
            // Decisions only accept an enum. Steer the same turn with the user's
            // instructions, never auto-start a new one after an interruption.
            if self.active.is_some() && !self.agy_active {
                out.extend(self.submit(json!({"type":"user","uuid":uuid::Uuid::new_v4().to_string(),"message":{"role":"user","content":reason}}),true));
            } else {
                out.push(Error(
                    "Denied. The turn ended before your note could be sent.".into(),
                ));
            }
        }
        out
    }
}
