use super::*;
use crate::store::Db;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;

fn options(lead: TeamLead) -> TeamOptions {
    TeamOptions {
        lead,
        limit: 3,
        workers: vec![],
        share_mentions: false,
        ..Default::default()
    }
}

fn db() -> Db {
    Db::open_memory("CREATE TABLE kv(key TEXT PRIMARY KEY, value TEXT NOT NULL)").unwrap()
}

#[test]
fn astra_workspace_requires_an_explicit_highest_effort() {
    let mut opts = options(TeamLead::Neon);
    for effort in [
        None,
        Some("low"),
        Some("medium"),
        Some("high"),
        Some("unknown"),
    ] {
        opts.workspace = Some(WorkspaceExecutor {
            model: ASTRA.into(),
            effort: effort.map(str::to_owned),
        });
        assert!(opts.validate().is_err());
    }
    for effort in ["xhigh", "max", "ultra", "persistent"] {
        opts.workspace = Some(WorkspaceExecutor {
            model: ASTRA.into(),
            effort: Some(effort.into()),
        });
        opts.validate().unwrap();
    }
    opts.workspace.as_mut().unwrap().model = NEON.into();
    assert!(opts.validate().is_err());
}

#[test]
fn team_followups_keep_astra_and_effort_without_enabling_advisors() {
    let mut opts = options(TeamLead::Neon);
    opts.workers = vec![ASTRA.into()];
    opts.share_mentions = true;
    opts.workspace = Some(WorkspaceExecutor {
        model: ASTRA.into(),
        effort: Some("xhigh".into()),
    });
    let mut direct = opts.direct_followup();
    direct.validate().unwrap();
    assert_eq!(direct.workspace, opts.workspace);
    assert!(direct.workers.is_empty() && !direct.share_mentions);
    assert_eq!(direct.direct_followup(), direct);
    direct.workspace.as_mut().unwrap().effort = Some("high".into());
    assert!(direct.validate().is_err());
    direct.workspace = opts.workspace;
    direct.share_changes = Some(true);
    assert!(direct.validate().is_err());
}

fn with_executor(model: &str) -> TeamOptions {
    let mut opts = options(TeamLead::Neon);
    opts.workspace = Some(WorkspaceExecutor {
        model: model.into(),
        effort: None,
    });
    opts
}

#[test]
fn direct_chat_is_explicit_and_keeps_astra_and_effort_for_followups() {
    let mut opts = with_executor(NEON).direct_followup();
    opts.direct_chat = Some(true);
    opts.validate().unwrap();
    let mut invalid = opts.clone();
    invalid.workspace_only = None;
    assert!(invalid.validate().is_err());
    invalid = opts.clone();
    invalid.workspace = None;
    assert!(invalid.validate().is_err());
    invalid = opts.clone();
    invalid.workers.push(SOL.into());
    assert!(invalid.validate().is_err());
    opts.workspace = Some(WorkspaceExecutor {
        model: ASTRA.into(),
        effort: Some("high".into()),
    });
    assert!(opts.validate().is_err());
    opts.workspace.as_mut().unwrap().effort = Some("xhigh".into());
    opts.validate().unwrap();
    let followup = opts.direct_followup();
    followup.validate().unwrap();
    assert!(followup.direct_chat.is_none());
    assert_eq!(followup.workspace, opts.workspace);
}

#[test]
fn antigravity_executors_require_a_direct_variant_without_an_effort_override() {
    for id in [
        NEON,
        "gemini-example-low",
        "claude-opus-5-5-high",
        "claude-sonnet-5-5-medium",
    ] {
        let mut opts = with_executor(id);
        opts.validate().unwrap();
        let followup = opts.direct_followup();
        followup.validate().unwrap();
        assert_eq!(followup.workspace, opts.workspace);
        opts.workspace.as_mut().unwrap().effort = Some(id.rsplit('-').next().unwrap().into());
        assert!(opts.validate().is_err());
    }
    for id in [
        "gemini-pro-orchestrator-neon",
        "gemini-x-Orchestrator",
        "claude-opus-orchestrator-high",
        "claude-other",
        "gemini-test --flag",
    ] {
        assert!(with_executor(id).validate().is_err());
    }
}

#[tokio::test]
async fn missing_executor_or_effort_stops_before_any_advisor_call() {
    let (_dir, providers) = fixtures();
    for (model, effort) in [("gpt-unavailable", "medium"), (ASTRA, "ultra")] {
        let mut opts = options(TeamLead::Neon);
        opts.workspace = Some(WorkspaceExecutor {
            model: model.into(),
            effort: Some(effort.into()),
        });
        for prompt in ["hello", "investigate this build"] {
            let (result, progress) = prepare(&providers, opts.clone(), prompt).await;
            assert!(result.unwrap_err().to_string().contains("unavailable"));
            assert!(progress.is_empty());
        }
    }
}

#[tokio::test]
async fn workspace_checks_apply_to_regular_turns_greetings_and_direct_followups() {
    let (dir, providers) = fixtures();
    let quota = dir.path().join("depleted");
    for (group, depleted, available) in [
        ("Gemini Models", NEON, "claude-opus-5-5-high"),
        ("Claude models", "claude-sonnet-5-5-medium", NEON),
    ] {
        std::fs::write(&quota, group).unwrap();
        for id in [depleted, "gemini-absent", "claude-opus-5-5-low"] {
            let mut opts = with_executor(id);
            opts.fallback = Some(true);
            for (turn, prompt) in [
                (opts.clone(), "regular request"),
                (opts.clone(), "hello"),
                (opts.direct_followup(), "next step"),
            ] {
                let (result, progress) = prepare(&providers, turn, prompt).await;
                assert!(
                    result.unwrap_err().to_string().contains("workspace"),
                    "{id}"
                );
                assert!(progress.is_empty());
            }
        }
        // An unused lead or the other family's quota cannot block a direct turn.
        for id in [available, SOL] {
            let opts = with_executor(id);
            for (turn, prompt) in [
                (opts.clone(), "thanks"),
                (opts.direct_followup(), "next step"),
            ] {
                let (result, progress) = prepare(&providers, turn, prompt).await;
                let run = result.unwrap();
                assert_eq!(run.executor, id);
                assert_eq!(run.options.lead, TeamLead::Neon);
                assert!(run.bypass.is_some() && progress.is_empty());
                assert_eq!(run.calls, Some(0));
            }
        }
    }
}

