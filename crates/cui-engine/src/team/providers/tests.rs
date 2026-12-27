use super::*;
use std::os::unix::fs::PermissionsExt;
use tokio::time::sleep;

// One-shot, isolated JSONL endpoints. The fake CLIs cannot see the user's
// profile and leave a receipt only after a prompt actually crosses the pipe.
fn fixture() -> (tempfile::TempDir, Providers) {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("advisor");
    std::fs::write(&exe, r#"#!/usr/bin/env python3
import sys,json,os
def emit(obj):
    print(json.dumps(obj),flush=True)
def read():
    return json.loads(sys.stdin.readline())
def marker():
    with open(os.path.join(os.environ['HOME'],'submitted'),'w') as f: f.write('yes')
if sys.argv[1]=='app-server':
    assert '--disable' in sys.argv and 'plugins' in sys.argv
    assert read()['method']=='initialize'
    emit(dict(id=1,result={}))
    assert read()['method']=='initialized'
    req=read()
    if req['method']=='model/list':
        assert req['params']=={'limit':100}
        emit(dict(id=2,result=dict(data=[dict(model='gpt-hidden',hidden=True)],nextCursor='second')))
        req=read()
        assert req['method']=='model/list' and req['params']['cursor']=='second'
        emit(dict(id=3,result=dict(data=[dict(model='gpt-current',supportedReasoningEfforts=[dict(reasoningEffort='low')])])))
        sys.exit(0)
    model=req['params']['model']
    assert req['method']=='thread/start'
    if model=='gpt-auth':
        emit(dict(id=2,error=dict(code=401,message='secret diagnostic')))
        sys.exit(0)
    emit(dict(id=2,result=dict(isolatedDynamicTools=True,model=model,modelProvider='fixture',
        reasoningEffort='xhigh',thread=dict(ephemeral=True,id='f'))))
    req=read()
    marker()
    assert req['method']=='turn/start' and req['params']['effort']=='low'
    emit(dict(id=3,result=dict(turn=dict(id='t'))))
    turn=dict(id='t',status='completed')
    if model=='gpt-tool':
        emit(dict(method='item/started',params=dict(threadId='f',turnId='t',item=dict(type='commandExecution'))))
    if model=='gpt-limit':
        turn.update(status='failed',error=dict(codexErrorInfo=dict(responseTooManyFailedAttempts=dict(httpStatusCode=429)),
            retryAfterSeconds=1900,message='secret diagnostic'))
    if model=='gpt-late-error':
        turn.update(error=dict(codexErrorInfo='unauthorized',message='secret diagnostic'))
    if model=='gpt-cut':
        turn.update(finishReason='length')
    if model=='gpt-effort':
        turn.update(effectiveEffort='medium')
    if model=='gpt-model':
        turn.update(model='gpt-other')
    if model=='gpt-realized':
        turn.update(effectiveEffort='low')
    if model=='gpt-interrupted':
        turn.update(status='interrupted')
    if model=='gpt-denied':
        emit(dict(method='error',params=dict(threadId='f',turnId='t',willRetry=False,
            error=dict(codexErrorInfo='inferenceHookDenied',message='secret diagnostic'))))
    for tid,total in [('t',77),('t',92),('unrelated',5)]:
        emit(dict(method='thread/tokenUsage/updated',params=dict(threadId='f',turnId=tid,
            tokenUsage=dict(total=dict(totalTokens=total)))))
    emit(dict(method='item/completed',params=dict(threadId='f',turnId='t',
        item=dict(type='agentMessage',phase='final_answer',text='full answer'))))
    if model=='gpt-broken':sys.exit(1)
    emit(dict(method='turn/completed',params=dict(threadId='f',turn=turn)))
    if model=='gpt-bad-exit':sys.exit(2)
    if model=='gpt-late-route':emit(dict(method='model/rerouted'))
    if model=='gpt-late-usage':
        emit(dict(method='thread/tokenUsage/updated',params=dict(threadId='f',turnId='t',
            tokenUsage=dict(total=dict(totalTokens=110)))))

else:
    model=sys.argv[sys.argv.index('--model')+1]
    assert sys.argv[sys.argv.index('--print-timeout')+1]=='0s'
    if model=='gemini-denied-high':
        emit(dict(event='result',result=dict(status='ERROR',error=dict(code='UNAUTHENTICATED'))))
        sys.exit(0)
    emit(dict(event='init',init=dict(model=model,permission_mode='plan')))
    req=read()
    marker()
    assert req['event']=='user'
    result=dict(status='SUCCESS',response='useful',usage=dict(total_tokens=119))
    if model=='gemini-utf8-high':
        result.update(structured_output=dict(outcome='completed',report='検証🌟'*26000+'END'))
    if model=='gemini-cut-high':
        result.update(finish_reason='MAX_TOKENS')
    if model=='gemini-oversize-high':
        result.update(response='x'*262145)
    if model=='gemini-broken-high':sys.exit(0)
    if model=='gemini-unavailable-high':
        result.update(status='ERROR',error=dict(code='UNAUTHENTICATED',message='secret diagnostic'))
    if model=='claude-sonnet-limit-high':
        result.update(status='ERROR',error=dict(code=429,message='secret diagnostic',retry_after=1900))
    emit(dict(event='result',result=result))
    if model=='gemini-late-error-high':
        emit(dict(event='error',error=dict(message='secret diagnostic')))
    if model=='gemini-exit-high':sys.exit(3)
"#).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
    let env = BTreeMap::from([
        ("HOME".into(), dir.path().to_string_lossy().into_owned()),
        (
            "PATH".into(),
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()),
        ),
    ]);
    (dir, Providers::fixture(exe.clone(), exe, env))
}

