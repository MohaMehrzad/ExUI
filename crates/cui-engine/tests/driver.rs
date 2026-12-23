//! Drives the real SessionManager against `fake-claude` (no API calls).

use std::path::PathBuf;
use std::time::Duration;

use cui_engine::claude::{
    LaunchOptions, RunState, SessionManager, StartSpec, Subscription, Target,
};
use cui_engine::env::fallback_env;
use cui_engine::locks::SessionLocks;
use cui_engine::store::{APP_MIGRATIONS, Db};
use serde_json::{Value, json};
use tokio::sync::broadcast;

/// Builds fake-claude once per test binary (parallel rebuilds would race with spawning it).
fn fake_claude() -> PathBuf {
    static BIN: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BIN.get_or_init(|| {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "-q", "-p", "fake-claude"])
            .current_dir(&root)
            .status()
            .expect("cargo build fake-claude");
        assert!(status.success());
        root.join("target/debug/fake-claude")
    })
    .clone()
}

async fn manager() -> (SessionManager, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open_app(&dir.path().join("app.db")).unwrap();
    assert!(!APP_MIGRATIONS.is_empty());
    let mut env = fallback_env(dir.path());
    env.vars
        .insert("CODEX_HOME".into(), dir.path().display().to_string());
    (
        SessionManager::new(db, env, Some(fake_claude()), SessionLocks::default()),
        dir,
    )
}

struct Events {
    rx: broadcast::Receiver<(u64, std::sync::Arc<str>)>,
    seen: Vec<Value>,
}

impl Events {
    /// Waits for an event matching `pred`, collecting everything seen.
    async fn until(&mut self, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            match tokio::time::timeout(left, self.rx.recv()).await {
                Ok(Ok((_, raw))) => {
                    let v: Value = serde_json::from_str(&raw).unwrap();
                    self.seen.push(v.clone());
                    if pred(&v) {
                        return v;
                    }
                }
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
                _ => panic!(
                    "timed out waiting for {what}; saw {:#?}",
                    self.seen
                        .iter()
                        .map(|v| v["type"].clone())
                        .collect::<Vec<_>>()
                ),
            }
        }
    }
}

fn is_result(v: &Value) -> bool {
    v["type"] == "turn_result"
}

async fn start(
    m: &SessionManager,
    dir: &tempfile::TempDir,
    mode: Option<&str>,
) -> (cui_engine::claude::LiveSession, Events) {
    let id = uuid::Uuid::new_v4().to_string();
    let live = m
        .start(StartSpec {
            cwd: dir.path().to_owned(),
            target: Target::New { session_id: id },
            options: LaunchOptions {
                permission_mode: mode.map(str::to_owned),
                ..Default::default()
            },
        })
        .await
        .unwrap();
    let (sub, guard) = live.subscribe(None, None);
    std::mem::forget(guard);
    let rx = match sub {
        Subscription::Replay { rx, .. } | Subscription::Resync { rx, .. } => rx,
    };
    let mut ev = Events {
        rx,
        seen: Vec::new(),
    };
    ev.until("capabilities", |v| v["type"] == "capabilities")
        .await;
    (live, ev)
}

#[tokio::test]
async fn streams_a_turn_and_returns_to_idle() {
    let (m, dir) = manager().await;
    let (live, mut ev) = start(&m, &dir, None).await;
    live.send(
        uuid::Uuid::new_v4().to_string(),
        json!("hello"),
        None,
        "hello".into(),
    )
    .await
    .unwrap();
    ev.until("running", |v| {
        v["type"] == "state" && v["state"] == "running"
    })
    .await;
    ev.until("delta", |v| {
        v["type"] == "cli" && v["message"]["event"]["type"] == "content_block_delta"
    })
    .await;
    let r = ev.until("result", is_result).await;
    assert_eq!(r["result"]["subtype"], "success");
    ev.until("idle", |v| v["type"] == "state" && v["state"] == "idle")
        .await;
    let snap = live.snapshot();
    assert_eq!(snap.state, RunState::Idle);
    assert!(
        snap.capabilities.unwrap()["commands"]
            .as_array()
            .unwrap()
            .len()
            >= 3
    );
    assert!(
        snap.inflight.is_empty(),
        "inflight must clear after message_stop"
    );
    live.stop().await;
}