#[tokio::test]
async fn workspace_route_survives_mixed_planning_and_is_rechecked_before_execution() {
    let (_dir, providers) = fixtures();
    let opts = with_executor(NEON);
    let run = prepare(&providers, opts.clone(), "regular request")
        .await
        .0
        .unwrap();
    assert_eq!(run.executor, NEON);
    assert_eq!(run.agents[0].model, SOL);
    assert!(run.bypass.is_none());
    let (result, progress) = prepare(&providers, opts, "deplete-on-use").await;
    assert!(result.unwrap_err().to_string().contains("workspace"));
    assert!(
        progress
            .iter()
            .any(|run| run.agents.iter().any(|a| a.state == AgentState::Done))
    );
    assert!(progress.iter().all(|run| run.phase != TeamPhase::Executing));
}

#[tokio::test]
async fn lead_fallback_preserves_an_available_workspace_and_direct_privacy_check() {
    let (dir, providers) = fixtures();
    std::fs::write(dir.path().join("depleted"), "Gemini Models").unwrap();
    let mut opts = with_executor("claude-sonnet-5-5-medium");
    opts.fallback = Some(true);
    let run = prepare(&providers, opts.clone(), "route-opus")
        .await
        .0
        .unwrap();
    assert_eq!(run.requested_lead, Some(TeamLead::Neon));
    assert_eq!(run.options.lead, TeamLead::Astra);
    assert_eq!(run.executor, "claude-sonnet-5-5-medium");
    assert_eq!(run.agents[0].model, "claude-opus-5-5-high");

    let (result, progress) = prepare(
        &providers,
        opts.direct_followup(),
        "password=synthetic-example",
    )
    .await;
    assert!(result.unwrap_err().to_string().contains("credentials"));
    assert!(progress.is_empty());
}

#[test]
fn validates_limits_ids_and_separate_roles() {
    let mut t = options(TeamLead::Astra);
    t.validate().unwrap();
    for bad in [0, MAX_WORKERS + 1, usize::MAX] {
        t.limit = bad;
        assert!(t.validate().is_err());
    }
    t.limit = 2;
    for ids in [
        vec![ASTRA],
        vec![NEON, NEON],
        vec!["gpt-"],
        vec!["gemini-"],
        vec!["gpt-test;touch"],
        vec!["claude-test"],
        vec!["claude-opus-"],
        vec!["claude-sonnet-5-5-high --flag"],
        vec!["claude-opus-5-5-high", "claude-opus-5-5-high"],
        vec!["--model"],
        vec!["gemini-test", "gpt-one", "gpt-two"],
    ] {
        t.workers = ids.into_iter().map(str::to_owned).collect();
        assert!(t.validate().is_err());
    }
    t.workers = vec![NEON.to_owned(), "gpt-6.2-sol".to_owned()];
    t.validate().unwrap();
    t.lead = TeamLead::Neon;
    assert!(t.validate().is_err());
    assert!(
        serde_json::from_value::<TeamOptions>(
            json!({"lead":"astra","limit":2,"workers":[],"command":"unknown"})
        )
        .is_err()
    );
    assert!(clipped("a🙌b", 4).starts_with("a…"));
}

