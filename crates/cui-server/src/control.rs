//! Local control socket (`control.sock`, mode 0600, caller uid checked). The `exui` CLI uses
//! it to get a one-time login URL, approve device codes, read status and stop the server.
//! It's the only way to sign in without an already signed-in device.

use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};

use crate::state::AppState;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum ControlCmd {
    LoginUrl,
    Approve { code: String },
    Codes,
    Status,
    Stop,
}

pub async fn listen(path: &Path, state: AppState) -> Result<()> {
    state.engine.paths.ensure_socket_dir()?;
    if path.exists() {
        // A stale socket from a crash (the single-instance lock guarantees nobody is serving).
        std::fs::remove_file(path).ok();
    }
    let listener = UnixListener::bind(path).with_context(|| format!("bind {}", path.display()))?;
    cui_engine::paths::set_mode(path, 0o600)?;
    let my_uid = unsafe { libc::getuid() };
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                continue;
            };
            match stream.peer_cred() {
                Ok(cred) if cred.uid() == my_uid => {}
                _ => {
                    tracing::warn!("rejected control connection from another user");
                    continue;
                }
            }
            let st = state.clone();
            tokio::spawn(async move {
                if let Err(e) = handle(stream, st).await {
                    tracing::debug!(error = %e, "control connection error");
                }
            });
        }
    });
    Ok(())
}

async fn handle(stream: UnixStream, s: AppState) -> Result<()> {
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    let Some(line) = lines.next_line().await? else {
        return Ok(());
    };
    let cmd = serde_json::from_str::<ControlCmd>(&line);
    let _permit = if matches!(
        cmd,
        Ok(ControlCmd::LoginUrl | ControlCmd::Approve { .. } | ControlCmd::Stop)
    ) {
        match s.update_gate.enter() {
            Ok(permit) => Some(permit),
            Err(e) => {
                let reply = json!({"ok":false,"code":e.code,"error":e.message});
                write.write_all(format!("{reply}\n").as_bytes()).await?;
                return Ok(());
            }
        }
    } else {
        None
    };
    let reply: Value = match cmd {
        Ok(ControlCmd::LoginUrl) => {
            let token = s.auth.issue_login_token();
            json!({"ok": true, "url": format!("http://localhost:{}/login#t={token}", s.port)})
        }
        Ok(ControlCmd::Approve { code }) => {
            match s.auth.approve_code(&code, Some("cli".into())).await {
                Ok(name) => json!({"ok": true, "deviceName": name}),
                Err(e) => json!({"ok": false, "error": e.message}),
            }
        }
        Ok(ControlCmd::Codes) => json!({"ok": true, "codes": s.auth.pending_codes()}),
        Ok(ControlCmd::Status) => json!({
            "ok": true,
            "version": env!("CARGO_PKG_VERSION"),
            "pid": std::process::id(),
            "port": s.port,
            "live": s.engine.sessions.statuses().len(),
            "terminals": s.engine.ptys.list().len(),
        }),
        Ok(ControlCmd::Stop) => {
            s.shutdown.notify_waiters();
            json!({"ok": true})
        }
        Err(e) => json!({"ok": false, "error": format!("bad command: {e}")}),
    };
    write.write_all(format!("{reply}\n").as_bytes()).await?;
    Ok(())
}

/// Client side, used by the `exui` CLI.
pub async fn request(path: &Path, cmd: &ControlCmd) -> Result<Value> {
    let stream = UnixStream::connect(path)
        .await
        .with_context(|| "ExUI isn't running (no control socket)")?;
    let (read, mut write) = stream.into_split();
    write
        .write_all(format!("{}\n", serde_json::to_string(cmd)?).as_bytes())
        .await?;
    let mut lines = BufReader::new(read).lines();
    let line = lines.next_line().await?.context("no reply from ExUI")?;
    let response: Value = serde_json::from_str(&line)?;
    if response["code"] == "updating" && !matches!(cmd, ControlCmd::LoginUrl) {
        anyhow::bail!(crate::idle::UPDATING);
    }
    Ok(response)
}
