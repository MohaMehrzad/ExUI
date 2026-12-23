//! Run through scripts/native-harness.mjs with a disposable local provider.
use cui_engine::{
    Db, SessionManager,
    claude::{LaunchOptions, LiveSession, RunState, StartSpec, Subscription, Target},
    env::fallback_env,
    locks::SessionLocks,
};
use serde_json::json;
use std::{path::PathBuf, time::Duration};

async fn prompt(live: &LiveSession, message: &str) -> anyhow::Result<String> {
    let (subscription, _guard) = live.subscribe(None, None);
    let mut rx = match subscription {
        Subscription::Resync { rx, .. } | Subscription::Replay { rx, .. } => rx,
    };
    live.send(
        uuid::Uuid::new_v4().to_string(),
        json!(message),
        None,
        message.to_string(),
    )
    .await?;
    let mut user = None;
    let mut received = false;
    let mut delta = false;
    let mut denied = false;
    loop {
        let (_, line) = tokio::time::timeout(Duration::from_secs(30), rx.recv()).await??;
        let frame: serde_json::Value = serde_json::from_str(&line)?;
        let m = &frame["message"];
        if line.contains("ExUI native test response") {
            received = true;
        }
        if line.contains("content_block_delta") {
            delta = true;
        }
        if m["type"] == "user" {
            user = m["turnId"].as_str().map(str::to_owned);
        }
        if let Some(p) = live.snapshot().pending.first() {
            anyhow::ensure!(
                message == "Decline a test command" && p.tool_name == "Bash" && !denied
            );
            live.answer(
                &p.id,
                json!({"behavior":"deny","message":"Please do nothing instead."}),
                None,
            )
            .await?;
            denied = true;
        }
        if line.contains("turn_result") || live.snapshot().state == RunState::Exited {
            break;
        }
    }
    anyhow::ensure!(
        denied == (message == "Decline a test command"),
        "expected a native command request"
    );
    anyhow::ensure!(received && delta, "Missing streamed assistant reply");
    user.ok_or_else(|| anyhow::anyhow!("No client echo"))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cwd = PathBuf::from(std::env::var("EXUI_TEST_PROJECT")?);
    let home = PathBuf::from(std::env::var("CODEX_HOME")?);
    let config = std::fs::read_to_string(home.join("config.toml"))?;
    anyhow::ensure!(
        config.contains("http://127.0.0.1:")
            && config.contains("model_provider = \"exui_test\"")
            && home.parent() == cwd.parent()
    );
    let manager = SessionManager::new(
        Db::open_app(&cwd.join("test.db"))?,
        fallback_env(&home),
        Some(std::env::var("EXUI_CODEX_BIN")?.into()),
        SessionLocks::default(),
    );
    let spec = |target| StartSpec {
        cwd: cwd.clone(),
        target,
        options: LaunchOptions::default(),
    };
    let live = manager
        .start(spec(Target::New {
            session_id: uuid::Uuid::new_v4().to_string(),
        }))
        .await?;
    let session_id = live.id.clone();
    live.request("set_effort", json!({"effort":"ultra"}))
        .await?;
    prompt(&live, "first native smoke").await?;
    let route: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(
        cwd.parent().unwrap().join("reasoning.jsonl"),
    )?)?;
    // Ultra is a Codex session mode. The provider can receive a different
    // reasoning depth, as specified by the model's multi_agent_reasoning_effort.
    anyhow::ensure!(
        live.snapshot()
            .init
            .as_ref()
            .is_some_and(|v| v["effort"] == "ultra")
    );
    anyhow::ensure!(route["model"] == "gpt-6.2-sol" && route["effort"].is_string());
    println!("Codex session: ultra. Local provider request: {route}");
    live.request("set_permission_mode", json!({"mode":"dontAsk"}))
        .await?;
    live.stop().await;
    let live = manager
        .start(spec(Target::Resume {
            session_id: session_id.clone(),
        }))
        .await?;
    let at = prompt(&live, "second native smoke").await?;
    live.stop().await;
    let fork = manager
        .start(spec(Target::Fork {
            from: session_id.clone(),
            session_id: uuid::Uuid::new_v4().to_string(),
            at: Some(at),
        }))
        .await?;
    anyhow::ensure!(fork.id != session_id);
    prompt(&fork, "fork test").await?;
    let file = cwd.join("exui-check.txt");
    anyhow::ensure!(!file.exists());
    let edit = prompt(&fork, "Create exui-check.txt in this scratch directory").await?;
    anyhow::ensure!(std::fs::read_to_string(&file)? == "Synthetic local test\n");
    let preview = fork
        .request(
            "rewind_files",
            json!({"user_message_id":edit,"dry_run":true}),
        )
        .await?;
    anyhow::ensure!(preview["filesChanged"] == json!(["exui-check.txt"]));
    fork.request(
        "rewind_files",
        json!({"user_message_id":edit,"dry_run":false,"previewToken":preview["previewToken"]}),
    )
    .await?;
    anyhow::ensure!(!file.exists());
    prompt(&fork, "Decline a test command").await?;
    anyhow::ensure!(!cwd.join("denied-sentinel.txt").exists());
    fork.stop().await;
    println!(
        "PASS create, Ultra routing, stream, permission switch, stop, resume, fork, file creation, rewind, denial"
    );
    Ok(())
}