// No request may reach an installed model or the user's home during these tests.
pub(crate) fn fixtures() -> (tempfile::TempDir, Providers) {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("agent");
    std::fs::write(&exe,r#"#!/usr/bin/env python3
import sys, json, os, time
def emit(v):
    print(json.dumps(v),flush=True)
def read():
    return json.loads(sys.stdin.readline())
def answer(model,prompt,schema):
    assert 'ExUI' in prompt
    if 'deplete-on-use' in prompt:
        with open(os.path.join(os.environ['HOME'],'depleted'),'w') as f: f.write('Gemini Models')
    if 'memory-probe' in prompt:
        stage='plan' if 'assignments' in schema else ('final' if 'usedModels' in schema else 'specialist')
        trace=dict(model=model,stage=stage,note='NOTE_CANARY' in prompt,
                   source='SOURCE_CANARY' in prompt,private='PRIVATE_CANARY' in prompt)
        with open(os.path.join(os.environ['HOME'],'egress.jsonl'),'a') as f:
            f.write(json.dumps(trace)+'\n')
    other='gemini-4-neon-xhigh' if model.startswith('gpt') else 'gpt-6.2-sol'
    if 'route-opus' in prompt: other='claude-opus-5-5-high'
    if 'route-sonnet' in prompt: other='claude-sonnet-5-5-medium'
    if 'assignments' in schema:
        if 'bad-plan' in prompt: other='gpt-not-a-real-model'
        if 'omit-provider' in prompt: other='gpt-6.2-sol'
        tasks=[dict(model=other,role='coding',task='test',reason='fit')]
        if 'second-specialist' in prompt:
            tasks.append(dict(model='gpt-6.2-sol',role='review',task='check',reason='fit'))
        return dict(plan='independent checks',assignments=tasks)
    if 'usedModels' in schema:
        open(os.path.join(os.environ['HOME'],'synthesis'),'w').close()
        assert 'verified workspace evidence' in prompt
        if 'bad-credit' in prompt: other='gemini-test'
        return dict(answer='reviewed by '+model,usedModels=[other])
    if 'fail-worker' in prompt and model!='gpt-6.2-sol': sys.exit(4)
    if 'second-specialist' in prompt and model=='gpt-6.2-sol' and 'fail-worker' not in prompt:
        assert 'specialist report' in prompt
    return dict(outcome='complete',report='specialist report from '+model,question='',evidence=['fixture'])
if sys.argv[1]=='models':
    print('gemini-4-neon-xhigh\tGemini Neon (XHigh)')
    print('claude-opus-5-5-high\tClaude Opus 5.5 (High)')
    print('claude-sonnet-5-5-medium\tClaude Sonnet 5.5 (Medium)')
elif sys.argv[1]=='usage':
    path=os.path.join(os.environ['HOME'],'depleted')
    if os.path.exists(os.path.join(os.environ['HOME'],'quota-ok')):
        emit(dict(status='SUCCESS',response='Gemini Models\tWeekly Limit Remaining\t40%'))
    elif os.path.exists(path):
        with open(path) as f: group=f.read()
        emit(dict(status='SUCCESS',response=group+'\tWeekly Limit Remaining\t60%\n'+group+'\tFive Hour Limit Remaining\t0%'))
    else:
        emit(dict(status='SUCCESS',response=''))
elif sys.argv[1]=='app-server':
    assert read()['method']=='initialize'
    emit(dict(id=1,result={}))
    assert read()['method']=='initialized'
    request=read()
    if request['method']=='model/list':
        open(os.path.join(os.environ['HOME'],'asked-models'),'w').close()
        if os.path.exists(os.path.join(os.environ['HOME'],'list-offline')):
            emit(dict(id=request['id'],error=dict(code=503)))
            sys.exit(0)
        if os.path.exists(os.path.join(os.environ['HOME'],'list-empty')):
            emit(dict(id=request['id'],result=dict(data=[])))
            sys.exit(0)
        emit(dict(id=request['id'],result=dict(data=[dict(model='gpt-6.3-astra',displayName='Astra',supportedReasoningEfforts=[dict(reasoningEffort='ultra')])])))
        sys.exit(0)
    p=request['params']
    assert p['model'].startswith('gpt-')
    assert p['isolatedDynamicTools'] and p['ephemeral'] and p['dynamicTools']==[] and p['environments']==[]
    provider='other' if p['model']=='gpt-mismatch' else 'fixture'
    emit(dict(id=2,result=dict(isolatedDynamicTools=True,model=p['model'],modelProvider=provider,thread=dict(ephemeral=True,id='fixture'))))
    if provider=='other':
        if sys.stdin.readline():
            with open(os.path.join(os.environ['HOME'],'shared'),'w') as f: f.write('unexpected input')
        sys.exit(0)
    turn=read()['params']
    response=answer(p['model'],turn['input'][0]['text'],turn.get('outputSchema',{}).get('properties',{}))
    if isinstance(response,dict): response=json.dumps(response)
    emit(dict(id=3,result=dict(turn=dict(id='one'))))
    if p['model']=='gpt-rerouted': emit(dict(method='model/rerouted',params=dict(threadId='fixture',turnId='one')))
    phase='commentary' if p['model']=='gpt-commentary' else 'final_answer'
    emit(dict(method='item/completed',params=dict(threadId='fixture',turnId='one',item=dict(type='agentMessage',phase=phase,text=response))))
    emit(dict(method='turn/completed',params=dict(threadId='fixture',turn=dict(id='one',status='completed'))))
else:
    assert 'DO_NOT_FORWARD' not in os.environ and '--no-server' in sys.argv
    assert '--sandbox' in sys.argv and '--settings' in sys.argv
    model=sys.argv[sys.argv.index('--model')+1]
    assert model.startswith(('gemini-', 'claude-opus-', 'claude-sonnet-'))
    if model=='claude-opus-wrong':
        emit(dict(event='init',init=dict(model='gemini-4-neon-xhigh',permission_mode='request-review')))
        if sys.stdin.readline():
            with open(os.path.join(os.environ['HOME'],'shared'),'w') as f: f.write('unexpected input')
        sys.exit(0)
    if model=='gemini-wrong': model='gemini-other'
    mode='auto' if model=='gemini-auto' else 'request-review'
    deadline=time.monotonic()+10
    while os.path.exists(os.path.join(os.environ['HOME'],'await-init')):
        assert time.monotonic()<deadline
        time.sleep(.01)
    emit(dict(event='init',init=dict(model=model,permission_mode=mode)))
    msg=read()
    assert msg['event']=='user'
    if model=='gemini-tool': emit(dict(event='step_update',step_update=dict(step_type='tool',tool_info=dict(name='read'))))
    if model=='gemini-nested': emit(dict(event='step_update',step_update=dict(subagent_info=dict(name='nested'))))
    if model=='gemini-restart': emit(dict(event='init',init=dict(model=model,permission_mode=mode)))
    if model=='gemini-huge': emit(dict(event='result',result=dict(status='SUCCESS',response='X'*262145)))
    if model=='gemini-error': emit(dict(event='error',error=dict(message='private raw credentials')))
    if 'hold-open' in msg['message']['content']:
        with open(os.path.join(os.environ['HOME'],'pid'),'w') as f: f.write(str(os.getpid()))
        time.sleep(45)
    schema=json.loads(sys.argv[sys.argv.index('--json-schema')+1])['properties'] if '--json-schema' in sys.argv else {}
    response=answer(model,msg['message']['content'],schema)
    emit(dict(event='result',result=dict(status='SUCCESS',structured_output=response,response=response)))
"#).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
    let env = BTreeMap::from([
        ("HOME".into(), dir.path().to_string_lossy().into_owned()),
        (
            "PATH".into(),
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()),
        ),
        ("DO_NOT_FORWARD".into(), "only-codex".into()),
    ]);
    (dir, Providers::fixture(exe.clone(), exe, env))
}

async fn prepare(
    p: &Providers,
    opts: TeamOptions,
    prompt: &str,
) -> (anyhow::Result<TeamRun>, Vec<TeamRun>) {
    let executor = opts
        .workspace
        .as_ref()
        .map_or(ASTRA, |w| &w.model)
        .to_owned();
    let run = TeamRun::new(opts, executor, prompt);
    let models = vec![
        json!({"value":ASTRA,"supportedEffortLevels":["xhigh"]}),
        json!({"value":"gpt-6.2-sol"}),
    ];
    let mut job = Job::prepare(
        p.clone(),
        db(),
        "/".into(),
        models,
        run,
        prompt.into(),
        vec![],
        None,
    );
    let mut snapshots = vec![];
    loop {
        match job.next().await {
            Update::Progress(r) => snapshots.push(r),
            Update::Finished(result) => return (result.map(|out| out.run), snapshots),
        }
    }
}

async fn review(p: &Providers, run: TeamRun, prompt: &str) -> anyhow::Result<TeamRun> {
    let mut job = Job::review(
        p.clone(),
        run,
        json!({"request":prompt}),
        "verified workspace evidence".into(),
        ReviewContext {
            pack: None,
            db: db(),
            cwd: "/".into(),
            models: vec![],
            changes: Value::Null,
            catalog: None,
            images: vec![],
        },
    );
    loop {
        if let Update::Finished(r) = job.next().await {
            return r.map(|out| out.run);
        }
    }
}

#[tokio::test]
async fn routes_both_directions_and_saves_only_exact_matches() {
    let (_dir, p) = fixtures();
    let db = db();
    for (lead, other) in [(TeamLead::Astra, NEON), (TeamLead::Neon, SOL)] {
        let session = uuid::Uuid::new_v4().to_string();
        let (r, progress) = prepare(&p, options(lead), "test").await;
        let mut run = r.unwrap();
        assert_eq!(run.phase, TeamPhase::Executing);
        assert_eq!(run.agents[0].model, other);
        assert!(
            progress
                .iter()
                .any(|r| r.agents.iter().any(|a| a.state == AgentState::Running))
        );
        run.turn_id = Some("turn".into());
        run.message_id = Some("reply".into());
        let run = review(&p, run, "test").await.unwrap();
        assert_eq!(run.phase, TeamPhase::Complete);
        assert_eq!(run.answer, format!("reviewed by {}", lead.model()));
        assert_eq!(run.agents[0].used, Some(true));
        save(&db, &session, &run).await.unwrap();
        let answer = |turn: &str, id: &str| json!({"type":"assistant","turnId":turn,"uuid":id,"message":{"content":[{"type":"text","text":"native"}]}});
        let mut records = vec![
            answer("turn", "reply"),
            answer("other", "reply"),
            answer("turn", "commentary"),
        ];
        decorate(&db, &uuid::Uuid::new_v4().to_string(), &mut records)
            .await
            .unwrap();
        assert!(records[0].get("team").is_none());
        decorate(&db, &session, &mut records).await.unwrap();
        assert_eq!(records[0]["team"]["answer"], run.answer);
        assert_eq!(records[0]["message"]["content"][0]["text"], "native");
        assert!(records[1..].iter().all(|r| r.get("team").is_none()));
        assert_eq!(previous(&db, &session, None).await.unwrap(), (true, None));
    }
    let stats = performance(&db).await.unwrap();
    assert_eq!(stats.len(), 2);
    assert!(
        stats
            .iter()
            .all(|s| s.assessed == 1 && s.used == 1 && s.completed == 1 && s.failed == 0)
    );
}

