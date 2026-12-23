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
        previous_direct: None,
        team_context: false,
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

#[tokio::test]
async fn direct_context_only_reaches_the_next_same_model_chat_message() {
    use crate::team::{self, NEON, TeamPhase};
    let mut b = session();
    b.id = uuid::Uuid::new_v4().to_string();
    let mut message = team_request("solo");
    message["team"] = json!({"lead":"neon","limit":1,"workers":[],"workspaceOnly":true,
        "directChat":true,"workspace":{"model":NEON,"effort":null}});
    b.enqueue(message);
    let turn = uuid::Uuid::new_v4().to_string();
    let id = format!("msg_exui_a_{turn}");
    let run = &mut b.team.as_mut().unwrap().run;
    run.options.validate().unwrap();
    run.bypass = Some("Direct".into());
    run.turn_id = Some(turn.clone());
    let next = run.clone();
    let answer = "reply".repeat(2000);
    b.team_response(&turn, &id, &json!({"message":{"content":answer}}));
    b.workspace_complete(false, false, &mut vec![]).await;
    assert!(b.previous_team.is_none());
    let direct = b.previous_direct.as_ref().unwrap();
    let context = direct.for_turn(&next).unwrap();
    assert_eq!(context["request"], "Plan the example");
    assert_eq!(context["answer"], team::clipped(&answer, 8000));
    let mut other = next.clone();
    other.options = other.options.direct_followup();
    assert!(direct.for_turn(&other).is_none());
    other = next.clone();
    other.executor = "claude-sonnet-5-5-medium".into();
    other.options.workspace.as_mut().unwrap().model = other.executor.clone();
    assert!(direct.for_turn(&other).is_none());

    let mut prior = next.clone();
    prior.message_id = Some(id);
    prior.handoff = "Safe".into();
    prior.finish(TeamPhase::Failed);
    assert!(teams::DirectExchange::from_run(&prior).is_none());
    prior.finish(TeamPhase::Complete);
    prior.memory = Some(vec!["private".into()]);
    assert!(teams::DirectExchange::from_run(&prior).is_none());
    prior.memory = None;
    prior.handoff = "password=withheld-example".into();
    assert!(teams::DirectExchange::from_run(&prior).is_none());
    prior.handoff = "Safe".into();
    prior.options = next.options.direct_followup();
    assert!(teams::DirectExchange::from_run(&prior).is_none());
    b.submit(json!({"uuid":"native","message":{"content":"GPT"}}), false);
    assert!(b.previous_direct.is_none());
}

#[tokio::test]
async fn default_team_executor_stops_without_submitting_to_the_solo_provider() {
    let mut b = session();
    b.settings.model = crate::team::ASTRA.into();
    let mut message = team_request("default");
    message["message"]["content"] = json!("thanks");
    b.enqueue(message);
    let run = &b.team.as_ref().unwrap().run;
    assert_eq!(run.executor, crate::team::NEON);
    assert_eq!(run.options.workspace.as_ref().unwrap().effort, None);
    let mut bridge = Some(b);
    let failure = teams::next_team(&mut bridge).await;
    let mut b = bridge.unwrap();
    let out = b.team_update(failure).await;
    assert!(
        out.iter()
            .any(|e| matches!(e,Effect::Team(r) if r.phase==crate::team::TeamPhase::Failed))
    );
    assert!(!out.iter().any(|e| matches!(e, Wire(_))));
    assert_eq!(b.settings.model, crate::team::ASTRA);
    assert!(!b.busy_for_update());
}

