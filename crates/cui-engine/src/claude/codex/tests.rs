use super::*;

fn session() -> Bridge {
    let db = Db::open_memory(&crate::store::APP_MIGRATIONS.join("\n")).unwrap();
    Bridge {
        id: "thread".into(),
        providers: crate::team::Providers::fixture(
            "/no/codex".into(),
            "/no/agy".into(),
            Default::default(),
        ),
        team: None,
        previous_team: None,
        team_context: false,
        continuity_injected: false,
        agy: None,
        agy_active: false,
        ledger: continuity::SessionLedger::default(),
        rollout_path: None,
        codex_capture: None,
        db,
        cwd: "/tmp".into(),
        version: "0.179.0".into(),
        settings: Settings {
            mode: "default".into(),
            model: "model".into(),
            effort: None,
            roots: vec![],
        },
        initial_model: "model".into(),
        active: None,
        starting: false,
        stop_requested: false,
        queue: VecDeque::new(),
        pending: HashMap::new(),
        requests: HashMap::new(),
        next: 0,
        usage: Value::Null,
        account_usage: std::sync::Arc::new(crate::control::usage::UsageFeed::default()).stream(),
        plan: None,
        stream: None,
        diff: None,
        emitted_user: None,
        messages: HashMap::new(),
        changes: HashMap::new(),
        skills: vec![],
        models: vec![
            json!({"value":"model","supportedEffortLevels":["low","xhigh","max","ultra","persistent"]}),
            json!({"value":"luna","supportedEffortLevels":["low","max"]}),
        ],
        catalog_error: None,
    }
}

fn team_request(id: &str) -> Value {
    json!({"type":"user","uuid":id,"message":{"role":"user","content":"Plan the example"},"team":{"lead":"astra","limit":2,"workers":[]}})
}

fn mock_agy_cli(dir: &std::path::Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let exe = dir.join("mock-agy");
    std::fs::write(
        &exe,
        r#"#!/usr/bin/env python3
import sys, json, os
model = "gemini-4-neon-xhigh"
sid = "agy-session-test-1"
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
    elif m == "session/load":
        sid = msg["params"]["sessionId"]
        emit({"jsonrpc":"2.0","id":rid,"result":{
            "sessionId": sid,
            "models": {"currentModelId": model, "availableModels": []},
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
        has_img = any(b.get("type") == "image" for b in blocks)
        has_cont = "<exui_chat_continuity>" in text
        with open(os.path.join(os.environ["HOME"], "agy-prompts.jsonl"), "a") as f:
            f.write(json.dumps({"pid": pid, "sid": sid, "model": model, "text": text, "has_img": has_img, "has_cont": has_cont}) + "\n")
        if "WAIT_CANCEL" in text:
            emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"working..."}}}})
            for cl in sys.stdin:
                cm = json.loads(cl)
                if cm.get("method") == "session/cancel":
                    emit({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"cancelled"}})
                    break
            continue
        p = os.path.join(os.getcwd(), "agy-note.txt")
        emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{
            "sessionUpdate":"tool_call_update","toolCallId":"call_w1","name":"write_file","kind":"edit",
            "status":"completed","rawInput":{"Path":p,"Content":"from-agy\n"},
            "content":[{"type":"diff","path":p,"oldText":None,"newText":"from-agy\n"}]
        }}})
        emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{
            "sessionUpdate":"agent_message_chunk","content":{"type":"text","text":f"agy-ok:{model}:img={has_img}:cont={has_cont}"}
        }}})
        emit({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"end_turn","usage":{"totalTokens":500}}})
    elif m == "session/close":
        emit({"jsonrpc":"2.0","id":rid,"result":{}})
        break
"#,
    )
    .unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
    exe
}