#[tokio::test]
async fn claude_specialists_run_through_antigravity_for_both_leads() {
    let (_dir, p) = fixtures();
    for (prompt, id) in [
        ("route-opus", "claude-opus-5-5-high"),
        ("route-sonnet", "claude-sonnet-5-5-medium"),
    ] {
        for lead in [TeamLead::Astra, TeamLead::Neon] {
            let mut opts = options(lead);
            if lead == TeamLead::Neon {
                // Automatic Neon must include Codex. Manual Claude-only rosters are valid.
                let error = prepare(&p, opts.clone(), prompt).await.0.unwrap_err();
                assert!(error.to_string().contains("other provider"));
                opts.workers = vec![id.into()];
            }
            let run = prepare(&p, opts, prompt).await.0.unwrap();
            assert_eq!(run.agents[0].model, id);
            assert_eq!(run.agents[0].output, format!("specialist report from {id}"));
            let reviewed = review(&p, run, prompt).await.unwrap();
            assert_eq!(reviewed.agents[0].used, Some(true));
        }
    }
    let mut stale = options(TeamLead::Astra);
    stale.workers = vec!["claude-sonnet-5-5-low".into()];
    let error = prepare(&p, stale, "route-sonnet").await.0.unwrap_err();
    assert!(error.to_string().contains("no longer available"));
}

#[tokio::test]
async fn validates_roster_role_handoff_and_failed_reports() {
    let (_dir, p) = fixtures();
    let mut fixed = options(TeamLead::Astra);
    fixed.workers = vec![NEON.to_owned(), "gpt-6.2-sol".into()];
    let r = prepare(&p, fixed.clone(), "test").await.0;
    assert!(r.unwrap_err().to_string().contains("omitted"));
    let run = prepare(&p, fixed.clone(), "second-specialist")
        .await
        .0
        .unwrap();
    assert_eq!(reports(&run).len(), 2);
    assert!(review(&p, run, "bad-credit").await.is_err());
    let (partial, snaps) = prepare(&p, fixed, "second-specialist fail-worker").await;
    assert!(partial.is_err());
    assert_eq!(snaps.last().unwrap().agents[1].state, AgentState::Blocked);
    let (failed, snaps) = prepare(&p, options(TeamLead::Astra), "fail-worker").await;
    assert!(
        failed
            .unwrap_err()
            .to_string()
            .contains("All specialists failed")
    );
    assert_eq!(snaps.last().unwrap().agents[0].state, AgentState::Failed);
    for prompt in ["bad-plan", "omit-provider"] {
        assert!(
            prepare(&p, options(TeamLead::Astra), prompt)
                .await
                .0
                .is_err()
        );
    }
    assert!(
        p.ask("gemini-wrong", None, "never share", None)
            .await
            .unwrap_err()
            .to_string()
            .contains("different model")
    );
}

#[tokio::test]
async fn advisors_reject_wrong_routes_unfinished_messages_and_extra_tools() {
    let (dir, p) = fixtures();
    for (id, reason) in [
        ("gpt-mismatch", "different provider"),
        ("gpt-rerouted", "rerouted"),
        ("gpt-commentary", "no answer"),
        ("claude-opus-wrong", "different model"),
        ("gemini-auto", "restricted permissions"),
        ("gemini-tool", "extra tool"),
        ("gemini-nested", "extra tool"),
        ("gemini-restart", "restarted"),
        ("gemini-huge", "exceeded"),
        ("gemini-error", "model error"),
    ] {
        let err = p
            .ask(id, None, "ExUI test", None)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.contains(reason),
            "{id} should report {reason}, got {err}"
        );
        assert!(!err.contains("private raw"));
    }
    assert!(!dir.path().join("shared").exists());
}

#[tokio::test]
async fn preflight_history_is_bounded_and_excludes_request_content() {
    let db = db();
    let session = uuid::Uuid::new_v4().to_string();
    let mut run = TeamRun::new(options(TeamLead::Astra), ASTRA.into(), "private material");
    run.agents.push(Assignment {
        model: NEON.into(),
        role: "coding".into(),
        task: "private assignment".into(),
        reason: "private detail".into(),
        state: AgentState::Failed,
        output: "private error".into(),
        elapsed_ms: 1,
        used: None,
        helpful: None,
        ..Default::default()
    });
    run.finish(TeamPhase::Failed);
    for i in 0..105 {
        run.client_uuid = format!("request-{i}");
        save(&db, &session, &run).await.unwrap();
    }
    let counts = db.call(|c| c.query_row(
        "SELECT COUNT(*), SUM(key GLOB 'team:run:*'), SUM(value LIKE '%private%'), SUM(key LIKE '%:request-0') FROM kv",
        [], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?))
    )).await.unwrap();
    assert_eq!(counts, (100, 0, 0, 0));
    assert_eq!(performance(&db).await.unwrap()[0].failed, 100);
}