fn request(model: &str) -> Dispatch<'_> {
    Dispatch {
        model,
        effort: Some(if model.starts_with("gpt-") {
            "low"
        } else {
            "high"
        }),
        prompt: "fixture",
        images: &[],
        schema: None,
        lead: false,
    }
}

async fn dispatch(providers: &Providers, model: &str) -> Result<Reply> {
    providers
        .dispatch(request(model), async { Ok(()) }, |_| {})
        .await
}

#[tokio::test]
async fn discovery_refreshes_all_pages_and_hides_unlisted_models() {
    let (dir, mut providers) = fixture();
    providers.model_provider = "test-catalog".into();
    let catalog = providers
        .fresh_models(&[json!({"value":"stale"})])
        .await
        .unwrap();
    assert_eq!(catalog.len(), 1);
    assert_eq!(catalog[0]["value"], "gpt-current");
    assert_eq!(catalog[0]["supportedEffortLevels"], json!(["low"]));
    assert!(!dir.path().join("submitted").exists());
}

#[tokio::test]
async fn no_egress_on_revocation_auth_error_or_route_mismatch() {
    let (dir, providers) = fixture();
    for model in ["gemini-example-high", "gpt-example"] {
        let mut admitted = false;
        let err = providers
            .dispatch(request(model), async { bail!("revoked") }, |_| {
                admitted = true
            })
            .await
            .unwrap_err();
        assert!(admitted);
        assert_eq!(failure_kind(&err), FailureKind::Rejected);
        assert_eq!(err.to_string(), "revoked");
    }
    let auth = dispatch(&providers, "gemini-denied-high")
        .await
        .unwrap_err();
    assert_eq!(failure_kind(&auth), FailureKind::Unavailable);
    let auth = dispatch(&providers, "gpt-auth").await.unwrap_err();
    assert_eq!(failure_kind(&auth), FailureKind::Unavailable);
    for model in ["gemini-pro-orchestrator-neon", "gemini-example-low"] {
        let err = dispatch(&providers, model).await.unwrap_err();
        assert_eq!(failure_kind(&err), FailureKind::Rejected);
    }
    assert!(!dir.path().join("submitted").exists());
}

#[tokio::test]
async fn telemetry_uses_cumulative_tokens_only_and_ignores_thread_defaults() {
    let (_dir, providers) = fixture();
    let reply = dispatch(&providers, "gpt-ok").await.unwrap();
    assert_eq!(reply.text, "full answer");
    assert_eq!(reply.effective_effort, None);
    assert_eq!(reply.total_tokens, Some(92));
    let reply = dispatch(&providers, "gpt-late-usage").await.unwrap();
    assert_eq!(reply.total_tokens, Some(110));
    let reply = dispatch(&providers, "gpt-realized").await.unwrap();
    assert_eq!(reply.effective_effort.as_deref(), Some("low"));
    let reply = dispatch(&providers, "claude-opus-example-high")
        .await
        .unwrap();
    assert_eq!(reply.text, "useful");
    assert_eq!(reply.total_tokens, Some(119));
}

#[tokio::test]
async fn complete_unicode_artifact_survives_wire_expansion() {
    let (_dir, providers) = fixture();
    let schema = json!({"type":"object"});
    let reply = providers
        .dispatch(
            Dispatch {
                schema: Some(&schema),
                ..request("gemini-utf8-high")
            },
            async { Ok(()) },
            |_| {},
        )
        .await
        .unwrap();
    let parsed: Value = serde_json::from_str(&reply.text).unwrap();
    assert_eq!(parsed["report"], format!("{}END", "検証🌟".repeat(26000)));
    let bytes = "日".repeat(87000) + "END";
    let escaped = serde_json::to_string(&json!({"report":bytes}))
        .unwrap()
        .replace("日", "\\u65e5");
    let original = checked_text(&escaped, true).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&original).unwrap()["report"],
        bytes
    );
    assert!(checked_text(&escaped, false).is_err());
}