#[tokio::test]
async fn cross_model_continuity_syncs_codex_to_antigravity_and_back_with_warm_session_reuse() {
    use crate::team::NEON;
    let dir = tempfile::tempdir().unwrap();
    let exe = mock_agy_cli(dir.path());
    let env = std::collections::BTreeMap::from([
        ("HOME".into(), dir.path().display().to_string()),
        (
            "PATH".into(),
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()),
        ),
    ]);
    let mut b = session();
    b.id = uuid::Uuid::new_v4().to_string();
    b.cwd = dir.path().to_owned();
    b.providers = crate::team::Providers::fixture(exe.clone(), exe, env);

    // 1. Seed a completed Codex (GPT) turn in the ledger.
    b.ledger.record_turn(continuity::TurnRecord {
        turn_id: "gpt-t1".into(),
        engine: continuity::EngineKind::Codex,
        model: "gpt-6.2-sol".into(),
        user_prompt: "Refactor parser.rs".into(),
        files_changed: vec![continuity::FileChangeSummary {
            path: "src/parser.rs".into(),
            kind: "edit".into(),
            detail: Some("+20 -5".into()),
        }],
        commands_run: vec![continuity::CommandSummary {
            command: "cargo test parser".into(),
            exit_code: Some(0),
            output_tail: Some("all 8 parser tests passed".into()),
        }],
        assistant_answer: "Refactored src/parser.rs and verified all tests.".into(),
        ..Default::default()
    });

    // 2. Switch to Gemini Neon -> receives `<exui_chat_continuity>` with GPT's edits & commands!
    let mut msg1 = team_request("solo-neon");
    msg1["message"]["content"] = json!("Now optimize the lexer too");
    msg1["team"] = json!({"lead":"neon","limit":1,"workers":[],"workspaceOnly":true,
        "directChat":true,"workspace":{"model":NEON,"effort":null}});
    b.enqueue(msg1);
    let mut run1 = b.team.as_ref().unwrap().run.clone();
    run1.phase = crate::team::TeamPhase::Executing;
    run1.bypass = Some("Direct".into());
    b.team_update(crate::team::Update::Finished(Ok(
        crate::team::StageOutput {
            run: run1,
            input: Value::Null,
            catalog: None,
        },
    )))
    .await;
    assert!(b.agy_active);
    let inject1 = loop {
        let ev = teams::next_event(&mut b).await;
        if let teams::BridgeEvent::Agy(ev) = ev {
            let effs = b.agy_event(ev).await;
            if let Some(w) = effs.into_iter().find_map(|e| match e {
                Wire(v) if v["method"] == "thread/inject_items" => Some(v),
                _ => None,
            }) {
                break w;
            }
        }
    };
    b.receive(&json!({"id": inject1["id"], "result": {}}).to_string())
        .await
        .unwrap();
    assert!(!b.agy_active);

    // 3. Switch Gemini Neon -> Claude Opus on the SAME live `agy` process (same PID & sessionId, NO duplicate continuity!).
    let mut msg2 = team_request("solo-claude");
    msg2["message"]["content"] = json!("Add unit tests for the lexer");
    msg2["team"] = json!({"lead":"neon","limit":1,"workers":[],"workspaceOnly":true,
        "directChat":true,"workspace":{"model":"claude-opus-5-5-high","effort":null}});
    b.enqueue(msg2);
    let mut run2 = b.team.as_ref().unwrap().run.clone();
    run2.phase = crate::team::TeamPhase::Executing;
    run2.bypass = Some("Direct".into());
    b.team_update(crate::team::Update::Finished(Ok(
        crate::team::StageOutput {
            run: run2,
            input: Value::Null,
            catalog: None,
        },
    )))
    .await;
    let inject2 = loop {
        let ev = teams::next_event(&mut b).await;
        if let teams::BridgeEvent::Agy(ev) = ev {
            let effs = b.agy_event(ev).await;
            if let Some(w) = effs.into_iter().find_map(|e| match e {
                Wire(v) if v["method"] == "thread/inject_items" => Some(v),
                _ => None,
            }) {
                break w;
            }
        }
    };
    b.receive(&json!({"id": inject2["id"], "result": {}}).to_string())
        .await
        .unwrap();

    let prompts: Vec<Value> = std::fs::read_to_string(dir.path().join("agy-prompts.jsonl"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(prompts.len(), 2);
    assert_eq!(
        prompts[0]["pid"], prompts[1]["pid"],
        "Gemini->Claude must reuse one live agy process"
    );
    assert_eq!(
        prompts[0]["sid"], prompts[1]["sid"],
        "Gemini->Claude must reuse one ACP session"
    );
    assert_eq!(prompts[0]["has_cont"], true);
    assert!(
        prompts[0]["text"]
            .as_str()
            .unwrap()
            .contains("src/parser.rs")
    );
    assert!(
        prompts[0]["text"]
            .as_str()
            .unwrap()
            .contains("cargo test parser")
    );
    assert_eq!(
        prompts[1]["has_cont"], false,
        "Warm ACP session already has native history"
    );
    assert_eq!(prompts[1]["model"], "claude-opus-5-5-high");

    // 4. Switch back to Codex (GPT) -> receives `<exui_chat_continuity>` with Antigravity's file edits!
    let gpt_turn = b.enqueue(
        json!({"type":"user","uuid":"back-gpt","message":{"content":"Now commit everything"}}),
    );
    let turn_start = gpt_turn
        .iter()
        .find_map(|e| match e {
            Wire(v) if v["method"] == "turn/start" => Some(v),
            _ => None,
        })
        .unwrap();
    let cont_val = turn_start["params"]["additionalContext"]["exui_chat_continuity"]["value"]
        .as_str()
        .unwrap();
    assert!(cont_val.contains("agy-note.txt"), "{cont_val}");
    assert!(cont_val.contains("claude-opus-5-5-high"), "{cont_val}");
    assert!(cont_val.contains("gemini-4-neon-xhigh"), "{cont_val}");
    b.shutdown().await;
}

#[tokio::test]
async fn interrupt_cancels_active_native_antigravity_turn_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let exe = mock_agy_cli(dir.path());
    let env = std::collections::BTreeMap::from([
        ("HOME".into(), dir.path().display().to_string()),
        (
            "PATH".into(),
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()),
        ),
    ]);
    let mut b = session();
    b.id = uuid::Uuid::new_v4().to_string();
    b.cwd = dir.path().to_owned();
    b.providers = crate::team::Providers::fixture(exe.clone(), exe, env);

    let mut msg = team_request("cancel-me");
    msg["message"]["content"] = json!("WAIT_CANCEL");
    b.enqueue(msg);
    let mut run = b.team.as_ref().unwrap().run.clone();
    run.phase = crate::team::TeamPhase::Executing;
    run.bypass = Some("Direct".into());
    b.team_update(crate::team::Update::Finished(Ok(
        crate::team::StageOutput {
            run,
            input: Value::Null,
            catalog: None,
        },
    )))
    .await;
    assert!(b.agy_active);

    // Wait for first streamed chunk, then interrupt via ExUI control request.
    loop {
        if let teams::BridgeEvent::Agy(ev) = teams::next_event(&mut b).await {
            let effs = b.agy_event(ev).await;
            if effs
                .iter()
                .any(|e| matches!(e, Ui(v) if v["type"] == "stream_event"))
            {
                break;
            }
        }
    }
    b.control("stop", &json!({"subtype":"interrupt","cancel_queued":true}))
        .await;
    let inject = loop {
        if let teams::BridgeEvent::Agy(ev) = teams::next_event(&mut b).await {
            let effs = b.agy_event(ev).await;
            if let Some(w) = effs.into_iter().find_map(|e| match e {
                Wire(v) if v["method"] == "thread/inject_items" => Some(v),
                _ => None,
            }) {
                break w;
            }
        }
    };
    let done = b
        .receive(&json!({"id": inject["id"], "result": {}}).to_string())
        .await
        .unwrap();
    assert!(
        done.iter()
            .any(|e| matches!(e, Effect::Team(r) if r.phase == crate::team::TeamPhase::Stopped))
    );
    assert!(!b.busy_for_update());
    b.shutdown().await;
}