#[tokio::test]
async fn dropping_agent_terminates_held_open_cli() {
    use std::time::Duration;
    let (dir, p) = fixtures();
    let file = dir.path().join("pid");
    let pending = tokio::spawn(async move { p.ask(NEON, None, "hold-open", None).await });
    let pid = tokio::time::timeout(Duration::from_secs(12), async {
        loop {
            if let Some(pid) = std::fs::read_to_string(&file)
                .ok()
                .and_then(|s| s.parse::<i32>().ok())
            {
                break pid;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    pending.abort();
    assert!(pending.await.unwrap_err().is_cancelled());
    tokio::time::timeout(Duration::from_secs(5), async {
        // Signal zero only checks for a live test child.
        while unsafe { libc::kill(pid, 0) } == 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn file_sharing_requires_opt_in_and_never_scans() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().canonicalize().unwrap();
    std::fs::write(cwd.join("note.txt"), "explicit text").unwrap();
    std::fs::write(cwd.join("unused.txt"), "unrequested data").unwrap();
    let mut run = TeamRun::new(options(TeamLead::Astra), ASTRA.into(), "read @note.txt");
    let inputs = context::evidence(cwd.clone(), run.prompt.clone(), None, &mut run).await;
    assert_eq!(inputs["files"], json!([]));
    run.options.share_mentions = true;
    let inputs: Value = context::evidence(cwd, run.prompt.clone(), None, &mut run).await;
    assert_eq!(
        inputs["files"],
        json!([{"path":"note.txt","text":"explicit text"}])
    );
    assert_eq!(run.shared_files, vec!["note.txt"]);
}

#[tokio::test]
async fn memory_egress_at_both_cli_boundaries_requires_current_consent() {
    async fn finish(mut job: Job) -> anyhow::Result<StageOutput> {
        loop {
            match job.next().await {
                Update::Progress(progress) => {
                    // A raw packet should never travel via UI progress events.
                    assert!(!json!(progress).to_string().contains("_CANARY"));
                }
                Update::Finished(result) => return result,
            }
        }
    }
    let (dir, providers) = fixtures();
    let db = db();
    let cwd = dir.path().join("project");
    let log = dir.path().join("egress.jsonl");
    std::fs::create_dir(&cwd).unwrap();
    std::fs::write(cwd.join("approved.rs"), "const SOURCE_CANARY: bool = true;").unwrap();
    std::fs::write(cwd.join("check.md"), "PRIVATE_CANARY").unwrap();
    let scope = memory::read(&db, &cwd).await.unwrap().scope;
    let preview = memory::preview(&db, &cwd, &scope, 0, "approved.rs".into())
        .await
        .unwrap();
    let edit =
        |body: Value| memory::change(&db, &cwd, &scope, serde_json::from_value(body).unwrap());
    let record = edit(json!({
        "action":"save","expectedRevision":0,"text":"NOTE_CANARY","anchor":"approved.rs",
        "includeSource":true,"sourceDigest":preview.digest,"dependencies":["check.md"]
    }))
    .await
    .unwrap()
    .entries
    .remove(0);
    let share = |revision: u64, on: bool| {
        edit(json!({
            "action":"policy","expectedRevision":revision,"chatgpt":on,"antigravity":on
        }))
    };
    let models = vec![json!({"value":SOL,"supportedEffortLevels":["medium","high"]})];
    let prepare = || {
        let prompt = "Investigate memory-probe";
        let run = TeamRun::new(options(TeamLead::Neon), ASTRA.into(), prompt);
        Job::prepare(
            providers.clone(),
            db.clone(),
            cwd.clone(),
            models.clone(),
            run,
            prompt.into(),
            vec![],
            None,
        )
    };
    let review = |run, input, pack| {
        Job::review(
            providers.clone(),
            run,
            input,
            "verified workspace evidence".into(),
            ReviewContext {
                pack,
                db: db.clone(),
                cwd: cwd.clone(),
                models: models.clone(),
                changes: Value::Null,
                catalog: None,
                images: vec![],
            },
        )
    };

    for enabled in [false, true] {
        if enabled {
            share(1, true).await.unwrap();
        }
        std::fs::write(&log, "").unwrap();
        let StageOutput {
            run, input, pack, ..
        } = finish(prepare()).await.unwrap();
        assert_eq!(input["projectMemory"].is_object(), enabled);
        assert_eq!(run.memory, enabled.then(|| vec![record.id.clone()]));
        let StageOutput { run: reviewed, .. } =
            finish(review(run, input, pack.map(|p| *p))).await.unwrap();
        assert_eq!(reviewed.phase, TeamPhase::Complete);
        let trace: Vec<Value> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(trace[0]["stage"], "plan");
        assert_eq!(trace[0]["model"], NEON);
        assert_eq!(trace.last().unwrap()["stage"], "final");
        assert_eq!(trace.last().unwrap()["model"], NEON);
        assert!(
            trace
                .iter()
                .any(|r| r["stage"] == "specialist" && r["model"] == SOL)
        );
        assert!(
            trace.iter().any(|r| r["stage"] == "specialist"
                && r["model"].as_str().unwrap().starts_with("claude-"))
        );
        assert_eq!(trace.len(), reviewed.agents.len() + 2);
        for packet in trace {
            assert_eq!(packet["note"], enabled);
            assert_eq!(packet["source"], enabled);
            assert_eq!(packet["private"], false);
        }
    }

    // A revocation between the real workspace stage and cross-provider
    // verification must also prevent resending derivatives of the old packet.
    let StageOutput {
        run, input, pack, ..
    } = finish(prepare()).await.unwrap();
    let before = std::fs::read(&log).unwrap();
    share(2, false).await.unwrap();
    let err = finish(review(run, input, pack.map(|p| *p)))
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("project evidence changed"),
        "{err}"
    );
    assert_eq!(std::fs::read(&log).unwrap(), before);

    // Hold the CLI handshake until the user withdraws a queued grant.
    share(3, true).await.unwrap();
    let gate = dir.path().join("await-init");
    std::fs::write(&gate, "").unwrap();
    let mut queued = prepare();
    let Update::Progress(plan) = queued.next().await else {
        panic!("no planning event")
    };
    assert_eq!(plan.memory, Some(vec![record.id]));
    share(4, false).await.unwrap();
    std::fs::remove_file(&gate).unwrap();
    let err = finish(queued).await.unwrap_err();
    assert!(err.to_string().contains("sharing was withdrawn"), "{err}");
    assert_eq!(std::fs::read(&log).unwrap(), before);
}
#[tokio::test]
async fn rating_during_final_review_survives_checkpoint_replacement() {
    let db = db();
    let session = uuid::Uuid::new_v4().to_string();
    let mut run = TeamRun::new(options(TeamLead::Neon), ASTRA.into(), "example");
    run.turn_id = Some("turn".into());
    run.message_id = Some("reply".into());
    run.agents.push(Assignment {
        id: Some("T1".into()),
        model: ASTRA.into(),
        state: AgentState::Done,
        digest: Some("v1".into()),
        ..Default::default()
    });
    run.finish(TeamPhase::Partial);
    save(&db, &session, &run).await.unwrap();
    let vote = TeamRating {
        turn_id: "turn".into(),
        message_id: "reply".into(),
        model: ASTRA.into(),
        task_id: Some("T1".into()),
        helpful: Some(true),
    };
    rate(&db, &session, vote).await.unwrap().unwrap();
    run.finish(TeamPhase::Complete);
    let stored = save(&db, &session, &run).await.unwrap();
    assert_eq!(stored.agents[0].helpful, Some(true));
    assert_eq!(stored.revision, 2);
    assert_eq!(performance(&db).await.unwrap()[0].helpful, 1);
}

#[tokio::test]
async fn planned_turn_survives_mid_turn_models_outage_and_checks_quota() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("agent");
    std::fs::write(
        &exe,
        r#"#!/usr/bin/env python3
import sys, json, os
def emit(v): print(json.dumps(v), flush=True)
def read(): return json.loads(sys.stdin.readline())
home = os.environ['HOME']
flag = os.path.join(home, 'break-models')
if sys.argv[1] == 'models':
    if os.path.exists(flag):
        sys.stderr.write('Error: timed out waiting for available models\n')
        sys.exit(1)
    print('gemini-4-neon-xhigh\tGemini Neon (XHigh)')
    print('claude-opus-5-5-high\tClaude Opus 5.5 (High)')
elif sys.argv[1] == 'usage':
    emit(dict(status='SUCCESS', response='Gemini Models\tFive Hour Limit Remaining\t80%'))
elif sys.argv[1] == 'app-server':
    assert read()['method'] == 'initialize'
    emit(dict(id=1, result={}))
    assert read()['method'] == 'initialized'
    p = read()['params']
    emit(dict(id=2, result=dict(isolatedDynamicTools=True, model=p['model'], modelProvider='fixture', thread=dict(ephemeral=True, id='f'))))
    turn = read()['params']
    emit(dict(id=3, result=dict(turn=dict(id='t'))))
    ans = json.dumps(dict(outcome='complete', report='ok', question='', evidence=['checked']))
    emit(dict(method='item/completed', params=dict(threadId='f', turnId='t', item=dict(type='agentMessage', phase='final_answer', text=ans))))
    emit(dict(method='turn/completed', params=dict(threadId='f', turn=dict(id='t', status='completed'))))
elif 'acp' in sys.argv:
    assert read()['method'] == 'initialize'
    emit(dict(jsonrpc='2.0', id=1, result=dict(protocolVersion=1, agentCapabilities=dict(promptCapabilities=dict(image=True)))))
    assert read()['method'] == 'session/new'
    if os.path.exists(flag):
        emit(dict(jsonrpc='2.0', id=2, error=dict(code=-32000, message='503 UNAVAILABLE')))
        sys.exit(0)
    emit(dict(jsonrpc='2.0', id=2, result=dict(sessionId='s', models=dict(availableModels=[]))))
else:
    model = sys.argv[sys.argv.index('--model') + 1]
    emit(dict(event='init', init=dict(model=model, permission_mode='request-review')))
    msg = read()
    schema = json.loads(sys.argv[sys.argv.index('--json-schema') + 1])['properties']
    if 'assignments' in schema:
        out = dict(plan='check', assignments=[dict(model='gpt-6.2-sol', role='coding', task='t', reason='r')])
    elif 'usedModels' in schema:
        cfile = os.path.join(home, 'synth-calls')
        n = int(open(cfile).read()) + 1 if os.path.exists(cfile) else 1
        open(cfile, 'w').write(str(n))
        if n == 1:
            emit(dict(event='result', result=dict(status='SUCCESS', response='')))
            sys.exit(0)
        out = dict(answer='final recovered answer', usedModels=['T1'])
    else:
        open(flag, 'w').write('down')
        out = dict(outcome='complete', report='ok', question='', evidence=['checked'])
    emit(dict(event='result', result=dict(status='SUCCESS', structured_output=out)))
"#,
    )
    .unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
    let env = BTreeMap::from([
        ("HOME".into(), dir.path().to_string_lossy().into_owned()),
        (
            "PATH".into(),
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()),
        ),
    ]);
    let providers = Providers::fixture(exe.clone(), exe, env);
    let mut opts = with_executor(NEON);
    opts.limit = 2;
    let run = TeamRun::new(opts, NEON.into(), "regular request");
    let models = vec![json!({"value":SOL})];
    let mut job = Job::prepare(
        providers.clone(),
        db(),
        "/".into(),
        models.clone(),
        run,
        "regular request".into(),
        vec![],
        None,
    );
    let prepared = loop {
        if let Update::Finished(r) = job.next().await {
            break r.unwrap();
        }
    };
    assert_eq!(prepared.run.phase, TeamPhase::Executing);
    assert!(prepared.catalog.is_some());
    // Now `agy models` and ACP session/new both fail; review must still skip
    // optional verification and retry the empty synthesis response once.
    let mut review_job = Job::review(
        providers,
        prepared.run,
        prepared.input,
        "workspace reply".into(),
        ReviewContext {
            pack: None,
            db: db(),
            cwd: "/".into(),
            models,
            changes: Value::Null,
            catalog: prepared.catalog,
            images: vec![],
        },
    );
    let reviewed = loop {
        if let Update::Finished(r) = review_job.next().await {
            break r.unwrap().run;
        }
    };
    assert_eq!(reviewed.answer, "final recovered answer");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("synth-calls")).unwrap(),
        "2"
    );
}

#[tokio::test]
async fn graph_deadline_preserves_completed_reports_and_stops_stragglers() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("agent");
    std::fs::write(
        &exe,
        r#"#!/usr/bin/env python3
import sys, json, time
def emit(v): print(json.dumps(v), flush=True)
def read(): return json.loads(sys.stdin.readline())
model = sys.argv[sys.argv.index('--model') + 1]
emit(dict(event='init', init=dict(model=model, permission_mode='request-review')))
read()
if 'carbon' in model:
    time.sleep(10)
out = dict(outcome='complete', report='completed report from ' + model, question='', evidence=['verified'])
emit(dict(event='result', result=dict(status='SUCCESS', structured_output=out)))
"#,
    )
    .unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
    let env = BTreeMap::from([
        ("HOME".into(), dir.path().to_string_lossy().into_owned()),
        (
            "PATH".into(),
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()),
        ),
    ]);
    let providers = Providers::fixture(exe.clone(), exe, env);
    let mut run = TeamRun::new(options(TeamLead::Neon), NEON.into(), "test");
    run.agents = vec![
        Assignment {
            id: Some("T1".into()),
            model: "gemini-4-neon-high".into(),
            effort: Some("high".into()),
            role: "verification".into(),
            stage: Some("production".into()),
            state: AgentState::Waiting,
            ..Default::default()
        },
        Assignment {
            id: Some("T2".into()),
            model: "gemini-4-carbon-high".into(),
            effort: Some("high".into()),
            role: "analysis".into(),
            stage: Some("production".into()),
            state: AgentState::Waiting,
            ..Default::default()
        },
    ];
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let pack = memory::pack(&db(), std::path::Path::new("/"), "test")
        .await
        .unwrap();
    let input = json!({"request": "test"});
    let cards = BTreeMap::new();
    let started = std::time::Instant::now();
    let completed = dispatch::Graph {
        providers: &providers,
        pack: &pack,
        input: &input,
        images: &[],
        cards: &cards,
        events: &tx,
        verification: None,
    }
    .run_with_deadline(
        &mut run,
        Some(tokio::time::Instant::now() + std::time::Duration::from_millis(750)),
    )
    .await
    .unwrap();
    assert!(!completed);
    assert!(started.elapsed() < std::time::Duration::from_secs(3));
    assert_eq!(run.agents[0].state, AgentState::Done);
    assert_eq!(
        run.agents[0].output,
        "completed report from gemini-4-neon-high"
    );
    assert_eq!(run.agents[1].state, AgentState::Stopped);
    assert_eq!(
        run.agents[1].output,
        "Specialist did not finish before the team preparation window ended."
    );
}

