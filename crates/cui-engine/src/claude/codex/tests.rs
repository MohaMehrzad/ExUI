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
        codex_capture: None,
        steering_completion: None,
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
        include_str!("../../../../../tools/fake-claude/agy.py"),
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
            pack: None,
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
            pack: None,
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
async fn stopping_mixed_workspace_flushes_the_prompt_and_partial_answer_once() {
    let dir = tempfile::tempdir().unwrap();
    let exe = mock_agy_cli(dir.path());
    let env = std::collections::BTreeMap::from([
        ("HOME".into(), dir.path().display().to_string()),
        ("PATH".into(), std::env::var("PATH").unwrap()),
    ]);
    let mut b = session();
    b.id = uuid::Uuid::new_v4().to_string();
    b.cwd = dir.path().to_owned();
    b.providers = crate::team::Providers::fixture(exe.clone(), exe, env);
    std::fs::write(dir.path().join("write-two-and-wait"), "").unwrap();
    let mut msg = team_request("stopping");
    msg["message"]["content"] = json!("two writes");
    b.enqueue(msg);
    let mut run = b.team.as_ref().unwrap().run.clone();
    run.phase = crate::team::TeamPhase::Executing;
    run.bypass = Some("Direct".into());
    b.team_update(crate::team::Update::Finished(Ok(
        crate::team::StageOutput {
            pack: None,
            run,
            input: Value::Null,
            catalog: None,
        },
    )))
    .await;
    let turn = b.active.clone().unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(4), async {
        loop {
            let teams::BridgeEvent::Agy(ev) = teams::next_event(&mut b).await else {
                panic!("no workspace")
            };
            let effects = b.agy_event(ev).await;
            if effects
                .iter()
                .any(|e| matches!(e,Ui(row) if row["message"]["content"][0]["type"]=="tool_result"))
            {
                break;
            }
        }
    })
    .await
    .unwrap();
    assert!(
        b.db.kv_get(&format!("team:edits:{}:{turn}", b.id))
            .await
            .unwrap()
            .is_some()
    );
    b.queue.push_back(team_request("never-run"));
    b.control("end", &json!({"subtype":"interrupt","cancel_queued":true}))
        .await;
    let effects = b.finish_agy_for_stop().await.unwrap();
    assert!(b.finish_agy_for_stop().await.is_none());
    let wire: Vec<_> = effects
        .iter()
        .filter_map(|e| match e {
            Wire(v) => Some(v),
            _ => None,
        })
        .collect();
    assert_eq!(wire.len(), 1);
    let inject = wire[0];
    assert_eq!(inject["method"], "thread/inject_items");
    assert_eq!(
        inject["params"]["items"][0]["content"][0]["text"],
        "two writes"
    );
    assert_eq!(
        inject["params"]["items"][1]["content"][0]["text"],
        "two edits finished"
    );
    b.receive(&json!({"id":inject["id"],"result":{}}).to_string())
        .await
        .unwrap();
    let preview = rewind::apply(&b.db, &b.id, dir.path(), &turn, true, "")
        .await
        .unwrap();
    assert_eq!(preview["filesChanged"].as_array().unwrap().len(), 2);
    assert_eq!(b.ledger.entries.len(), 1);
    assert!(b.ledger.entries[0].incomplete && !b.busy_for_update());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("agy-prompts.jsonl"))
            .unwrap()
            .lines()
            .count(),
        1
    );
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
            pack: None,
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
                pack: None,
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
    assert!(matches!(
        b.answer(&deny).await[0],
        Effect::AnswerRejected(_)
    ));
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
    b.codex_capture = Some(CodexTurnCapture {
        user_prompt: "start".into(),
        ..Default::default()
    });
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
    let Wire(steer) = &out[1] else { panic!() };
    b.receive(&json!({"id":steer["id"], "result":{"turnId":"turn"}}).to_string())
        .await
        .unwrap();
    b.receive(
        r#"{"method":"turn/completed","params":{"turn":{"id":"turn","status":"completed"}}}"#,
    )
    .await
    .unwrap();
    assert!(b.ledger.entries[0].user_prompt.contains("Do nothing"));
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
async fn native_effort_refresh_checks_paged_catalog_and_holds_queued_turns() {
    for requested in ["high", "unknown"] {
        let mut b = session();
        b.settings.model = crate::team::SOL.into();
        b.models = vec![json!({"value":crate::team::SOL,"supportedEffortLevels":["medium"]})];
        let out = b
            .control(
                "change",
                &json!({"subtype":"set_effort","effort":requested}),
            )
            .await;
        let Wire(list) = &out[0] else { panic!() };
        assert_eq!(list["method"], "model/list");
        assert!(b.changing_settings());
        let queued = b.enqueue(json!({"type":"user","uuid":"next","message":{"content":"next"}}));
        assert!(!queued.iter().any(|e| matches!(e, Wire(_))));
        let out = b
            .receive(&json!({"id":list["id"],"result":{"data":[],"nextCursor":"more"}}).to_string())
            .await
            .unwrap();
        let Wire(page) = &out[0] else { panic!() };
        assert_eq!(page["params"]["cursor"], "more");
        let out=b.receive(&json!({"id":page["id"],"result":{"data":[{"model":crate::team::SOL,"supportedReasoningEfforts":[{"reasoningEffort":"high"}]}]}}).to_string()).await.unwrap();
        if requested == "high" {
            let Wire(request) = &out[0] else { panic!() };
            assert_eq!(request["method"], "thread/settings/update");
            assert_eq!(request["params"]["effort"], "high");
            assert!(b.changing_settings());
            let sent = b
                .receive(&json!({"id":request["id"],"result":{}}).to_string())
                .await
                .unwrap();
            assert!(sent.iter().any(|e| matches!(e,Wire(m) if m["method"]=="turn/start" && m["params"]["effort"]=="high")));
        } else {
            assert!(
                out.iter()
                    .any(|e| matches!(e,Ui(v) if v["response"]["subtype"]=="error"))
            );
            assert!(!out.iter().any(|e| matches!(e, Wire(_))));
            assert!(b.settings.effort.is_none());
        }
        assert!(b.queue.is_empty() && !b.changing_settings());
    }
}