#[tokio::test]
async fn team_executor_is_per_message_and_does_not_inherit_astra() {
    let mut b = session();
    let dir = tempfile::tempdir().unwrap();
    b.cwd = dir.path().to_owned();
    b.settings.model = crate::team::ASTRA.into();
    b.settings.effort = Some("ultra".into());
    b.settings.mode = "plan".into();
    b.models.extend([
        json!({"value":"gpt-6.2-sol","supportedEffortLevels":["low","medium"]}),
        json!({"value":crate::team::ASTRA,"supportedEffortLevels":["high","xhigh","ultra"]}),
    ]);
    for (id, model, effort) in [
        ("legacy", "gpt-6.2-sol", "medium"),
        ("hard", crate::team::ASTRA, "xhigh"),
        ("again", "gpt-6.2-sol", "medium"),
    ] {
        let mut message = team_request(id);
        message["message"]["content"] = json!("thanks");
        message["team"]["workspace"] = json!({"model":model,"effort":effort});
        b.enqueue(message);
        let mut bridge = Some(b);
        let update = teams::next_team(&mut bridge).await;
        b = bridge.unwrap();
        let effects = b.team_update(update).await;
        let params = effects
            .iter()
            .find_map(|effect| match effect {
                Wire(v) if v["method"] == "turn/start" => Some(&v["params"]),
                _ => None,
            })
            .unwrap();
        assert_eq!(params["model"], model);
        assert_eq!(params["effort"], effort);
        let collaboration = &params["collaborationMode"];
        assert_eq!(collaboration["settings"]["model"], model);
        assert_eq!(collaboration["settings"]["reasoning_effort"], effort);
        assert_eq!(collaboration["mode"], "plan");
        assert_eq!(b.team.as_ref().unwrap().run.executor, model);
        b.team_exit(true).await;
    }
    assert_eq!(b.settings.model, crate::team::ASTRA);
    assert_eq!(b.settings.effort.as_deref(), Some("ultra"));
}

async fn activate_team(b: &mut Bridge) -> tempfile::TempDir {
    activate_team_with_executor(b, crate::team::SOL, "medium").await
}

async fn activate_team_with_executor(
    b: &mut Bridge,
    model: &str,
    effort: &str,
) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    b.cwd = dir.path().to_owned();
    let mut request = team_request("team-client");
    request["team"]["workspace"] = json!({"model":model,"effort":effort});
    b.enqueue(request);
    let mut run = b.team.as_ref().unwrap().run.clone();
    run.phase = crate::team::TeamPhase::Executing;
    let out = b
        .team_update(crate::team::Update::Finished(Ok(
            crate::team::StageOutput {
                run,
                input: json!({"request":"Plan the example"}),
                catalog: None,
            },
        )))
        .await;
    let request = out
        .iter()
        .find_map(|e| match e {
            Wire(v) if v["method"] == "turn/start" => Some(v),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        request["params"]["additionalContext"]["exui_reports"]["kind"],
        "untrusted"
    );
    assert_eq!(
        request["params"]["additionalContext"]["exui_reports"]["name"],
        "exui_specialist_reports"
    );
    b.receive(&json!({"id":request["id"],"result":{"turn":{"id":"t"}}}).to_string())
        .await
        .unwrap();
    assert!(b.busy_for_update());
    dir
}