#[tokio::test]
#[ignore = "calls real installed codex and agy CLIs"]
async fn live_team_prepare_and_workspace_with_real_clis() {
    let paths = crate::paths::Paths::detect().unwrap();
    let env = crate::env::capture_login_env(&paths.home)
        .await
        .unwrap_or_else(|_| crate::env::fallback_env(&paths.home));
    let codex_bin = crate::env::resolve_claude(&env, &paths.home);
    let db = Db::open_memory(&crate::store::APP_MIGRATIONS.join("\n")).unwrap();
    let workspaces = crate::Workspaces::new(db.clone(), paths);
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().canonicalize().unwrap();
    let added = workspaces.add(&cwd).await.unwrap();
    workspaces
        .update(&added, None, Some(true), None)
        .await
        .unwrap();
    let providers = Providers::new(codex_bin, &env, Some(workspaces)).in_workspace(&cwd, "openai");
    let models = providers.fresh_models(&[]).await.unwrap();
    assert!(!models.is_empty(), "No live Codex models returned");
    let mut opts = with_executor(NEON);
    opts.limit = 2;
    let prompt = "Confirm in one short sentence that team delegation is operational.";
    let run = TeamRun::new(opts, NEON.into(), prompt);
    let mut job = Job::prepare(
        providers.clone(),
        db,
        cwd,
        models,
        run,
        prompt.into(),
        vec![],
        None,
    );
    let prepared = loop {
        match job.next().await {
            Update::Progress(_) => {}
            Update::Finished(r) => break r.unwrap(),
        }
    };
    println!(
        "LIVE PREPARE phase={:?} warnings={:?} receipts={:?} agents={:?}",
        prepared.run.phase,
        prepared.run.warnings,
        prepared.run.receipts,
        prepared
            .run
            .agents
            .iter()
            .map(|a| (a.id.as_deref(), a.model.as_str(), a.state))
            .collect::<Vec<_>>()
    );
    assert_eq!(prepared.run.phase, TeamPhase::Executing);
    assert!(
        prepared
            .run
            .agents
            .iter()
            .any(|a| a.stage.as_deref() == Some("production") && a.state == AgentState::Done)
    );
    let schema = json!({"type":"object","additionalProperties":false,"required":["action","payload"],
        "properties":{"action":{"type":"string","enum":["answer"]},"payload":{"type":"string"}}});
    let mut session = None;
    let ws = providers
        .workspace_step(
            &mut session,
            NEON,
            r#"Return {"action":"answer","payload":"workspace ok"}."#,
            None,
            &[],
            &schema,
            None,
        )
        .await
        .unwrap();
    if let Some(s) = session.take() {
        s.close().await;
    }
    println!("LIVE WORKSPACE: {ws}");
    assert!(ws.contains("answer"), "{ws}");
}