#[tokio::test]
async fn permission_allow_and_deny() {
    let (m, dir) = manager().await;
    let (live, mut ev) = start(&m, &dir, None).await;
    live.send(
        uuid::Uuid::new_v4().to_string(),
        json!("please write a file"),
        None,
        String::new(),
    )
    .await
    .unwrap();
    let req = ev
        .until("permission", |v| v["type"] == "input_requested")
        .await;
    assert_eq!(req["input"]["kind"], "permission");
    assert_eq!(req["input"]["toolName"], "Write");
    assert_eq!(req["input"]["suggestions"][0]["mode"], "acceptEdits");
    assert_eq!(live.snapshot().state, RunState::AwaitingInput);
    let id = req["input"]["id"].as_str().unwrap().to_owned();
    let input = req["input"]["input"].clone();
    live.answer(
        &id,
        json!({"behavior": "allow", "updatedInput": input}),
        Some("test".into()),
    )
    .await
    .unwrap();
    let resolved = ev
        .until("resolved", |v| v["type"] == "input_resolved")
        .await;
    assert_eq!(resolved["outcome"], "allow");
    // Answering twice is rejected, not sent to the CLI again.
    assert!(
        live.answer(&id, json!({"behavior": "allow", "updatedInput": {}}), None)
            .await
            .is_err()
    );
    ev.until("result", is_result).await;

    live.send(
        uuid::Uuid::new_v4().to_string(),
        json!("write another"),
        None,
        String::new(),
    )
    .await
    .unwrap();
    let req = ev
        .until("permission 2", |v| v["type"] == "input_requested")
        .await;
    let id = req["input"]["id"].as_str().unwrap().to_owned();
    live.answer(
        &id,
        json!({"behavior": "deny", "message": "no thanks"}),
        None,
    )
    .await
    .unwrap();
    ev.until("result", is_result).await;
    let denied = ev
        .seen
        .iter()
        .any(|v| v["type"] == "cli" && v["message"]["message"]["content"][0]["is_error"] == true);
    assert!(denied, "the tool result must report the denial");
    live.stop().await;
}

#[tokio::test]
async fn plan_and_question_cards() {
    let (m, dir) = manager().await;
    let (live, mut ev) = start(&m, &dir, Some("plan")).await;
    assert_eq!(
        live.snapshot().permission_mode,
        None,
        "mode arrives with the first init"
    );
    live.send(
        uuid::Uuid::new_v4().to_string(),
        json!("make a plan"),
        None,
        String::new(),
    )
    .await
    .unwrap();
    let req = ev.until("plan", |v| v["type"] == "input_requested").await;
    assert_eq!(req["input"]["kind"], "plan");
    assert!(
        req["input"]["input"]["plan"]
            .as_str()
            .unwrap()
            .contains("README")
    );
    let id = req["input"]["id"].as_str().unwrap().to_owned();
    live.answer(
        &id,
        json!({"behavior": "allow", "updatedInput": req["input"]["input"]}),
        None,
    )
    .await
    .unwrap();
    // Approve + auto-accept: the host switches the mode right after the approval.
    live.request("set_permission_mode", json!({"mode": "acceptEdits"}))
        .await
        .unwrap();
    ev.until("result", is_result).await;
    ev.until("mode", |v| {
        v["type"] == "state" && v["permission_mode"] == "acceptEdits"
    })
    .await;

    live.send(
        uuid::Uuid::new_v4().to_string(),
        json!("ask me a question"),
        None,
        String::new(),
    )
    .await
    .unwrap();
    let req = ev
        .until("question", |v| v["type"] == "input_requested")
        .await;
    assert_eq!(req["input"]["kind"], "question");
    let mut updated = req["input"]["input"].clone();
    updated["answers"] = json!({"Which color do you prefer?": "Blue"});
    live.answer(
        req["input"]["id"].as_str().unwrap(),
        json!({"behavior": "allow", "updatedInput": updated}),
        None,
    )
    .await
    .unwrap();
    ev.until("result", is_result).await;
    let said_blue = ev.seen.iter().any(|v| {
        v["type"] == "cli" && v["message"]["type"] == "assistant" && v.to_string().contains("Blue")
    });
    assert!(said_blue);
    live.stop().await;
}