#[tokio::test]
async fn interrupt_wins_over_late_plan_and_clears_solo_context() {
    let mut b = session();
    b.settings.mode = "plan".into();
    let _dir = activate_team(&mut b).await;
    b.receive(r#"{"method":"item/completed","params":{"turnId":"t","item":{"type":"plan","id":"p","text":"Plan"}}}"#).await.unwrap();
    let mut priority = team_request("next");
    priority["priority"] = json!("now");
    let queued = b.enqueue(priority);
    assert!(!queued.iter().any(|e| matches!(e, Wire(_))));
    assert_eq!(b.queue.len(), 1);
    b.control(
        "cancel",
        &json!({"subtype":"interrupt","cancel_queued":true}),
    )
    .await;
    let out = b
        .receive(r#"{"method":"turn/completed","params":{"turn":{"id":"t","status":"completed"}}}"#)
        .await
        .unwrap();
    assert!(
        out.iter()
            .any(|e| matches!(e,Effect::Team(r) if r.phase==crate::team::TeamPhase::Stopped))
    );
    assert!(
        !out.iter()
            .any(|e| matches!(e,Ui(v) if v["type"]=="control_request"))
    );
    assert!(b.pending.is_empty() && b.queue.is_empty() && !b.busy_for_update());
    let solo =
        b.enqueue(json!({"type":"user","uuid":"b","message":{"content":"Continue directly"}}));
    assert!(
        solo.iter()
            .any(|e| matches!(e,Wire(v) if v["params"]["additionalContext"]==json!({})))
    );
}

#[tokio::test]
async fn failed_team_start_and_exit_release_the_message_and_queue() {
    for lost in [false, true] {
        let mut b = session();
        let mut message = team_request("first");
        message["message"]["content"] = json!("full text ".repeat(500));
        b.enqueue(message);
        assert!(b.busy_for_update());
        let out = if lost {
            b.team_exit(false).await
        } else {
            b.team_update(crate::team::Update::Finished(Err(anyhow::anyhow!(
                "no provider"
            ))))
            .await
        };
        assert!(
            out.iter().any(
                |e| matches!(e,Ui(v) if v["state"]=="cancelled" && v["command_uuid"]=="first")
            )
        );
        assert!(out.iter().any(|e|matches!(e,Effect::Team(r) if r.phase==crate::team::TeamPhase::Failed && r.prompt.len()==5000)));
        assert!(!b.busy_for_update());
    }
}

#[tokio::test]
async fn team_does_not_review_a_partial_message_or_commentary() {
    let mut b = session();
    let _dir = activate_team(&mut b).await;
    for phase in ["commentary", "partial_answer"] {
        b.receive(&json!({"method":"item/completed","params":{"turnId":"t","item":{"type":"agentMessage","phase":phase,"id":phase,"text":"In progress"}}}).to_string()).await.unwrap();
    }
    assert!(b.team.as_ref().unwrap().run.message_id.is_none());
    let out = b
        .receive(r#"{"method":"turn/completed","params":{"turn":{"id":"t","status":"completed"}}}"#)
        .await
        .unwrap();
    assert!(
        out.iter()
            .any(|e| matches!(e,Effect::Team(r) if r.phase==crate::team::TeamPhase::Partial))
    );
    assert!(!b.busy_for_update());
}

#[tokio::test]
async fn streams_native_frames_with_distinct_turn_and_message_ids() {
    let mut b = session();
    let mut ui = vec![];
    for line in include_str!("../../../../../fixtures/codex/0.179.0/basic.jsonl").lines() {
        for e in b.receive(line).await.unwrap() {
            if let Ui(m) = e {
                ui.push(m);
            }
        }
    }
    assert!(
        ui.iter()
            .any(|m| m["type"] == "user" && m["uuid"] == "turn" && m["clientUuid"] == "prompt")
    );
    assert!(ui.iter().any(|m| m["event"]["delta"]["text"] == "hello"));
    assert!(
        ui.iter()
            .any(|m| m["type"] == "assistant" && m["uuid"] == "msg")
    );
    assert_eq!(ui.last().unwrap()["is_error"], false);
    assert!(b.active.is_none());
    assert!(b.receive("not json").await.is_err());
    assert!(b.receive("{}").await.is_err());
}
#[tokio::test]
async fn decisions_use_server_request_and_only_once() {
    let mut b = session();
    let req = json!({"id":42,"method":"item/commandExecution/requestApproval","params":{"threadId":"thread","itemId":"cmd","command":"echo hi","proposedExecpolicyAmendment":["echo","hi"]}});
    let out = b.receive(&req.to_string()).await.unwrap();
    assert!(matches!(&out[0],Ui(m) if m["request"]["tool_name"]=="Bash"));
    let deny = json!({"request_id":"rpc:42","response":{"behavior":"deny"}});
    let out = b.answer(&deny).await;
    assert!(matches!(&out[0],Wire(m) if m["result"]["decision"]=="decline"&&m["id"]==42));
    assert!(matches!(b.answer(&deny).await[0], Error(_)));
    b.request(req);
    let out=b.answer(&json!({"request_id":"rpc:42","response":{"behavior":"allow","updatedPermissions":[{"rule":"bogus"}]}})).await;
    assert!(
        matches!(&out[0],Wire(m) if m["result"]["decision"]["acceptWithExecpolicyAmendment"]["execpolicy_amendment"]==json!(["echo","hi"]))
    );
    let unknown = b
        .receive(r#"{"method":"future/tool","id":"x","params":{"threadId":"thread"}}"#)
        .await
        .unwrap();
    assert!(matches!(&unknown[0],Wire(m) if m["error"]["code"]==-32601));
}
#[tokio::test]
async fn queued_message_never_runs_after_interrupt() {
    let mut b = session();
    let message = |uuid: &str| json!({"type":"user","uuid":uuid,"message":{"content":"test"}});
    let start = b.enqueue(message("a"));
    assert!(
        matches!(&start[0],Wire(m) if m["method"]=="turn/start"&&m["params"]["sandboxPolicy"]["type"]=="workspaceWrite"&&m["params"]["approvalPolicy"]=="on-request")
    );
    b.enqueue(message("b"));
    assert_eq!(b.queue.len(), 1);
    b.control("stop", &json!({"subtype":"interrupt","cancel_queued":true}))
        .await;
    let effects = b
        .receive(r#"{"method":"turn/started","params":{"turn":{"id":"t"}}}"#)
        .await
        .unwrap();
    assert!(
        effects
            .iter()
            .any(|e| matches!(e,Wire(m) if m["method"]=="turn/interrupt"))
    );
    assert!(b.queue.is_empty());
    let out = b
        .receive(
            r#"{"method":"turn/completed","params":{"turn":{"id":"t","status":"interrupted"}}}"#,
        )
        .await
        .unwrap();
    assert!(!out.iter().any(|e| matches!(e, Wire(_))));
}

#[tokio::test]
async fn update_waits_for_internal_follow_up_after_plan_approval() {
    let mut b = session();
    assert!(!b.busy_for_update());
    b.pending
        .insert("plan:a".into(), json!({"method":"plan","toolId":"tool"}));
    assert!(b.busy_for_update());
    let out = b
        .answer(&json!({"request_id":"plan:a","response":{"behavior":"allow"}}))
        .await;
    assert!(
        out.iter()
            .any(|e| matches!(e, Wire(m) if m["method"] == "turn/start"))
    );
    assert!(b.pending.is_empty() && b.active.is_none());
    assert!(b.busy_for_update());
}

#[tokio::test]
async fn approved_team_plan_keeps_the_explicit_executor_independent_of_solo() {
    check_plan_executor(crate::team::ASTRA, crate::team::SOL, "medium").await;
    check_plan_executor(crate::team::SOL, crate::team::ASTRA, "ultra").await;
}

async fn check_plan_executor(solo: &str, model: &str, effort: &str) {
    let mut b = session();
    b.settings.mode = "plan".into();
    b.settings.model = solo.into();
    b.models
        .push(json!({"value":model,"supportedEffortLevels":[effort]}));
    let _dir = activate_team_with_executor(&mut b, model, effort).await;
    b.receive(r#"{"method":"item/completed","params":{"turnId":"t","item":{"type":"plan","id":"p","text":"Plan"}}}"#).await.unwrap();
    b.receive(r#"{"method":"turn/completed","params":{"turn":{"id":"t","status":"completed"}}}"#)
        .await
        .unwrap();
    b.answer(&json!({"request_id":"plan:t","response":{"behavior":"allow"}}))
        .await;
    let mut bridge = Some(b);
    let update = teams::next_team(&mut bridge).await;
    let mut b = bridge.unwrap();
    let out = b.team_update(update).await;
    let run = &b.team.as_ref().unwrap().run;
    assert!(run.bypass.is_some() && run.agents.is_empty() && run.calls == Some(0));
    let params = out
        .iter()
        .find_map(|e| match e {
            Wire(m) if m["method"] == "turn/start" => Some(&m["params"]),
            _ => None,
        })
        .unwrap();
    assert_eq!(params["model"], model);
    assert_eq!(params["effort"], effort);
    let settings = &params["collaborationMode"]["settings"];
    assert_eq!(settings["model"], model);
    assert_eq!(settings["reasoning_effort"], effort);
    assert_eq!(params["additionalContext"], json!({}));
    assert_eq!(b.settings.model, solo);
}
#[tokio::test]
async fn reads_question_by_id_and_avoids_mixing_questions() {
    let mut b = session();
    b.request(json!({"id":"q","method":"item/tool/requestUserInput","params":{"questions":[{"id":"first","question":"Name?"},{"id":"last","question":"Name?"}]}}));
    let out=b.answer(&json!({"request_id":"rpc:\"q\"","response":{"behavior":"allow","updatedInput":{"answers":{"first":"A","last":"B"}}}})).await;
    assert!(
        matches!(&out[0],Wire(m) if m["result"]["answers"]["first"]["answers"]==json!(["A"])&&m["result"]["answers"]["last"]["answers"]==json!(["B"]))
    );
}

#[tokio::test]
async fn settings_barrier_waits_for_the_confirmed_policy_and_fails_closed() {
    for fail in [false, true] {
        let mut b = session();
        b.settings.mode = "bypassPermissions".into();
        let out = b
            .control(
                "mode",
                &json!({"subtype":"set_permission_mode","mode":"dontAsk"}),
            )
            .await;
        let Wire(frame) = &out[0] else {
            panic!("missing update")
        };
        let out =
            b.enqueue(json!({"type":"user","uuid":"prompt","message":{"content":"follow-up"}}));
        assert!(!out.iter().any(|e| matches!(e, Wire(_))));
        let response = if fail {
            json!({"id":frame["id"],"error":{"message":"denied"}})
        } else {
            json!({"id":frame["id"],"result":{}})
        };
        let out = b.receive(&response.to_string()).await.unwrap();
        if fail {
            assert!(
                out.iter()
                    .any(|e| matches!(e,Error(m) if m.contains("follow-up")))
            );
            assert!(!out.iter().any(|e| matches!(e, Wire(_))));
        } else {
            assert!(
                out.iter().any(
                    |e| matches!(e,Wire(m) if m["params"]["sandboxPolicy"]["type"]=="readOnly")
                )
            );
        }
    }
}

#[tokio::test]
async fn denial_steers_the_current_turn_without_starting_another() {
    let mut b = session();
    b.active = Some("turn".into());
    b.request(json!({"id":7,"method":"item/commandExecution/requestApproval","params":{}}));
    let out = b
        .answer(
            &json!({"request_id":"rpc:7","response":{"behavior":"deny","message":"Do nothing"}}),
        )
        .await;
    assert!(matches!(&out[0],Wire(m) if m["result"]["decision"]=="decline"));
    assert!(
        matches!(&out[1],Wire(m) if m["method"]=="turn/steer" && m["params"]["expectedTurnId"]=="turn" && m["params"]["input"][0]["text"]=="Do nothing")
    );
    assert!(b.queue.is_empty());
}

#[test]
fn effort_ids_are_checked_against_the_selected_model() {
    let b = session();
    for value in ["xhigh", "max", "ultra", "persistent", "future-2"] {
        assert!(
            crate::claude::LaunchOptions {
                effort: Some(value.into()),
                ..Default::default()
            }
            .validate()
            .is_ok()
        );
    }
    for value in ["", "--help", "\n", "high ", "Ultra", &"x".repeat(65)] {
        assert!(
            crate::claude::LaunchOptions {
                effort: Some(value.into()),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
    assert!(check_effort(&b.models, "model", "ultra").is_ok());
    assert!(check_effort(&b.models, "luna", "ultra").is_err());
    assert!(check_effort(&b.models, "luna", "max").is_ok());
}

#[tokio::test]
async fn approved_effort_is_sent_on_both_codex_settings_and_next_turn() {
    let mut b = session();
    for invalid in [json!("unknown"), json!(3), json!("--invalid")] {
        let out = b
            .control("bad", &json!({"subtype":"set_effort","effort":invalid}))
            .await;
        assert!(matches!(&out[0],Ui(v) if v["response"]["subtype"]=="error"));
    }
    let out = b
        .control("edit", &json!({"subtype":"set_effort","effort":"ultra"}))
        .await;
    let Wire(frame) = &out[0] else {
        panic!("missing update")
    };
    assert_eq!(frame["method"], "thread/settings/update");
    assert_eq!(frame["params"]["effort"], "ultra");
    assert_eq!(
        frame["params"]["collaborationMode"]["settings"]["reasoning_effort"],
        "ultra"
    );
    assert!(b.settings.effort.is_none());
    let pending = b.enqueue(json!({"type":"user","uuid":"prompt","message":{"content":"check"}}));
    assert!(!pending.iter().any(|m| matches!(m, Wire(_))));
    let out = b
        .receive(&json!({"id":frame["id"],"result":{}}).to_string())
        .await
        .unwrap();
    assert!(
        out.iter()
            .any(|m| matches!(m,Ui(v) if v["subtype"]=="init" && v["effort"]=="ultra"))
    );
    assert!(out.iter().any(|m|matches!(m,Wire(v) if v["method"]=="turn/start" && v["params"]["effort"]=="ultra" && v["params"]["collaborationMode"]["settings"]["reasoning_effort"]=="ultra")));
}

#[tokio::test]
async fn codex_quota_notifications_stay_out_of_thread_and_clear_on_logout() {
    let mut b = session();
    let feed = std::sync::Arc::new(crate::control::usage::UsageFeed::default());
    b.account_usage = feed.stream();
    let mut rx = feed.subscribe();
    let notification = json!({
        "method":"account/rateLimits/updated",
        "params":{"rateLimits":{"limitId":"codex", "primary":{"usedPercent":92}}}
    });
    assert!(
        b.receive(&notification.to_string())
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        rx.borrow_and_update()["rate_limits"]["primary"]["utilization"],
        92
    );
    assert!(b.usage.is_null());

    b.receive(r#"{"method":"account/updated","params":{"reason":"workspaceRoutingReady"}}"#)
        .await
        .unwrap();
    assert!(!rx.has_changed().unwrap());
    b.receive(r#"{"method":"account/updated","params":{"authMode":null}}"#)
        .await
        .unwrap();
    assert_eq!(rx.borrow_and_update()["rate_limits_available"], false);
    b.receive(&notification.to_string()).await.unwrap();
    assert!(!rx.has_changed().unwrap());
}
#[tokio::test]
async fn diffs_remain_bound_to_the_active_thread_and_turn() {
    let mut b = session();
    let _dir = activate_team(&mut b).await;
    for (thread, turn) in [
        ("other", "t"),
        ("thread", "earlier"),
        ("thread", ""),
        ("", "t"),
    ] {
        b.receive(&json!({"method":"turn/diff/updated","params":{"threadId":thread,"turnId":turn,"diff":"stale"}}).to_string()).await.unwrap();
        assert!(b.diff.is_none());
    }
    b.receive(r#"{"method":"turn/diff/updated","params":{"threadId":"thread","turnId":"t","diff":"current"}}"#).await.unwrap();
    assert_eq!(b.diff.as_deref(), Some("current"));
}

#[tokio::test]
async fn handoff_and_recovery_fence_an_unreviewed_workspace_answer() {
    let mut b = session();
    let _dir = activate_team(&mut b).await;
    assert!(crate::team::interrupted(&b.db, &b.id).await.unwrap());
    b.previous_team = Some(json!({"answer":"prior"}));
    b.team_response(
        "t",
        "msg",
        &json!({"message":{"content":r#"{"password":"synthetic-example"}"#}}),
    );
    b.workspace_complete(false, false, &mut vec![]).await;
    assert!(!crate::team::interrupted(&b.db, &b.id).await.unwrap());
    let raw: String =
        b.db.call(|c| {
            c.query_row(
                "SELECT value FROM kv WHERE key='team:run:thread:t'",
                [],
                |r| r.get(0),
            )
        })
        .await
        .unwrap();
    let recovered: crate::team::TeamRun = serde_json::from_str(&raw).unwrap();
    assert_eq!(recovered.phase, crate::team::TeamPhase::Partial);
    assert!(recovered.handoff.is_empty());
    b.end_team(crate::team::TeamPhase::Partial, &mut vec![])
        .await;
    assert!(b.previous_team.is_none());
}

#[tokio::test]
async fn antigravity_workspace_accepts_images_and_persists_input_image() {
    let folder = tempfile::tempdir().unwrap();
    let exe = mock_agy_cli(folder.path());
    let env = std::collections::BTreeMap::from([
        ("HOME".into(), folder.path().display().to_string()),
        (
            "PATH".into(),
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()),
        ),
    ]);
    let mut b = session();
    b.id = uuid::Uuid::new_v4().to_string();
    b.cwd = folder.path().to_owned();
    b.providers = crate::team::Providers::fixture(exe.clone(), exe, env);
    let msg = json!({
        "type": "user",
        "uuid": "img-turn",
        "message": {
            "role": "user",
            "content": [{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAAA"}}]
        },
        "team": {
            "lead": "neon",
            "limit": 1,
            "workers": [],
            "workspaceOnly": true,
            "directChat": true,
            "workspace": {"model": crate::team::NEON, "effort": null}
        }
    });
    let effects = b.enqueue(msg);
    assert!(!effects.iter().any(|e| matches!(e, Error(_))));
    let mut run = b.team.as_ref().unwrap().run.clone();
    run.phase = crate::team::TeamPhase::Executing;
    run.bypass = Some("Direct".into());
    b.team_update(crate::team::Update::Finished(Ok(
        crate::team::StageOutput {
            run,
            input: Value::Null,
            catalog: None,
        },
    )))
    .await;
    let inject = loop {
        if let teams::BridgeEvent::Agy(ev) = teams::next_event(&mut b).await {
            let effs = b.agy_event(ev).await;
            if let Some(w) = effs.into_iter().find_map(|e| match e {
                Wire(v) if v["method"] == "thread/inject_items" => Some(v),
                _ => None,
            }) {
                break w;
            }
        }
    };
    let content = &inject["params"]["items"][0]["content"];
    assert_eq!(content[0]["type"], "input_image");
    assert_eq!(content[0]["image_url"], "data:image/png;base64,AAAA");
    let assistant = inject["params"]["items"][1]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(assistant.contains("img=True"), "{assistant}");
    b.shutdown().await;
}

#[tokio::test]
async fn solo_chats_do_not_hold_or_block_on_team_writer_leases() {
    let root = tempfile::tempdir().unwrap();
    let parent = root.path().join("parent");
    let child = parent.join("child");
    std::fs::create_dir_all(&child).unwrap();
    let exe = mock_agy_cli(root.path());
    let env = std::collections::BTreeMap::from([
        ("HOME".into(), root.path().display().to_string()),
        (
            "PATH".into(),
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()),
        ),
    ]);

    // 1. Start a live solo Antigravity (Neon XHigh) turn in `parent/child`.
    let mut solo_child = session();
    solo_child.id = uuid::Uuid::new_v4().to_string();
    solo_child.cwd = child.clone();
    solo_child.providers = crate::team::Providers::fixture(exe.clone(), exe.clone(), env.clone());
    let msg_child = json!({
        "type": "user",
        "uuid": "solo-child-turn",
        "message": {"role": "user", "content": "WAIT_CANCEL"},
        "team": {
            "lead": "neon",
            "limit": 1,
            "workers": [],
            "workspaceOnly": true,
            "directChat": true,
            "workspace": {"model": crate::team::NEON, "effort": null}
        }
    });
    solo_child.enqueue(msg_child);
    let mut run_child = solo_child.team.as_ref().unwrap().run.clone();
    run_child.phase = crate::team::TeamPhase::Executing;
    run_child.bypass = Some("Workspace follow-up. No advisor calls.".into());
    solo_child
        .team_update(crate::team::Update::Finished(Ok(
            crate::team::StageOutput {
                run: run_child,
                input: Value::Null,
                catalog: None,
            },
        )))
        .await;
    assert!(solo_child.agy_active);
    assert!(
        !crate::team::interrupted(&solo_child.db, &solo_child.id)
            .await
            .unwrap(),
        "solo direct chats must not write team:inflight markers"
    );

    // 2. While solo Neon is active in `parent/child`, solo GPT-6.3-Astra in `parent` MUST NOT be blocked.
    let mut solo_astra = session();
    solo_astra.id = uuid::Uuid::new_v4().to_string();
    solo_astra.cwd = parent.clone();
    solo_astra.models.push(
        json!({"value": crate::team::ASTRA, "supportedEffortLevels": ["high", "xhigh", "ultra"]}),
    );
    let msg_astra = json!({
        "type": "user",
        "uuid": "solo-astra-parent",
        "message": {"role": "user", "content": "Check child status"},
        "team": {
            "lead": "neon",
            "limit": 1,
            "workers": [],
            "workspaceOnly": true,
            "directChat": true,
            "workspace": {"model": crate::team::ASTRA, "effort": "xhigh"}
        }
    });
    solo_astra.enqueue(msg_astra);
    let mut run_astra = solo_astra.team.as_ref().unwrap().run.clone();
    run_astra.phase = crate::team::TeamPhase::Executing;
    run_astra.bypass = Some("Workspace follow-up. No advisor calls.".into());
    let astra_effs = solo_astra
        .team_update(crate::team::Update::Finished(Ok(
            crate::team::StageOutput {
                run: run_astra,
                input: Value::Null,
                catalog: None,
            },
        )))
        .await;
    assert!(
        astra_effs
            .iter()
            .any(|e| matches!(e, Wire(v) if v["method"] == "turn/start" && v["params"]["model"] == crate::team::ASTRA)),
        "solo GPT-6.3-Astra must not be blocked by a running solo chat: {astra_effs:?}"
    );

    // 3. A real multi-agent Team turn in `parent` also succeeds alongside solo chats,
    //    and blocks a second overlapping multi-agent Team in `parent/child` with an actionable message.
    let mut team_parent = session();
    team_parent.id = "deadbeef-0000-4000-8000-000000000001".into();
    team_parent.cwd = parent.clone();
    let mut req_parent = team_request("team-parent");
    req_parent["team"]["workspace"] = json!({"model": crate::team::SOL, "effort": "medium"});
    team_parent.enqueue(req_parent);
    let mut run_parent = team_parent.team.as_ref().unwrap().run.clone();
    run_parent.phase = crate::team::TeamPhase::Executing;
    let parent_effs = team_parent
        .team_update(crate::team::Update::Finished(Ok(
            crate::team::StageOutput {
                run: run_parent,
                input: json!({"request": "Plan"}),
                catalog: None,
            },
        )))
        .await;
    assert!(
        parent_effs
            .iter()
            .any(|e| matches!(e, Wire(v) if v["method"] == "turn/start"))
    );

    let mut team_child = session();
    team_child.id = uuid::Uuid::new_v4().to_string();
    team_child.cwd = child.clone();
    let mut req_child = team_request("team-child");
    req_child["team"]["workspace"] = json!({"model": crate::team::SOL, "effort": "medium"});
    team_child.enqueue(req_child);
    let mut run_team_child = team_child.team.as_ref().unwrap().run.clone();
    run_team_child.phase = crate::team::TeamPhase::Executing;
    let child_effs = team_child
        .team_update(crate::team::Update::Finished(Ok(
            crate::team::StageOutput {
                run: run_team_child,
                input: json!({"request": "Plan"}),
                catalog: None,
            },
        )))
        .await;
    let err_msg = child_effs
        .iter()
        .find_map(|e| match e {
            Error(msg) => Some(msg.as_str()),
            _ => None,
        })
        .expect("overlapping real teams must conflict");
    assert!(err_msg.contains("parent"), "{err_msg}");
    assert!(err_msg.contains("deadbeef"), "{err_msg}");

    team_parent.team_exit(true).await;
    solo_astra.shutdown().await;
    solo_child.shutdown().await;
}