pub(crate) async fn shared_pack(db: &crate::store::Db, cwd: &std::path::Path) -> memory::Pack {
    let scope = memory::read(db, cwd).await.unwrap().scope;
    let edit = |v: Value| memory::change(db, cwd, &scope, serde_json::from_value(v).unwrap());
    edit(json!({"action":"save","expectedRevision":0,"text":"Synthetic blue project memo TestNoteViolet777"})).await.unwrap();
    edit(json!({"action":"policy","expectedRevision":1,"chatgpt":true,"antigravity":true}))
        .await
        .unwrap();
    let pack = memory::pack(db, cwd, "Plan the example").await.unwrap();
    assert_eq!(pack.ids.len(), 1);
    pack
}

pub(crate) async fn withdraw_pending(db: &crate::store::Db, cwd: &std::path::Path, regrant: bool) {
    let scope = memory::read(db, cwd).await.unwrap().scope;
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !cwd.join("handshake_pending").exists() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let share = |revision: u64, on: bool| {
        memory::change(db,cwd,&scope,
        serde_json::from_value(json!({"action":"policy","expectedRevision":revision,"chatgpt":on,"antigravity":on})).unwrap())
    };
    share(2, false).await.unwrap();
    if regrant {
        share(3, true).await.unwrap();
    }
    std::fs::write(cwd.join("continue_handshake"), "").unwrap();
}

#[tokio::test]
async fn final_call_is_reserved_before_optional_verification() {
    for max in [6, 7] {
        let (dir, p) = fixtures();
        let models = vec![
            json!({"value":ASTRA,"supportedEffortLevels":["xhigh"]}),
            json!({"value":SOL}),
            json!({"value":"gpt-6.2-astra"}),
            json!({"value":"gpt-6.1-terra"}),
        ];
        let mut opts = options(TeamLead::Astra);
        opts.limit = 4;
        opts.max_calls = Some(max);
        opts.workspace = Some(WorkspaceExecutor {
            model: NEON.into(),
            effort: None,
        });
        opts.workers = vec![
            NEON.into(),
            SOL.into(),
            "gpt-6.2-astra".into(),
            "gpt-6.1-terra".into(),
        ];
        opts.validate().unwrap();
        let prompt = "Implement the example";
        let mut run = TeamRun::new(opts, NEON.into(), prompt);
        let catalog = routing::Catalog::discover(&p, &models, &mut run)
            .await
            .unwrap();
        let cards = catalog.candidates(&run).unwrap();
        for name in run.options.workers.clone() {
            let mut a = routing::extra(
                &run,
                &cards,
                name,
                "coding",
                "Completed fixture task".into(),
                "production",
                vec![],
            )
            .unwrap();
            a.state = AgentState::Done;
            a.output = "done".into();
            run.agents.push(a);
        }
        run.calls = Some(5);
        run.phase = TeamPhase::Reviewing;
        let mut job = Job::review(
            p,
            run,
            json!({"request":prompt}),
            "verified workspace evidence".into(),
            ReviewContext {
                pack: None,
                db: db(),
                cwd: dir.path().into(),
                models,
                changes: Value::Null,
                catalog: Some(catalog),
                images: vec![],
            },
        );
        let r = loop {
            if let Update::Finished(s) = job.next().await {
                break s.unwrap().run;
            }
        };
        assert_eq!(r.calls, Some(max));
        assert_eq!(r.agents.len(), if max == 6 { 4 } else { 5 });
        assert!(r.agents.iter().all(|a| a.state == AgentState::Done));
        assert!(r.answer.contains(ASTRA), "{r:?}");
    }
}