#[tokio::test]
async fn stop_before_antigravity_start_unsubscribes_without_replaying_the_turn() {
    let mut b = session();
    let folder = tempfile::tempdir().unwrap();
    b.cwd = folder.path().to_owned();
    b.enqueue(team_request("pending"));
    let mut run = b.team.as_ref().unwrap().run.clone();
    run.phase = crate::team::TeamPhase::Executing;
    let start = b
        .team_update(crate::team::Update::Finished(Ok(
            crate::team::StageOutput {
                run,
                input: Value::Null,
                catalog: None,
            },
        )))
        .await;
    let request = start
        .iter()
        .find_map(|e| match e {
            Wire(v) if v["method"] == "thread/start" => Some(v),
            _ => None,
        })
        .unwrap();
    let p = &request["params"];
    assert_eq!(p["model"], crate::team::NEON);
    assert_eq!(p["ephemeral"], true);
    assert_eq!(p["allowProviderModelFallback"], false);
    assert!(
        p["config"]["model_providers"][antigravity::PROVIDER]["base_url"]
            .as_str()
            .unwrap()
            .starts_with("http://127.0.0.1:")
    );
    b.control("stop", &json!({"subtype":"interrupt"})).await;
    let thread = uuid::Uuid::new_v4().to_string();
    let result = json!({"modelProvider":antigravity::PROVIDER,"model":crate::team::NEON,"cwd":b.cwd,
        "thread":{"id":thread,"ephemeral":true}});
    let effects = b
        .receive(&json!({"id":request["id"],"result":result}).to_string())
        .await
        .unwrap();
    assert!(
        matches!(effects.as_slice(),[Wire(w)] if w["method"]=="thread/unsubscribe" && w["params"]["threadId"]==thread)
    );
    assert!(!b.busy_for_update());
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
    let dir = tempfile::tempdir().unwrap();
    b.cwd = dir.path().to_owned();
    let mut request = team_request("team-client");
    request["team"]["workspace"] = json!({"model":crate::team::SOL,"effort":"medium"});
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
    let out = b.answer(&deny);
    assert!(matches!(&out[0],Wire(m) if m["result"]["decision"]=="decline"&&m["id"]==42));
    assert!(matches!(b.answer(&deny)[0], Error(_)));
    b.request(req);
    let out=b.answer(&json!({"request_id":"rpc:42","response":{"behavior":"allow","updatedPermissions":[{"rule":"bogus"}]}}));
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

#[test]
fn update_waits_for_internal_follow_up_after_plan_approval() {
    let mut b = session();
    assert!(!b.busy_for_update());
    b.pending
        .insert("plan:a".into(), json!({"method":"plan","toolId":"tool"}));
    assert!(b.busy_for_update());
    let out = b.answer(&json!({"request_id":"plan:a","response":{"behavior":"allow"}}));
    assert!(
        out.iter()
            .any(|e| matches!(e, Wire(m) if m["method"] == "turn/start"))
    );
    assert!(b.pending.is_empty() && b.active.is_none());
    assert!(b.busy_for_update());
}

#[tokio::test]
async fn approved_team_plan_cannot_reactivate_an_inherited_astra_setting() {
    let mut b = session();
    b.settings.mode = "plan".into();
    b.settings.model = crate::team::ASTRA.into();
    b.models
        .push(json!({"value":crate::team::SOL,"supportedEffortLevels":["medium"]}));
    let _dir = activate_team(&mut b).await;
    b.receive(r#"{"method":"item/completed","params":{"turnId":"t","item":{"type":"plan","id":"p","text":"Plan"}}}"#).await.unwrap();
    b.receive(r#"{"method":"turn/completed","params":{"turn":{"id":"t","status":"completed"}}}"#)
        .await
        .unwrap();
    b.answer(&json!({"request_id":"plan:t","response":{"behavior":"allow"}}));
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
    assert_eq!(params["model"], crate::team::SOL);
    assert_eq!(params["effort"], "medium");
    assert_eq!(
        params["collaborationMode"]["settings"]["model"],
        crate::team::SOL
    );
    assert_eq!(params["additionalContext"], json!({}));
    assert_eq!(b.settings.model, crate::team::ASTRA);
}
#[tokio::test]
async fn reads_question_by_id_and_avoids_mixing_questions() {
    let mut b = session();
    b.request(json!({"id":"q","method":"item/tool/requestUserInput","params":{"questions":[{"id":"first","question":"Name?"},{"id":"last","question":"Name?"}]}}));
    let out=b.answer(&json!({"request_id":"rpc:\"q\"","response":{"behavior":"allow","updatedInput":{"answers":{"first":"A","last":"B"}}}}));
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
    let out = b.answer(
        &json!({"request_id":"rpc:7","response":{"behavior":"deny","message":"Do nothing"}}),
    );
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
    let mut b = session();
    let folder = tempfile::tempdir().unwrap();
    b.cwd = folder.path().to_owned();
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
    let thread = uuid::Uuid::new_v4().to_string();
    let endpoint = b
        .team
        .as_ref()
        .unwrap()
        .workspace
        .as_ref()
        .unwrap()
        .address
        .clone();
    b.workspace_started(
        &endpoint,
        &json!({
            "modelProvider": antigravity::PROVIDER,
            "model": crate::team::NEON,
            "cwd": b.cwd,
            "thread": {"id": thread, "ephemeral": true}
        }),
        None,
    )
    .await;
    let mut out = vec![];
    b.save_workspace(&json!({"id": "turn-1"}), &mut out).await;
    let inject = out
        .iter()
        .find_map(|e| match e {
            Wire(v) if v["method"] == "thread/inject_items" => Some(v),
            _ => None,
        })
        .unwrap();
    let content = &inject["params"]["items"][0]["content"];
    assert_eq!(content[0]["type"], "input_image");
    assert_eq!(content[0]["image_url"], "data:image/png;base64,AAAA");
}