#[tokio::test]
async fn approved_effort_is_sent_on_both_codex_settings_and_next_turn() {
    let mut b = session();
    for invalid in [json!(""), json!(3), json!("--invalid")] {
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
            pack: None,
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
                pack: None,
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
                pack: None,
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
                pack: None,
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
                pack: None,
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

#[tokio::test]
async fn queued_workspace_keeps_effort_on_both_native_fields_after_switch() {
    let mut b = session();
    let dir = tempfile::tempdir().unwrap();
    b.cwd = dir.path().to_owned();
    let model = crate::team::ASTRA;
    b.models
        .push(json!({"value":model,"supportedEffortLevels":["xhigh","ultra"]}));
    b.active = Some("prior".into());
    let mut msg = team_request("queued");
    msg["message"]["content"] = json!("thanks");
    msg["team"]["workspace"] = json!({"model":model,"effort":"ultra"});
    b.enqueue(msg);
    assert_eq!(b.queue.len(), 1);
    b.settings.model = crate::team::SOL.into();
    b.settings.effort = Some("low".into());
    b.active = None;
    b.next_queued();
    let mut bridge = Some(b);
    let update = teams::next_team(&mut bridge).await;
    let mut b = bridge.unwrap();
    let out = b.team_update(update).await;
    let p = out
        .iter()
        .find_map(|e| match e {
            Wire(m) if m["method"] == "turn/start" => Some(&m["params"]),
            _ => None,
        })
        .expect("queued turn reached the native API");
    assert_eq!(p["model"], model);
    assert_eq!(p["effort"], "ultra");
    assert_eq!(
        p["collaborationMode"]["settings"]["reasoning_effort"],
        "ultra"
    );
    b.shutdown().await;
}

#[tokio::test]
async fn permission_switch_refusal_disconnects_peer_and_prevents_plan_launch() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    let exe = mock_agy_cli(cwd);
    let env = std::collections::BTreeMap::from([
        ("HOME".into(), cwd.display().to_string()),
        ("PATH".into(), std::env::var("PATH").unwrap()),
    ]);
    let mut b = session();
    b.cwd = cwd.into();
    b.providers = crate::team::Providers::fixture(cwd.join("absent"), exe.clone(), env.clone());
    b.settings.mode = "bypassPermissions".into();
    b.agy = Some(
        agy::AgyRuntime::connect(agy::AgyConnectOptions {
            bin: &exe,
            env: &env,
            cwd,
            model: crate::team::NEON,
            mode: &b.settings.mode,
            add_dirs: &[],
            resume_session_id: None,
        })
        .await
        .unwrap(),
    );
    std::fs::write(cwd.join("deny-mode-change"), "").unwrap();
    b.pending
        .insert("plan:1".into(), json!({"method":"plan","toolId":"tool"}));
    let effects = b
        .answer(&json!({"request_id":"plan:1","response":{"behavior":"allow"}}))
        .await;
    assert!(matches!(&effects[..], [Effect::AnswerRejected(_)]));
    assert!(b.pending.contains_key("plan:1"));
    assert_eq!(b.settings.mode, "bypassPermissions");
    b.pending.clear();
    b.queue.push_back(team_request("queued"));
    b.requests.insert(
        "mode".into(),
        Request::Settings(
            "request".into(),
            Settings {
                mode: "default".into(),
                ..b.settings.clone()
            },
        ),
    );
    let effects = b
        .receive(&json!({"id":"mode","result":{}}).to_string())
        .await
        .unwrap();
    assert!(
        effects
            .iter()
            .any(|e| matches!(e,Ui(v) if v["response"]["subtype"]=="error"))
    );
    assert!(b.agy.is_none() && b.queue.is_empty());
    assert_eq!(b.settings.mode, "default");
    assert!(!cwd.join("agy-prompts.jsonl").exists());
}

#[tokio::test]
async fn mcp_form_keeps_invalid_answers_pending_and_omits_blank_optional_fields() {
    let mut b = session();
    let schema = json!({"type":"object","properties":{
        "name":{"type":"string","pattern":"^[a-z]+$","minLength":2},
        "amount":{"type":"integer","minimum":0,"maximum":20},
        "delivery":{"type":"string","oneOf":[{"title":"Today","const":"now"}]},
        "tags":{"type":"array","minItems":1,"maxItems":2,"items":{"type":"string","enum":["a","b,c"]}},
        "expires":{"type":"string","format":"date"},
        "discount":{"type":"number"},
        "confirm":{"type":"boolean"}},
        "required":["name"]});
    let req = json!({"id":77,"method":"mcpServer/elicitation/request","params":{"requestedSchema":schema}});
    let answers = |a: Value| json!({"request_id":"rpc:77","response":{"behavior":"allow","updatedInput":{"answers":a}}});
    let event = b.request(req.clone());
    let Ui(v) = &event[0] else { panic!() };
    let fields = &v["request"]["input"]["questions"];
    assert_eq!(fields[0]["required"], true);
    assert_eq!(fields[1]["required"], false);
    assert_eq!(fields[1]["fieldType"], "integer");
    assert_eq!(fields[2]["options"][0]["value"], "now");
    for bad in [
        json!({}),
        json!({"name":"AA"}),
        json!({"name":"ab","amount":"abc"}),
        json!({"name":"ab","amount":"4.5"}),
        json!({"name":"ab","amount":"-1"}),
        json!({"name":"ab","delivery":"Today"}),
        json!({"name":"ab","tags":["a","other"]}),
        json!({"name":"ab","discount":"1e9999"}),
        json!({"name":"ab","expires":"2025-02-29"}),
        json!({"name":"ab","confirm":"yes"}),
    ] {
        let response = b.answer(&answers(bad)).await;
        assert!(
            matches!(&response[..], [Effect::AnswerRejected(_)]),
            "{response:?}"
        );
        assert!(b.pending.contains_key("rpc:77"));
    }
    let response = b
        .answer(&answers(json!({"name":"ok","amount":"","forged":"no"})))
        .await;
    assert!(
        matches!(&response[..],[Wire(v)] if v["result"]["action"]=="accept" && v["result"]["content"]==json!({"name":"ok"}))
    );
    assert!(b.pending.is_empty());
    b.request(req.clone());
    let response=b.answer(&answers(json!({"name":"ok","amount":"17","discount":"2.5","delivery":"now","tags":["b,c"],"confirm":"false","expires":"2024-02-29"}))).await;
    assert!(matches!(&response[..],[Wire(v)] if v["result"]["content"]==
        json!({"name":"ok","amount":17,"discount":2.5,"delivery":"now","tags":["b,c"],"confirm":false,"expires":"2024-02-29"})));
    b.request(req);
    let response = b
        .answer(&json!({"request_id":"rpc:77","response":{"behavior":"deny"}}))
        .await;
    assert!(matches!(&response[..],[Wire(v)] if v["result"]["action"]=="decline"));
}

#[tokio::test]
async fn solo_messages_and_tool_output_stay_out_of_real_planner_requests() {
    use crate::team::{self, Update};
    let (dir, providers) = team::tests::fixtures();
    let mut b = session();
    b.providers = providers;
    b.cwd = dir.path().join("workspace");
    std::fs::create_dir_all(&b.cwd).unwrap();
    b.models = vec![json!({"value":team::SOL,"supportedEffortLevels":["medium","high"]})];
    b.ledger.record_turn(continuity::TurnRecord {
        turn_id: "earlier".into(),
        model: team::SOL.into(),
        user_prompt: "PRIVATE_CANARY previous private instruction".into(),
        assistant_answer: "PRIVATE_CANARY previous private answer".into(),
        commands_run: vec![continuity::CommandSummary {
            command: "cargo test".into(),
            exit_code: Some(0),
            output_tail: Some("PRIVATE_CANARY previous stdout".into()),
        }],
        ..Default::default()
    });
    let handoff = b
        .ledger
        .build_handoff_for_antigravity(&b.cwd, None)
        .unwrap();
    assert!(
        handoff.contains("PRIVATE_CANARY"),
        "control must reach the native workspace"
    );
    let mut m = team_request("first-team");
    m["team"] = json!({"lead":"neon","limit":3,"workers":[],"workspace":{"model":team::SOL,"effort":"medium"}});
    m["message"]["content"] = json!("Investigate memory-probe");
    b.enqueue(m);
    let mut bridge = Some(b);
    let stage = loop {
        if let Update::Finished(stage) = teams::next_team(&mut bridge).await {
            break stage.unwrap();
        }
    };
    assert!(stage.input["previousTeamTurn"].is_null());
    let log = std::fs::read_to_string(dir.path().join("egress.jsonl")).unwrap();
    let packets: Vec<Value> = log
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(packets[0]["stage"], "plan");
    assert!(packets.iter().any(|p| p["stage"] == "specialist"));
    assert!(packets.iter().all(|p| p["private"] == false));
}

#[tokio::test]
async fn late_memory_withdrawal_blocks_acp_after_handshake_and_preserves_older_marker() {
    use crate::team;
    let d = tempfile::tempdir().unwrap();
    let cwd = d.path();
    let mut b = session();
    b.cwd = cwd.to_owned();
    let exe = mock_agy_cli(cwd);
    std::fs::write(cwd.join("gate-initialize"), "").unwrap();
    let env = std::collections::BTreeMap::from([
        ("HOME".into(), cwd.display().to_string()),
        ("PATH".into(), std::env::var("PATH").unwrap()),
    ]);
    b.providers = team::Providers::fixture("/no/codex".into(), exe, env);
    let db = b.db.clone();
    let marker = format!("team:inflight:{}", b.id);
    db.kv_set(&marker, "previous").await.unwrap();
    let pack = team::tests::shared_pack(&db, cwd).await;
    b.enqueue(team_request("example"));
    let mut run = b.team.as_ref().unwrap().run.clone();
    run.memory = Some(pack.ids.clone());
    run.phase = team::TeamPhase::Executing;
    let stage = team::StageOutput {
        run,
        input: json!({"projectMemory":pack.data}),
        catalog: None,
        pack: Some(Box::new(pack)),
    };
    let (_, eff) = tokio::join!(
        team::tests::withdraw_pending(&db, cwd, false),
        b.team_update(team::Update::Finished(Ok(stage)))
    );
    assert!(
        eff.iter()
            .any(|e| matches!(e,Error(v) if v.contains("sharing was withdrawn"))),
        "{eff:?}"
    );
    assert!(!cwd.join("agy-prompts.jsonl").exists());
    assert_eq!(
        db.kv_get(&marker).await.unwrap().as_deref(),
        Some("previous")
    );
    assert!(team::Writer::acquire(cwd, &[], "other").is_ok());
    b.shutdown().await;
}

#[tokio::test]
async fn plan_approval_and_revision_cannot_skip_writer_ownership() {
    for decision in [
        json!({"behavior":"allow"}),
        json!({"behavior":"deny","message":"Revise the plan."}),
    ] {
        let mut b = session();
        b.settings.mode = "plan".into();
        b.models
            .push(json!({"value":crate::team::SOL,"supportedEffortLevels":["medium"]}));
        let d = activate_team_with_executor(&mut b, crate::team::SOL, "medium").await;
        b.receive(r#"{"method":"item/completed","params":{"turnId":"t","item":{"type":"plan","id":"p","text":"Plan"}}}"#).await.unwrap();
        b.receive(
            r#"{"method":"turn/completed","params":{"turn":{"id":"t","status":"completed"}}}"#,
        )
        .await
        .unwrap();
        let sub = d.path().join("nested");
        std::fs::create_dir_all(&sub).unwrap();
        let _busy = crate::team::Writer::acquire(&sub, &[], "busy-team").unwrap();
        b.answer(&json!({"request_id":"plan:t","response":decision}))
            .await;
        let mut bridge = Some(b);
        let update = teams::next_team(&mut bridge).await;
        let effects = bridge.as_mut().unwrap().team_update(update).await;
        assert!(
            effects
                .iter()
                .any(|e| matches!(e,Error(v) if v.contains("busy-tea"))),
            "{effects:?}"
        );
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e,Wire(v) if v["method"]=="turn/start"))
        );
        assert!(bridge.unwrap().team.is_none());
    }
}