#[tokio::test]
async fn terminal_failures_never_become_success_or_leak_diagnostics() {
    use FailureKind::*;
    let (_dir, providers) = fixture();
    for (model, expected) in [
        ("gpt-tool", Rejected),
        ("gpt-late-route", Rejected),
        ("gpt-cut", Incomplete),
        ("gpt-broken", Incomplete),
        ("gpt-bad-exit", Incomplete),
        ("gpt-effort", Rejected),
        ("gpt-model", Rejected),
        ("gpt-late-error", Unavailable),
        ("gpt-interrupted", Rejected),
        ("gpt-denied", Rejected),
        ("gemini-broken-high", Incomplete),
        ("gemini-cut-high", Incomplete),
        ("gemini-oversize-high", Incomplete),
        ("gemini-unavailable-high", Unavailable),
        ("gemini-exit-high", Incomplete),
        ("gemini-late-error-high", Rejected),
    ] {
        let err = dispatch(&providers, model).await.unwrap_err();
        assert_eq!(failure_kind(&err), expected, "{model}: {err}");
        assert!(!format!("{err:#}").contains("secret diagnostic"));
    }
}

#[tokio::test]
async fn rate_limited_siblings_wait_without_holding_slots_or_stalling_other_accounts() {
    for (model, affected, other) in [
        ("claude-sonnet-limit-high", "gemini-example-high", "gpt-ok"),
        ("gpt-limit", "gpt-ok", "claude-opus-example-high"),
    ] {
        let (_dir, providers) = fixture();
        let limited = dispatch(&providers, model).await.unwrap_err();
        assert_eq!(failure_kind(&limited), FailureKind::RateLimited);
        assert!(!format!("{limited:#}").contains("secret diagnostic"));
        let mut admitted = false;
        let err = timeout(
            Duration::from_secs(1),
            providers.dispatch(request(affected), async { Ok(()) }, |_| admitted = true),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert_eq!(failure_kind(&err), FailureKind::RateLimited);
        assert!(!admitted);
        assert!(dispatch(&providers, other).await.is_ok());
    }
}

#[tokio::test]
async fn bounded_lanes_reserve_leaves_and_clean_up_cancelled_waits() {
    let (_dir, providers) = fixture();
    let pools = &providers.pools;
    let mut held = Vec::new();
    for account in [Transport::Codex, Transport::Antigravity] {
        for _ in 0..2 {
            held.push(pools.acquire(account, true).await.unwrap());
        }
        assert!(
            timeout(Duration::from_millis(10), pools.acquire(account, true))
                .await
                .is_err()
        );
        held.push(pools.acquire(account, false).await.unwrap());
        assert!(
            timeout(Duration::from_millis(10), pools.acquire(account, false))
                .await
                .is_err()
        );
    }
    assert_eq!(held.len(), 6);
    let mut observed = None;
    let pending = providers.dispatch(request("gpt-ok"), async { Ok(()) }, |wait| {
        observed = Some(wait)
    });
    let release = async {
        sleep(Duration::from_millis(30)).await;
        drop(held)
    };
    let (reply, ()) = tokio::join!(pending, release);
    let reply = reply.unwrap();
    assert!(reply.queue_ms >= 25);
    assert_eq!(observed, Some(reply.queue_ms));
    assert!(reply.elapsed_ms > 0);
}

#[tokio::test]
async fn ask_google_acp_sends_images_verifies_route_and_rejects_tools() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("acp-agent");
    std::fs::write(
        &exe,
        r#"#!/usr/bin/env python3
import sys, json, os
def emit(v): print(json.dumps(v), flush=True)
def read(): return json.loads(sys.stdin.readline())
assert 'acp' in sys.argv and '--sandbox' in sys.argv and '--settings' in sys.argv
settings = json.loads(sys.argv[sys.argv.index('--settings') + 1])
assert 'write_file(*)' in settings['permissions']['deny']
assert read()['method'] == 'initialize'
emit(dict(jsonrpc='2.0', id=1, result=dict(protocolVersion=1, agentCapabilities=dict(promptCapabilities=dict(image=True)))))
assert read()['method'] == 'session/new'
emit(dict(jsonrpc='2.0', id=2, result=dict(sessionId='s1', models=dict(availableModels=[
    dict(modelId='gemini-4-neon-xhigh', name='Gemini Neon (XHigh)'),
    dict(modelId='gemini-tool-high', name='Tool Test'),
]))))
sm = read()
assert sm['method'] == 'session/set_model'
emit(dict(jsonrpc='2.0', id=3, result={}))
mode = read()
assert mode['method'] == 'session/set_mode' and mode['params']['modeId'] == 'plan'
emit(dict(jsonrpc='2.0', id=4, result={}))
prompt = read()
assert prompt['method'] == 'session/prompt'
blocks = prompt['params']['prompt']
assert any(b.get('type') == 'image' and b.get('mimeType') == 'image/png' and b.get('data') == 'AAAA' for b in blocks)
if sm['params']['modelId'] == 'gemini-tool-high':
    emit(dict(jsonrpc='2.0', method='session/update', params=dict(sessionId='s1', update=dict(sessionUpdate='tool_call'))))
    sys.exit(0)
emit(dict(jsonrpc='2.0', method='session/update', params=dict(sessionId='s1', update=dict(sessionUpdate='agent_message_chunk', content=dict(type='text', text='```json\n{\"ok\":true}\n```')))))
emit(dict(jsonrpc='2.0', id=5, result=dict(stopReason='end_turn', usage=dict(totalTokens=42))))
close = read()
assert close['method'] == 'session/close'
emit(dict(jsonrpc='2.0', id=6, result={}))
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
    let img = crate::team::ImageAttachment {
        media_type: "image/png".into(),
        data: "AAAA".into(),
    };
    let schema = json!({"type":"object"});
    let reply = providers
        .dispatch(
            Dispatch {
                model: "gemini-4-neon-xhigh",
                effort: None,
                prompt: "describe",
                images: std::slice::from_ref(&img),
                schema: Some(&schema),
                lead: false,
            },
            async { Ok(()) },
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(reply.text, r#"{"ok":true}"#);
    assert_eq!(reply.total_tokens, Some(42));

    let err = providers
        .dispatch(
            Dispatch {
                model: "gemini-tool-high",
                effort: None,
                prompt: "describe",
                images: &[img],
                schema: Some(&schema),
                lead: false,
            },
            async { Ok(()) },
            |_| {},
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("extra tool"), "{err}");
}

#[tokio::test]
async fn ask_codex_forwards_images_as_data_urls() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("codex-img");
    std::fs::write(
        &exe,
        r#"#!/usr/bin/env python3
import sys, json
def emit(v): print(json.dumps(v), flush=True)
def read(): return json.loads(sys.stdin.readline())
assert read()['method'] == 'initialize'
emit(dict(id=1, result={}))
assert read()['method'] == 'initialized'
p = read()['params']
emit(dict(id=2, result=dict(isolatedDynamicTools=True, model=p['model'], modelProvider='fixture', thread=dict(ephemeral=True, id='f'))))
turn = read()['params']
assert any(b.get('type') == 'image' and b.get('url') == 'data:image/png;base64,BBBB' for b in turn['input'])
emit(dict(id=3, result=dict(turn=dict(id='t'))))
emit(dict(method='item/completed', params=dict(threadId='f', turnId='t', item=dict(type='agentMessage', phase='final_answer', text='saw image'))))
emit(dict(method='turn/completed', params=dict(threadId='f', turn=dict(id='t', status='completed'))))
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
    let img = crate::team::ImageAttachment {
        media_type: "image/png".into(),
        data: "BBBB".into(),
    };
    let reply = providers
        .dispatch(
            Dispatch {
                model: "gpt-6.2-sol",
                effort: Some("low"),
                prompt: "inspect",
                images: &[img],
                schema: None,
                lead: false,
            },
            async { Ok(()) },
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(reply.text, "saw image");
}

#[tokio::test]
async fn google_models_falls_back_to_acp_on_transient_failure_but_stops_on_auth_error() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("agy-discover");
    std::fs::write(
        &exe,
        r#"#!/usr/bin/env python3
import sys, json, os
mode = open(os.path.join(os.environ['HOME'], 'mode')).read().strip()
if sys.argv[1] == 'models':
    if mode == 'auth':
        sys.stderr.write('You are not logged into Antigravity.\n')
    else:
        sys.stderr.write('Error: timed out waiting for available models (503)\n')
    sys.exit(1)
if 'acp' in sys.argv:
    open(os.path.join(os.environ['HOME'], 'acp-used'), 'w').write('yes')
    assert json.loads(sys.stdin.readline())['method'] == 'initialize'
    print(json.dumps(dict(jsonrpc='2.0', id=1, result=dict(protocolVersion=1, agentCapabilities=dict(promptCapabilities=dict(image=True))))), flush=True)
    assert json.loads(sys.stdin.readline())['method'] == 'session/new'
    print(json.dumps(dict(jsonrpc='2.0', id=2, result=dict(sessionId='s', models=dict(availableModels=[
        dict(modelId='gemini-4-neon-xhigh', name='Gemini Neon (XHigh)'),
        dict(modelId='gemini-pro-orchestrator-neon', name='Orchestrator (Neon)'),
    ])))), flush=True)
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
    std::fs::write(dir.path().join("mode"), "transient").unwrap();
    let models = providers.google_models().await.unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].value, "gemini-4-neon-xhigh");
    assert!(dir.path().join("acp-used").exists());

    std::fs::remove_file(dir.path().join("acp-used")).unwrap();
    std::fs::write(dir.path().join("mode"), "auth").unwrap();
    let err = providers.google_models().await.unwrap_err();
    assert_eq!(failure_kind(&err), FailureKind::Unavailable);
    assert!(!dir.path().join("acp-used").exists());
}

#[test]
fn signals_classifies_transient_503_and_stall_messages_without_overriding_policy() {
    for msg in [
        "failed to get load code assist response: UNAVAILABLE (code 503): The service is currently unavailable.",
        "request failed: stream idle timeout (5m0s): context deadline exceeded",
        "FetchAvailableModels failed: temporarily unavailable",
    ] {
        let f = Failure::provider(&json!({"error": {"message": msg}}), "fallback");
        assert_eq!(f.kind, FailureKind::Transient, "{msg}");
    }
    let denied = Failure::provider(
        &json!({"error": {"code": "PERMISSION_DENIED", "message": "503 service unavailable"}}),
        "fallback",
    );
    assert_eq!(denied.kind, FailureKind::Rejected);
    let auth = Failure::provider(
        &json!({"error": {"status": "UNAUTHENTICATED", "message": "not logged in"}}),
        "fallback",
    );
    assert_eq!(auth.kind, FailureKind::Unavailable);
}

#[tokio::test]
async fn early_exit_classifies_antigravity_stderr_without_leaking_text() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("agy-stderr");
    std::fs::write(
        &exe,
        r#"#!/usr/bin/env python3
import sys
model = sys.argv[sys.argv.index('--model') + 1]
if 'auth' in model:
    sys.stderr.write('You are not logged into Antigravity. SECRET_MARKER\n')
else:
    sys.stderr.write('UNAVAILABLE (code 503): load code assist failed SECRET_MARKER\n')
sys.exit(1)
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
    let err = dispatch(&providers, "gemini-503-high").await.unwrap_err();
    assert_eq!(failure_kind(&err), FailureKind::Transient);
    assert!(!err.to_string().contains("SECRET_MARKER"), "{err}");

    let err = dispatch(&providers, "gemini-auth-high").await.unwrap_err();
    assert_eq!(failure_kind(&err), FailureKind::Unavailable);
    assert!(!err.to_string().contains("SECRET_MARKER"), "{err}");
}

#[tokio::test]
async fn workspace_step_reuses_stream_json_and_acp_sessions_and_drops_on_error() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("agy-session");
    std::fs::write(
        &exe,
        r#"#!/usr/bin/env python3
import sys, json, os
home = os.environ['HOME']
with open(os.path.join(home, 'pids'), 'a') as f:
    f.write(f'{os.getpid()}\n')
def emit(v): print(json.dumps(v), flush=True)
if 'acp' in sys.argv:
    for line in sys.stdin:
        msg = json.loads(line)
        m = msg.get('method')
        if m == 'initialize':
            emit(dict(jsonrpc='2.0', id=msg['id'], result=dict(protocolVersion=1, agentCapabilities=dict(promptCapabilities=dict(image=True)))))
        elif m == 'session/new':
            emit(dict(jsonrpc='2.0', id=msg['id'], result=dict(sessionId='s1', models=dict(availableModels=[dict(modelId='gemini-4-neon-xhigh', name='Neon')]))))
        elif m in ('session/set_model', 'session/set_mode'):
            emit(dict(jsonrpc='2.0', id=msg['id'], result={}))
        elif m == 'session/prompt':
            blocks = msg['params']['prompt']
            has_img = any(b.get('type') == 'image' for b in blocks)
            txt = next((b.get('text', '') for b in blocks if b.get('type') == 'text'), '')
            with open(os.path.join(home, 'acp.jsonl'), 'a') as f:
                f.write(json.dumps(dict(pid=os.getpid(), has_img=has_img, txt=txt)) + '\n')
            emit(dict(jsonrpc='2.0', method='session/update', params=dict(sessionId='s1', update=dict(sessionUpdate='agent_message_chunk', content=dict(type='text', text=json.dumps(dict(action='answer', payload='acp-ok')))))))
            emit(dict(jsonrpc='2.0', id=msg['id'], result=dict(stopReason='end_turn')))
        elif m == 'session/close':
            emit(dict(jsonrpc='2.0', id=msg['id'], result={}))
            break
else:
    model = sys.argv[sys.argv.index('--model') + 1]
    emit(dict(event='init', init=dict(model=model, permission_mode='plan')))
    for line in sys.stdin:
        msg = json.loads(line)
        txt = msg['message']['content']
        with open(os.path.join(home, 'stream.jsonl'), 'a') as f:
            f.write(json.dumps(dict(pid=os.getpid(), txt=txt)) + '\n')
        if 'FAIL_NOW' in txt:
            sys.stderr.write('UNAVAILABLE (code 503)\n')
            sys.exit(1)
        emit(dict(event='result', result=dict(status='SUCCESS', structured_output=dict(action='answer', payload='ok'))))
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
    let schema = json!({"type":"object"});

    // StreamJson reuse + drop on error + respawn with full prompt.
    let mut session = None;
    let r1 = providers
        .workspace_step(
            &mut session,
            "gemini-4-neon-xhigh",
            "FULL_1",
            Some("DELTA_1"),
            &[],
            &schema,
            None,
        )
        .await
        .unwrap();
    assert!(r1.contains("ok"));
    assert!(session.is_some());
    let _ = providers
        .workspace_step(
            &mut session,
            "gemini-4-neon-xhigh",
            "FULL_2",
            Some("DELTA_2"),
            &[],
            &schema,
            None,
        )
        .await
        .unwrap();
    let err = providers
        .workspace_step(
            &mut session,
            "gemini-4-neon-xhigh",
            "FULL_FAIL",
            Some("FAIL_NOW"),
            &[],
            &schema,
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(failure_kind(&err), FailureKind::Transient);
    assert!(session.is_none());
    let _ = providers
        .workspace_step(
            &mut session,
            "gemini-4-neon-xhigh",
            "FULL_3",
            Some("DELTA_3"),
            &[],
            &schema,
            None,
        )
        .await
        .unwrap();
    if let Some(s) = session.take() {
        s.close().await;
    }
    let rows: Vec<Value> = std::fs::read_to_string(dir.path().join("stream.jsonl"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0]["pid"], rows[1]["pid"]);
    assert_eq!(rows[0]["txt"], "FULL_1");
    assert_eq!(rows[1]["txt"], "DELTA_2");
    assert_ne!(rows[1]["pid"], rows[3]["pid"]);
    assert_eq!(rows[3]["txt"], "FULL_3");

    // ACP reuse sends image on step 1 only, delta text on step 2.
    let img = crate::team::ImageAttachment {
        media_type: "image/png".into(),
        data: "AAAA".into(),
    };
    let mut acp = None;
    let _ = providers
        .workspace_step(
            &mut acp,
            "gemini-4-neon-xhigh",
            "ACP_FULL_1",
            Some("ACP_DELTA_1"),
            std::slice::from_ref(&img),
            &schema,
            None,
        )
        .await
        .unwrap();
    let _ = providers
        .workspace_step(
            &mut acp,
            "gemini-4-neon-xhigh",
            "ACP_FULL_2",
            Some("ACP_DELTA_2"),
            std::slice::from_ref(&img),
            &schema,
            None,
        )
        .await
        .unwrap();
    if let Some(s) = acp.take() {
        s.close().await;
    }
    let acp_rows: Vec<Value> = std::fs::read_to_string(dir.path().join("acp.jsonl"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(acp_rows.len(), 2);
    assert_eq!(acp_rows[0]["pid"], acp_rows[1]["pid"]);
    assert_eq!(acp_rows[0]["has_img"], true);
    assert_eq!(acp_rows[1]["has_img"], false);
    assert!(
        acp_rows[1]["txt"]
            .as_str()
            .unwrap()
            .starts_with("ACP_DELTA_2")
    );
}

#[tokio::test]
async fn stream_json_startup_unrecognized_model_falls_back_to_acp_and_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("agy-fallback");
    std::fs::write(
        &exe,
        r#"#!/usr/bin/env python3
import sys, json, os
def emit(v): print(json.dumps(v), flush=True)
if 'acp' in sys.argv:
    open(os.path.join(os.environ['HOME'], 'acp-called'), 'w').write('1')
    for line in sys.stdin:
        msg = json.loads(line)
        m = msg.get('method')
        if m == 'initialize':
            emit(dict(jsonrpc='2.0', id=msg['id'], result=dict(protocolVersion=1, agentCapabilities=dict(promptCapabilities=dict(image=False)))))
        elif m == 'session/new':
            emit(dict(jsonrpc='2.0', id=msg['id'], result=dict(sessionId='s1', models=dict(availableModels=[dict(modelId='gemini-4-neon-xhigh', name='Neon')]))))
        elif m in ('session/set_model', 'session/set_mode'):
            emit(dict(jsonrpc='2.0', id=msg['id'], result={}))
        elif m == 'session/prompt':
            emit(dict(jsonrpc='2.0', method='session/update', params=dict(sessionId='s1', update=dict(sessionUpdate='agent_message_chunk', content=dict(type='text', text='{"ok":true}')))))
            emit(dict(jsonrpc='2.0', id=msg['id'], result=dict(stopReason='end_turn', usage=dict(totalTokens=19))))
        elif m == 'session/close':
            emit(dict(jsonrpc='2.0', id=msg['id'], result={}))
            break
else:
    emit(dict(event='result', result=dict(status='ERROR', error='Print mode: invalid model selection (--model "gemini-4-neon-xhigh" --effort ""): model gemini-4-neon-xhigh is not recognized as a known model or custom model in settings')))
    sys.exit(1)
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
    let schema = json!({"type":"object"});
    let reply = providers
        .dispatch(
            Dispatch {
                model: "gemini-4-neon-xhigh",
                effort: None,
                prompt: "plan",
                images: &[],
                schema: Some(&schema),
                lead: true,
            },
            async { Ok(()) },
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(reply.text, r#"{"ok":true}"#);
    assert_eq!(reply.total_tokens, Some(19));
    assert!(dir.path().join("acp-called").exists());
}

#[tokio::test]
async fn stream_json_startup_unrecognized_model_without_acp_returns_transient() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("agy-no-acp");
    std::fs::write(
        &exe,
        r#"#!/usr/bin/env python3
import sys, json
if 'acp' in sys.argv:
    sys.exit(1)
print(json.dumps(dict(event='result', result=dict(status='ERROR', error='model gemini-4-neon-xhigh is not recognized as a known model or custom model in settings'))), flush=True)
sys.exit(1)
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
    let err = providers
        .dispatch(
            Dispatch {
                model: "gemini-4-neon-xhigh",
                effort: None,
                prompt: "plan",
                images: &[],
                schema: None,
                lead: true,
            },
            async { Ok(()) },
            |_| {},
        )
        .await
        .unwrap_err();
    assert_eq!(failure_kind(&err), FailureKind::Transient, "{err}");
}

#[tokio::test]
async fn workspace_step_falls_back_to_warm_acp_on_stream_json_startup_503() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("agy-ws-fallback");
    std::fs::write(
        &exe,
        r#"#!/usr/bin/env python3
import sys, json, os
home = os.environ['HOME']
def emit(v): print(json.dumps(v), flush=True)
if 'acp' in sys.argv:
    for line in sys.stdin:
        msg = json.loads(line)
        m = msg.get('method')
        if m == 'initialize':
            emit(dict(jsonrpc='2.0', id=msg['id'], result=dict(protocolVersion=1, agentCapabilities=dict(promptCapabilities=dict(image=False)))))
        elif m == 'session/new':
            emit(dict(jsonrpc='2.0', id=msg['id'], result=dict(sessionId='s-warm', models=dict(availableModels=[dict(modelId='gemini-4-neon-xhigh', name='Neon')]))))
        elif m in ('session/set_model', 'session/set_mode'):
            emit(dict(jsonrpc='2.0', id=msg['id'], result={}))
        elif m == 'session/prompt':
            with open(os.path.join(home, 'ws-acp.jsonl'), 'a') as f:
                f.write(json.dumps(dict(pid=os.getpid())) + '\n')
            emit(dict(jsonrpc='2.0', method='session/update', params=dict(sessionId='s-warm', update=dict(sessionUpdate='agent_message_chunk', content=dict(type='text', text=json.dumps(dict(action='answer', payload='ok')))))))
            emit(dict(jsonrpc='2.0', id=msg['id'], result=dict(stopReason='end_turn')))
        elif m == 'session/close':
            emit(dict(jsonrpc='2.0', id=msg['id'], result={}))
            break
else:
    emit(dict(event='result', result=dict(status='ERROR', error='model gemini-4-neon-xhigh is not recognized as a known model or custom model in settings')))
    sys.exit(1)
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
    let schema = json!({"type":"object"});
    let mut session = None;
    let r1 = providers
        .workspace_step(
            &mut session,
            "gemini-4-neon-xhigh",
            "STEP_1",
            None,
            &[],
            &schema,
            None,
        )
        .await
        .unwrap();
    assert!(r1.contains("ok"));
    let r2 = providers
        .workspace_step(
            &mut session,
            "gemini-4-neon-xhigh",
            "STEP_2",
            Some("DELTA_2"),
            &[],
            &schema,
            None,
        )
        .await
        .unwrap();
    assert!(r2.contains("ok"));
    if let Some(s) = session.take() {
        s.close().await;
    }
    let rows: Vec<Value> = std::fs::read_to_string(dir.path().join("ws-acp.jsonl"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["pid"], rows[1]["pid"]);
}

#[tokio::test]
async fn adaptive_acp_preference_activates_after_fallback_and_recovers_back_to_stream_json() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("agy-adaptive");
    std::fs::write(
        &exe,
        r#"#!/usr/bin/env python3
import sys, json, os
home = os.environ['HOME']
fail_acp = os.path.exists(os.path.join(home, 'fail-acp'))
def log(kind):
    with open(os.path.join(home, 'log'), 'a') as f:
        f.write(kind + '\n')
def emit(v): print(json.dumps(v), flush=True)
if 'acp' in sys.argv:
    log('acp')
    if fail_acp:
        sys.stderr.write('UNAVAILABLE (code 503): service unavailable\n')
        sys.exit(1)
    for line in sys.stdin:
        msg = json.loads(line)
        m = msg.get('method')
        if m == 'initialize':
            emit(dict(jsonrpc='2.0', id=msg['id'], result=dict(protocolVersion=1, agentCapabilities=dict(promptCapabilities=dict(image=False)))))
        elif m == 'session/new':
            emit(dict(jsonrpc='2.0', id=msg['id'], result=dict(sessionId='s1', models=dict(availableModels=[dict(modelId='gemini-4-neon-xhigh', name='Neon')]))))
        elif m in ('session/set_model', 'session/set_mode'):
            emit(dict(jsonrpc='2.0', id=msg['id'], result={}))
        elif m == 'session/prompt':
            emit(dict(jsonrpc='2.0', method='session/update', params=dict(sessionId='s1', update=dict(sessionUpdate='agent_message_chunk', content=dict(type='text', text='via-acp')))))
            emit(dict(jsonrpc='2.0', id=msg['id'], result=dict(stopReason='end_turn')))
        elif m == 'session/close':
            emit(dict(jsonrpc='2.0', id=msg['id'], result={}))
            break
else:
    log('stream')
    if not fail_acp:
        emit(dict(event='result', result=dict(status='ERROR', error='model gemini-4-neon-xhigh is not recognized as a known model or custom model in settings')))
        sys.exit(1)
    model = sys.argv[sys.argv.index('--model') + 1]
    emit(dict(event='init', init=dict(model=model, permission_mode='plan')))
    sys.stdin.readline()
    emit(dict(event='result', result=dict(status='SUCCESS', response='via-stream')))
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
    let call = || {
        providers.dispatch(
            Dispatch {
                model: "gemini-4-neon-xhigh",
                effort: None,
                prompt: "hello",
                images: &[],
                schema: None,
                lead: false,
            },
            async { Ok(()) },
            |_| {},
        )
    };
    let read_log = || -> Vec<String> {
        std::fs::read_to_string(dir.path().join("log"))
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    };

    // Call 1: stream fails startup -> falls back to acp and marks acp preferred.
    assert_eq!(call().await.unwrap().text, "via-acp");
    assert_eq!(read_log(), vec!["stream", "acp"]);

    // Call 2: goes straight to acp without touching stream-json.
    assert_eq!(call().await.unwrap().text, "via-acp");
    assert_eq!(read_log(), vec!["stream", "acp", "acp"]);

    // Call 3: acp fails with 503 -> clears preference and falls back to stream-json.
    std::fs::write(dir.path().join("fail-acp"), "1").unwrap();
    assert_eq!(call().await.unwrap().text, "via-stream");
    assert_eq!(read_log(), vec!["stream", "acp", "acp", "acp", "stream"]);
}

#[tokio::test]
async fn rate_limits_survive_both_fallback_directions() {
    for (acp_first, fallback) in [(false, false), (false, true), (true, true)] {
        let (d, p) = fixture();
        let f = d.path().join("advisor");
        std::fs::write(
            &f,
            r#"#!/usr/bin/env python3
import json,sys,os
home=os.environ['HOME']
limited={'code':429,'message':'HTTP 429 too many requests','retryAfterSeconds':100}
transient={'code':503,'message':'temporarily unavailable'}
acp='acp' in sys.argv
name="acp" if acp else "stream"
error=transient if os.path.isfile(os.path.join(home,'fail-'+name)) else limited
open(os.path.join(home,'tried-'+name),'w').close()
if acp:
    m=json.loads(sys.stdin.readline())
    print(json.dumps({'jsonrpc':'2.0','id':m['id'],'error':error}),flush=True)
else:
    print(json.dumps({'event':'result','result':{'status':'ERROR','error':error}}),flush=True)
"#,
        )
        .unwrap();
        if acp_first {
            p.pools.mark_acp_preferred();
        }
        if fallback {
            std::fs::write(
                d.path()
                    .join(if acp_first { "fail-acp" } else { "fail-stream" }),
                "yes",
            )
            .unwrap();
        }
        let err = dispatch(&p, "gemini-example-high").await.unwrap_err();
        assert_eq!(failure_kind(&err), FailureKind::RateLimited, "{err:#}");
        assert_eq!(
            err.downcast_ref::<Failure>().unwrap().retry_after,
            Some(Duration::from_secs(100))
        );
        assert_eq!(d.path().join("tried-acp").is_file(), fallback);
        assert!(d.path().join("tried-stream").is_file());
        assert!(p.pools.cooling(Transport::Antigravity));
    }
}

#[tokio::test]
async fn standalone_uses_verified_codex_provider_and_rejects_cross_provider_delivery() {
    for configured in ["openai", "antigravity", "other"] {
        let (dir, mut p) = fixture();
        let root = dir.path().canonicalize().unwrap();
        let cwd = root.join("project");
        std::fs::create_dir(&cwd).unwrap();
        let paths = crate::Paths {
            home: root.clone(),
            data_dir: root.join("data"),
            logs_dir: root.join("logs"),
            claude_dir: root.join("codex"),
            claude_json: root.join("codex/config.toml"),
        };
        paths.ensure_dirs().unwrap();
        let db = crate::store::Db::open_memory(&crate::store::APP_MIGRATIONS.join("\n")).unwrap();
        let workspaces = crate::Workspaces::new(db, paths);
        let added = workspaces.add(&cwd).await.unwrap();
        p.workspaces = Some(workspaces.clone());
        p = p.in_antigravity_workspace(&cwd);
        let exe = dir.path().join("advisor");
        let script = std::fs::read_to_string(&exe)
            .unwrap()
            .replace("modelProvider='fixture'", "modelProvider='openai'")
            .replace(
                "    if req['method']=='model/list':",
                &format!(
                    r#"    if req['method']=='config/read':
        assert req['params']['cwd']==os.path.realpath(os.path.join(os.environ['HOME'],'project'))
        emit(dict(id=req['id'],result=dict(config=dict(model_provider='{configured}'))))
        req=read()
    if req['method']=='model/list':"#
                ),
            );
        std::fs::write(exe, script).unwrap();
        assert!(p.fresh_models(&[]).await.is_err());
        assert!(p.codex_provider().is_none());
        workspaces
            .update(&added, None, Some(true), None)
            .await
            .unwrap();
        let models = p.fresh_models(&[]).await.unwrap();
        assert_eq!(models[0]["value"], "gpt-current");
        assert_eq!(p.codex_provider(), Some(configured));
        assert_eq!(p.accepts_memory(), configured == "openai");
        let result = dispatch(&p, "gpt-current").await;
        if configured == "openai" {
            assert_eq!(result.unwrap().text, "full answer");
        } else {
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("different provider")
            );
        }
        assert_eq!(
            dir.path().join("submitted").exists(),
            configured == "openai"
        );
    }
}