#[tokio::test]
async fn interrupt_and_queue() {
    let (m, dir) = manager().await;
    let (live, mut ev) = start(&m, &dir, None).await;
    live.send(
        uuid::Uuid::new_v4().to_string(),
        json!("be slow please"),
        None,
        String::new(),
    )
    .await
    .unwrap();
    ev.until("delta", |v| {
        v["type"] == "cli" && v["message"]["event"]["type"] == "content_block_delta"
    })
    .await;
    let queued = uuid::Uuid::new_v4().to_string();
    live.send(
        queued.clone(),
        json!("then this"),
        Some(cui_protocol::outbound::Priority::Next),
        "then this".into(),
    )
    .await
    .unwrap();
    ev.until("queued", |v| {
        v["type"] == "queue"
            && v["queue"]
                .as_array()
                .is_some_and(|q| q.iter().any(|m| m["state"] == "queued"))
    })
    .await;
    let reply = live.request("interrupt", json!({})).await.unwrap();
    assert_eq!(reply["still_queued"][0], queued.as_str());
    let r = ev.until("interrupted", is_result).await;
    assert_eq!(r["result"]["subtype"], "error_during_execution");
    // The queued message runs next.
    let r = ev.until("queued turn", is_result).await;
    assert_eq!(r["result"]["subtype"], "success");
    assert!(live.snapshot().queue.is_empty());
    live.stop().await;
}

#[tokio::test]
async fn replay_after_reconnect_and_resync_when_too_old() {
    let (m, dir) = manager().await;
    let (live, mut ev) = start(&m, &dir, None).await;
    live.send(
        uuid::Uuid::new_v4().to_string(),
        json!("hello"),
        None,
        String::new(),
    )
    .await
    .unwrap();
    ev.until("result", is_result).await;
    let (sub, _g) = live.subscribe(Some(3), Some(live.epoch));
    match sub {
        Subscription::Replay { backlog, .. } => {
            assert_eq!(backlog.first().unwrap().0, 4);
            assert!(
                backlog.windows(2).all(|w| w[1].0 == w[0].0 + 1),
                "replay is gap-free"
            );
        }
        Subscription::Resync { .. } => panic!("expected replay"),
    }
    let (sub, _g) = live.subscribe(None, None);
    assert!(
        matches!(sub, Subscription::Resync { .. }),
        "a fresh client gets a snapshot"
    );
    live.stop().await;
}

/// `seq` restarts with every process: a client still holding a `since` from the previous
/// process must get a snapshot, not a replay that silently skips the new process's first events.
#[tokio::test]
async fn since_from_another_process_resyncs() {
    let (m, dir) = manager().await;
    let (live, mut ev) = start(&m, &dir, None).await;
    live.send(
        uuid::Uuid::new_v4().to_string(),
        json!("hello"),
        None,
        String::new(),
    )
    .await
    .unwrap();
    ev.until("result", is_result).await;
    for epoch in [Some(live.epoch - 1), None] {
        let (sub, _g) = live.subscribe(Some(3), epoch);
        assert!(
            matches!(sub, Subscription::Resync { ref snapshot, .. } if snapshot.started_at == live.epoch),
            "since 3 from epoch {epoch:?} must resync"
        );
    }
    // "From this process's first event" needs no epoch.
    let (sub, _g) = live.subscribe(Some(0), None);
    match sub {
        Subscription::Replay { backlog, .. } => assert_eq!(backlog.first().unwrap().0, 1),
        Subscription::Resync { .. } => panic!("since 0 replays from the start"),
    }
    live.stop().await;
}

#[tokio::test]
async fn stop_and_crash_are_reported() {
    let (m, dir) = manager().await;
    let (live, mut ev) = start(&m, &dir, None).await;
    let id = live.id.clone();
    live.stop().await;
    let exit = ev.until("exit", |v| v["type"] == "exited").await;
    assert_eq!(exit["exit"]["expected"], true);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(m.get(&id).is_none(), "stopped sessions are removed");

    let (live, mut ev) = start(&m, &dir, None).await;
    live.send(
        uuid::Uuid::new_v4().to_string(),
        json!("crash now"),
        None,
        String::new(),
    )
    .await
    .unwrap();
    let exit = ev.until("crash", |v| v["type"] == "exited").await;
    assert_eq!(exit["exit"]["expected"], false);
    assert_eq!(exit["exit"]["code"], 3);
    assert!(
        exit["exit"]["stderrTail"]
            .as_str()
            .unwrap()
            .contains("simulated crash")
    );
}