#[tokio::test]
async fn plan_and_unconfirmed_peer_save_settle_on_stop_or_expiry() {
    let mut b = session();
    b.pending
        .insert("plan:held".into(), json!({"method":"plan"}));
    b.queue.push_back(team_request("unsent"));
    let out = b.control("stop", &json!({"subtype":"interrupt"})).await;
    assert!(b.pending.is_empty() && b.queue.is_empty());
    assert!(
        out.iter()
            .any(|e| matches!(e,Ui(v) if v["type"]=="control_cancel_request"))
    );
    for stop in [true, false] {
        let mut b = session();
        b.active = Some("turn".into());
        b.requests.insert(
            "save".into(),
            Request::WorkspaceSave(
                json!({"id":"turn","status":"completed"}),
                tokio::time::Instant::now(),
            ),
        );
        b.queue.push_back(team_request("unsent"));
        let out = if stop {
            b.control("stop", &json!({"subtype":"interrupt"})).await
        } else {
            b.expire_workspace_save(false).await
        };
        assert!(
            out.iter()
                .any(|e| matches!(e,Error(v) if v.contains("not confirmed")))
        );
        assert!(
            out.iter()
                .any(|e| matches!(e,Error(v) if v.contains("Unsent follow-ups")))
        );
        assert!(!b.busy_for_update());
        assert!(
            b.receive(r#"{"id":"save","result":{}}"#)
                .await
                .unwrap()
                .is_empty()
        );
    }
}

#[tokio::test]
async fn failed_startup_catalog_can_recover_but_never_fakes_a_model_or_effort() {
    use crate::team;
    let (dir, providers) = team::tests::fixtures();
    for (model, effort, valid) in [
        (team::ASTRA, "ultra", true),
        (team::ASTRA, "xhigh", false),
        (team::SOL, "medium", false),
    ] {
        let mut b = session();
        b.models.clear();
        b.providers = providers.clone();
        b.cwd = dir.path().to_owned();
        let mut message = team_request("after-recovery");
        message["message"]["content"] = json!("thanks");
        message["team"]["workspace"] = json!({"model":model,"effort":effort});
        b.enqueue(message);
        let mut bridge = Some(b);
        let update = teams::next_team(&mut bridge).await;
        let mut b = bridge.unwrap();
        let effects = b.team_update(update).await;
        let sent = effects.iter().find_map(|effect| match effect {
            Wire(v) if v["method"] == "turn/start" => Some(&v["params"]),
            _ => None,
        });
        if valid {
            let params = sent.unwrap_or_else(|| panic!("missing refreshed turn: {effects:?}"));
            assert_eq!(params["model"], model);
            assert_eq!(params["effort"], effort);
        } else {
            assert!(sent.is_none(), "{effects:?}");
            assert!(format!("{effects:?}").contains("unavailable"));
        }
        b.team_exit(true).await;
    }
}

#[tokio::test]
async fn accepted_steering_survives_echo_and_declined_edits_do_not() {
    let mut b = session();
    let d = tempfile::tempdir().unwrap();
    b.cwd = d.path().to_owned();
    let message = |uuid: &str, msg: &str| json!({"type":"user","uuid":uuid,"priority":"now","message":{"role":"user","content":msg}});
    let start = b.enqueue(message("a", "original111"));
    let Wire(m) = &start[0] else { panic!() };
    b.receive(&json!({"id":m["id"],"result":{"turn":{"id":"initial"}}}).to_string())
        .await
        .unwrap();
    let steer = b.enqueue(message("b", "correction222"));
    let Wire(s) = &steer[0] else { panic!() };
    assert_eq!(s["method"], "turn/steer");
    b.receive(&json!({"id":s["id"],"result":{"turnId":"initial"}}).to_string())
        .await
        .unwrap();
    b.receive(r#"{"method":"item/completed","params":{"turnId":"initial","item":{"type":"userMessage","id":"second","clientId":"b","content":[{"type":"text","text":"correction222"}]}}}"#).await.unwrap();
    b.receive(r#"{"method":"item/completed","params":{"turnId":"initial","item":{"type":"fileChange","id":"fc","status":"declined","changes":[{"path":"declined777.txt","kind":{"type":"add"},"diff":"+test"}]}}}"#).await.unwrap();
    for (name, error) in [("acceptedWithoutEcho", false), ("deniedSteer", true)] {
        let next = b.enqueue(message(name, name));
        let Wire(s) = &next[0] else { panic!() };
        let res = if error {
            json!({"id":s["id"],"error":{"message":"turn no longer active"}})
        } else {
            json!({"id":s["id"],"result":{"turnId":"initial"}})
        };
        b.receive(&res.to_string()).await.unwrap();
    }
    b.receive(r#"{"method":"item/completed","params":{"turnId":"initial","item":{"type":"fileChange","id":"fc2","status":"completed","changes":[{"path":"accepted888.txt","kind":{"type":"add"},"diff":"+test"}]}}}"#).await.unwrap();
    b.receive(
        r#"{"method":"turn/completed","params":{"turn":{"id":"initial","status":"completed"}}}"#,
    )
    .await
    .unwrap();
    let handoff = b
        .ledger
        .build_handoff_for_antigravity(d.path(), None)
        .unwrap();

    assert!(handoff.contains("original111"));
    assert_eq!(handoff.matches("correction222").count(), 1);
    assert!(handoff.contains("acceptedWithoutEcho"));
    assert!(!handoff.contains("deniedSteer"));
    assert!(!handoff.contains("declined777.txt") && handoff.contains("accepted888.txt"));
}
#[tokio::test]
async fn resumed_rollout_is_included_with_or_without_intervening_gpt_turn() {
    use crate::team;
    use std::fs;
    for first_turn in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let cwd = d.path();
        let exe = mock_agy_cli(cwd);
        let env = std::collections::BTreeMap::from([
            ("HOME".into(), cwd.display().to_string()),
            ("PATH".into(), std::env::var("PATH").unwrap()),
        ]);
        let mut b = session();
        b.cwd = cwd.to_owned();
        b.providers = team::Providers::fixture("/no/codex".into(), exe, env);
        let file =
            cwd.join("rollout-2026-12-01T12-00-00-019cf147-121c-71b0-b736-20b9c504cb43.jsonl");
        let t = "019cf149-fd76-7e87-af60-447d50718b52";
        let thread = "019cf147-121c-71b0-b736-20b9c504cb43";
        let line = |kind: &str, payload: Value| {
            format!(
                "{}\n",
                json!({"timestamp":"2026-12-01T12:00:01.123Z","type":kind,"payload":payload})
            )
        };
        let mut raw = line(
            "session_meta",
            json!({"id":thread,"cwd":cwd,"source":"cli","cli_version":"0.179.0","history_mode":"paginated"}),
        );
        raw += &line("event_msg", json!({"type":"task_started","turn_id":t}));
        raw += &line(
            "turn_context",
            json!({"turn_id":t,"cwd":cwd,"model":"test-model"}),
        );
        raw += &line(
            "event_msg",
            json!({"type":"item_completed","turn_id":t,"thread_id":thread,"item":{"type":"UserMessage","id":"u","content":[{"type":"text","text":"EarlierDecision555"}]}}),
        );
        fs::write(&file, raw).unwrap();
        b.ledger = continuity::SessionLedger::restore(
            &b.db,
            continuity::Source::Resume(thread),
            &file,
            "model",
        )
        .await
        .unwrap();
        if first_turn {
            let out = b.enqueue(
                json!({"type":"user","uuid":"new","message":{"content":"NewQuestion333"}}),
            );
            let Wire(start) = &out[0] else { panic!() };
            b.receive(&json!({"id":start["id"],"result":{"turn":{"id":"other"}}}).to_string())
                .await
                .unwrap();
            b.receive(r#"{"method":"turn/completed","params":{"turn":{"id":"other","status":"completed"}}}"#).await.unwrap();
        }
        let mut msg = team_request("solo");
        msg["team"] = json!({"lead":"neon","limit":1,"workers":[],"workspaceOnly":true,"directChat":true,"workspace":{"model":team::NEON}});
        b.enqueue(msg);
        let mut run = b.team.as_ref().unwrap().run.clone();
        run.phase = team::TeamPhase::Executing;
        run.bypass = Some("Direct".into());
        b.team_update(team::Update::Finished(Ok(team::StageOutput {
            pack: None,
            run,
            input: Value::Null,
            catalog: None,
        })))
        .await;
        b.agy.take().unwrap().close().await;
        let wire = fs::read_to_string(cwd.join("agy-prompts.jsonl")).unwrap();
        assert!(wire.contains("EarlierDecision555"));
        assert_eq!(wire.contains("NewQuestion333"), first_turn);
    }
}

#[tokio::test]
async fn crossed_steer_acknowledgement_closes_once_even_for_interrupted_image_turn() {
    for mode in ["late", "echo", "timeout", "cancel"] {
        let mut b = session();
        let start=b.enqueue(json!({"type":"user","uuid":"first","message":{"content":[{"type":"image","source":{"media_type":"image/png","data":"eA=="}}]}}));
        let Wire(m) = &start[0] else { panic!() };
        b.receive(&json!({"id":m["id"],"result":{"turn":{"id":"t"}}}).to_string())
            .await
            .unwrap();
        let steer=b.enqueue(json!({"type":"user","uuid":"change","priority":"now","message":{"content":"accepted correction"}}));
        let Wire(s) = &steer[0] else { panic!() };
        let ack = json!({"id":s["id"],"result":{"turnId":"t"}}).to_string();
        if mode == "echo" {
            b.receive(r#"{"method":"item/completed","params":{"turnId":"t","item":{"type":"userMessage","id":"u","clientId":"change","content":[{"type":"text","text":"accepted correction"}]}}}"#).await.unwrap();
        }
        let mut out=b.receive(r#"{"method":"turn/completed","params":{"turn":{"id":"t","status":"interrupted"}}}"#).await.unwrap();
        if mode != "echo" {
            assert!(b.busy_for_update() && out.is_empty());
            if mode == "late" {
                out.extend(b.receive(&ack).await.unwrap());
            } else if mode == "cancel" {
                out.extend(
                    b.control("stop", &json!({"subtype":"interrupt","cancel_queued":true}))
                        .await,
                );
            } else {
                b.steering_completion.as_mut().unwrap().1 = tokio::time::Instant::now();
                out.extend(b.settle_steering(false).await);
            }
        }
        assert_eq!(
            out.iter()
                .filter(|e| matches!(e,Ui(v) if v["type"]=="result"))
                .count(),
            1,
            "{mode}"
        );
        assert!(!b.busy_for_update());
        assert!(b.receive(&ack).await.unwrap().is_empty());
        let saved = &b.ledger.entries[0];
        assert!(saved.had_images);
        assert_eq!(
            saved.user_prompt.matches("accepted correction").count(),
            usize::from(matches!(mode, "late" | "echo")),
            "{mode}"
        );
        assert!(b.requests.is_empty());
    }
}

#[tokio::test]
async fn command_outcomes_and_final_answer_match_after_native_resume() {
    let mut b = session();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("rollout.jsonl");
    let start =
        b.enqueue(json!({"type":"user","uuid":"client","message":{"content":"check files"}}));
    let Wire(m) = &start[0] else { panic!() };
    b.receive(&json!({"id":m["id"],"result":{"turn":{"id":"now"}}}).to_string())
        .await
        .unwrap();
    let mut raw = String::new();
    let event = |turn: &str, item: &Value| {
        json!({"method":"item/completed","params":{"turnId":turn,"item":item}}).to_string()
    };
    let mut items = vec![
        json!({"type":"userMessage","id":"ask","clientId":"client","content":[{"type":"text","text":"check files"}]}),
        json!({"type":"agentMessage","id":"notes","text":"obsolete draft".repeat(220),"phase":"commentary"}),
        json!({"type":"fileChange","id":"old","status":"completed","changes":[{"path":"gone.rs","kind":{"type":"delete"},"diff":"-test"}]}),
    ];
    for (status, exit) in [
        ("declined", None),
        ("failed", Some(42)),
        ("completed", Some(0)),
    ] {
        items.push(json!({"type":"commandExecution","id":status,"status":status,"exitCode":exit,"command":format!("test {status}"),"aggregatedOutput":status}));
    }
    items.push(
        json!({"type":"agentMessage","id":"answer","phase":"final_answer","text":"final answer"}),
    );
    for item in &items {
        b.receive(&event("now", item)).await.unwrap();
        raw += &format!(
            "{}\n",
            json!({"type":"event_msg","payload":{"type":"item_completed","turn_id":"now","item":item}})
        );
    }
    for item in [
        json!({"type":"agentMessage","id":"prior","phase":"final_answer","text":"stale turn"}),
        json!({"type":"fileChange","id":"prior","status":"completed","changes":[{"path":"stale","kind":{"type":"add"}}]}),
        json!({"type":"commandExecution","id":"prior","status":"completed","command":"stale"}),
    ] {
        assert!(b.receive(&event("before", &item)).await.unwrap().is_empty());
    }
    b.receive(r#"{"method":"turn/completed","params":{"turn":{"id":"now","status":"completed"}}}"#)
        .await
        .unwrap();
    std::fs::write(&file, &raw).unwrap();
    let saved = continuity::SessionLedger::restore(
        &b.db,
        continuity::Source::Resume(&b.id),
        &file,
        "model",
    )
    .await
    .unwrap();
    let active = &b.ledger.entries[0];
    assert_eq!(active.commands_run.len(), 2);
    assert_eq!(active.commands_run[0].exit_code, Some(42));
    assert_eq!(active.commands_run[1].exit_code, Some(0));
    assert_eq!(active.files_changed.len(), 1);
    assert_eq!(active.files_changed[0].kind, "delete");
    assert_eq!(active.assistant_answer, "final answer");
    assert_eq!(&saved.entries[0], active);
}

#[tokio::test]
async fn native_plan_decisions_are_bound_to_the_exact_turn_and_call_on_reload() {
    for (behavior, expected) in [("allow", "approved"), ("deny", "rejected")] {
        let mut b = session();
        b.id = uuid::Uuid::new_v4().to_string();
        b.pending
            .insert("plan:t".into(), json!({"method":"plan","toolId":"tool"}));
        let out = b
            .answer(&json!({"request_id":"plan:t","response":{"behavior":behavior}}))
            .await;
        assert!(out.iter().any(|e| matches!(e,Ui(v) if v["message"]["content"][0]["tool_use_id"]=="tool"&&(v["message"]["content"][0]["is_error"]==true)==(behavior=="deny"))));
        let mut rows = vec![];
        for (turn, id) in [("t", "tool"), ("other", "tool"), ("t", "different")] {
            rows.push(
                crate::history::codex::render(
                    &json!({"payload":{"type":"Plan","text":"draft"}}),
                    id,
                    Some(turn),
                    Some("gpt"),
                    false,
                )
                .unwrap(),
            );
        }
        crate::team::decorate(&b.db, &b.id, &mut rows)
            .await
            .unwrap();
        assert_eq!(rows[0]["planOutcome"], expected);
        assert!(rows[1]["planOutcome"].is_null() && rows[2]["planOutcome"].is_null());
    }
}