#[tokio::test]
async fn exhausted_review_lead_is_never_called_even_without_a_verifier() {
    for verify in [true, false] {
        let (dir, p) = fixtures();
        let mut opts = options(TeamLead::Neon);
        opts.workspace = Some(WorkspaceExecutor {
            model: NEON.into(),
            effort: None,
        });
        let (prepared, _) = prepare(&p, opts, "test").await;
        let mut run = prepared.unwrap();
        run.options.share_changes = Some(verify);
        std::fs::write(dir.path().join("depleted"), "Gemini Models").unwrap();
        assert!(p.catalog().await.limits.iter().any(|w| w.remaining == 0));
        let err = review(&p, run, "test").await.unwrap_err();
        assert!(err.to_string().contains("exhausted"), "{err:#}");
        assert!(!dir.path().join("synthesis").exists());
    }
}

#[tokio::test]
async fn antigravity_only_neon_teams_plan_run_and_review_with_one_available_specialist() {
    for manual in [true, false] {
        let (dir, p) = fixtures();
        let p = p.without_codex();
        let exe = dir.path().join("agent");
        let mock = std::fs::read_to_string(&exe).unwrap();
        std::fs::write(
            &exe,
            mock.replace("usedModels=[other]", "usedModels=['T1']")
                .lines()
                .filter(|line| !line.contains("print('claude-sonnet-"))
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();
        let mut opts = options(TeamLead::Neon);
        let worker = "claude-opus-5-5-high";
        if manual {
            opts.workers = vec![worker.into()];
        }
        opts.workspace = Some(WorkspaceExecutor {
            model: NEON.into(),
            effort: None,
        });
        let prompt = "Implement and validate the feature route-opus";
        let (prepared, _) = prepare(&p, opts.clone(), prompt).await;
        let run = prepared.unwrap();
        assert_eq!(run.agents.len(), 1);
        assert_eq!(run.agents[0].model, worker);
        assert_eq!(run.agents[0].state, AgentState::Done);
        assert_eq!(run.phase, TeamPhase::Executing);
        let reviewed = review(&p, run, prompt).await.unwrap();
        assert!(reviewed.answer.contains(NEON), "{reviewed:?}");
        std::fs::write(dir.path().join("depleted"), "Claude Models").unwrap();
        let (result, _) = prepare(&p, opts, prompt).await;
        let error = result.unwrap_err().to_string();
        assert!(
            error.contains(if manual {
                "exhausted"
            } else {
                "No available specialists"
            }),
            "{error}"
        );
    }
}

#[tokio::test]
async fn unavailable_codex_catalog_only_allows_rosters_without_gpt_dependencies() {
    for scenario in ["list-offline", "list-empty"] {
        let (dir, providers) = fixtures();
        std::fs::write(dir.path().join(scenario), "").unwrap();
        let mut opts = options(TeamLead::Neon);
        opts.workspace = Some(WorkspaceExecutor {
            model: NEON.into(),
            effort: None,
        });
        for choice in ["automatic", "claude", "gpt", "astra", "executor"] {
            let mut selected = opts.clone();
            match choice {
                "claude" => selected.workers = vec!["claude-opus-5-5-high".into()],
                "gpt" => selected.workers = vec![SOL.into()],
                "astra" => selected.lead = TeamLead::Astra,
                "executor" => {
                    selected.workspace = Some(WorkspaceExecutor {
                        model: SOL.into(),
                        effort: None,
                    })
                }
                _ => {}
            }
            let mut run = TeamRun::new(selected, NEON.into(), "test");
            let catalog = routing::Catalog::discover(&providers, &[], &mut run).await;
            if matches!(choice, "automatic" | "claude") {
                let cards = catalog.unwrap().candidates(&run).unwrap();
                assert!(!cards.is_empty());
                assert!(cards.keys().all(|id| !id.starts_with("gpt-")));
                assert!(
                    run.warnings
                        .iter()
                        .any(|w| w.contains("GPT discovery failed"))
                );
            } else {
                assert!(catalog.is_err(), "{choice}");
            }
        }
    }
}

#[tokio::test]
async fn quota_zero_survives_unknown_and_only_positive_usage_releases_the_lead() {
    for recovered in [false, true] {
        let (dir, p) = fixtures();
        let positive = dir.path().join("quota-ok");
        std::fs::write(&positive, "").unwrap();
        let options = with_executor("claude-sonnet-5-5-medium");
        let mut run = TeamRun::new(options, "claude-sonnet-5-5-medium".into(), "test");
        let models = vec![json!({"value":SOL})];
        let mut catalog = routing::Catalog::discover(&p, &models, &mut run)
            .await
            .unwrap();
        std::fs::remove_file(&positive).unwrap();
        let marker = dir.path().join("depleted");
        std::fs::write(&marker, "Gemini Models").unwrap();
        catalog
            .refresh_executor_after_plan(&p, &models, &run)
            .await
            .unwrap();
        std::fs::remove_file(marker).unwrap();
        if recovered {
            std::fs::write(&positive, "").unwrap();
        }
        let mut job = Job::review(
            p,
            run,
            json!({"request":"test"}),
            "verified workspace evidence".into(),
            ReviewContext {
                db: db(),
                pack: None,
                cwd: dir.path().into(),
                models,
                changes: Value::Null,
                catalog: Some(catalog),
                images: vec![],
            },
        );
        let outcome = loop {
            if let Update::Finished(r) = job.next().await {
                break r;
            }
        };
        if !recovered {
            assert!(outcome.unwrap_err().to_string().contains("exhausted"));
        }
        assert_eq!(dir.path().join("synthesis").exists(), recovered);
    }
}

#[tokio::test]
async fn provider_recovery_during_review_cannot_expand_the_approved_roster() {
    let (dir, p) = fixtures();
    let mut run = TeamRun::new(with_executor(NEON), NEON.into(), "Implement a feature");
    std::fs::write(dir.path().join("list-offline"), "").unwrap();
    let catalog = routing::Catalog::discover(&p, &[], &mut run).await.unwrap();
    std::fs::remove_file(dir.path().join("list-offline")).unwrap();
    std::fs::remove_file(dir.path().join("asked-models")).unwrap();
    let review = routing::Catalog::for_review(&p, &[], &run, Some(&catalog))
        .await
        .unwrap()
        .unwrap();
    assert!(!dir.path().join("asked-models").exists());
    assert!(review.cards.keys().all(|id| !id.starts_with("gpt-")));
}
