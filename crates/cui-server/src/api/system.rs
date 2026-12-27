//! Workspaces, folder browsing, git, file suggestions, doctor, terminals.

use std::path::{Path as FsPath, PathBuf};

use axum::Json;
use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Extension, Path, Query, State, WebSocketUpgrade};
use axum::http::StatusCode;
use axum::response::Response;
use cui_engine::doctor::DoctorReport;
use cui_engine::pty::{PtyInfo, PtyKind, PtySpec};
use cui_engine::workspaces::{DirListing, GitStatus, Workspace};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;

use crate::error::{ApiError, ApiResult};
use crate::policy::{Caller, Capability};
use crate::state::AppState;

pub async fn health(State(s): State<AppState>) -> Json<serde_json::Value> {
    Json(json!({"ok": true, "version": env!("CARGO_PKG_VERSION"), "buildId": s.site.build_id}))
}

pub async fn workspaces(State(s): State<AppState>) -> ApiResult<Json<Vec<Workspace>>> {
    Ok(Json(s.engine.workspaces.list(&s.engine.indexer).await?))
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AddWorkspace {
    pub path: String,
}

pub async fn add_workspace(
    State(s): State<AppState>,
    Json(req): Json<AddWorkspace>,
) -> ApiResult<Json<serde_json::Value>> {
    let path = expand(&s, &req.path);
    let added = s
        .engine
        .workspaces
        .add(&path)
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let trusted = s.engine.workspaces.is_trusted(&added).await?;
    Ok(Json(json!({"path": added, "trusted": trusted})))
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PatchWorkspace {
    pub path: String,
    pub pinned: Option<bool>,
    pub trusted: Option<bool>,
    pub hidden: Option<bool>,
}

pub async fn patch_workspace(
    State(s): State<AppState>,
    Extension(caller): Extension<Caller>,
    Json(req): Json<PatchWorkspace>,
) -> ApiResult<StatusCode> {
    if req.trusted.is_some() {
        caller.require(Capability::TrustFolder)?;
    }
    s.engine
        .workspaces
        .update(&req.path, req.pinned, req.trusted, req.hidden)
        .await?;
    if let Some(trusted) = req.trusted {
        let action = if trusted {
            "workspace.trust"
        } else {
            "workspace.untrust"
        };
        let _ = s
            .engine
            .app_db
            .audit(Some(caller.device.id.clone()), action, Some(req.path))
            .await;
    }
    Ok(StatusCode::NO_CONTENT)
}

fn expand(s: &AppState, p: &str) -> PathBuf {
    if p == "~" {
        s.engine.paths.home.clone()
    } else if let Some(rest) = p.strip_prefix("~/") {
        s.engine.paths.home.join(rest)
    } else {
        PathBuf::from(p)
    }
}

#[derive(Deserialize)]
pub struct DirsQuery {
    pub path: Option<String>,
    #[serde(default)]
    pub hidden: bool,
}

pub async fn dirs(
    State(s): State<AppState>,
    Query(q): Query<DirsQuery>,
) -> ApiResult<Json<DirListing>> {
    let path = q.path.as_deref().map(|p| expand(&s, p));
    let listing = cui_engine::workspaces::list_dirs(&s.engine.paths, path.as_deref(), q.hidden)
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    Ok(Json(listing))
}

/// The native macOS folder picker only makes sense in a browser on this Mac (Mac only in
/// `policy::RULES`).
pub async fn choose_folder() -> ApiResult<Json<serde_json::Value>> {
    let path = cui_engine::workspaces::choose_folder().await?;
    Ok(Json(json!({"path": path})))
}

#[derive(Deserialize)]
pub struct PathQuery {
    pub path: String,
}

pub async fn git_status(Query(q): Query<PathQuery>) -> Json<GitStatus> {
    Json(cui_engine::workspaces::git_status(FsPath::new(&q.path)).await)
}

#[derive(Deserialize)]
pub struct SuggestQuery {
    pub cwd: String,
    #[serde(default)]
    pub q: String,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FileSuggestion {
    pub path: String,
    pub is_dir: bool,
}

/// `@` mentions: fuzzy file search in a known workspace (respects .gitignore).
pub async fn suggest_files(
    State(s): State<AppState>,
    Query(q): Query<SuggestQuery>,
) -> ApiResult<Json<Vec<FileSuggestion>>> {
    let root =
        std::fs::canonicalize(&q.cwd).map_err(|_| ApiError::bad_request("Unknown folder."))?;
    let known = s
        .engine
        .workspaces
        .list(&s.engine.indexer)
        .await?
        .into_iter()
        .any(|w| FsPath::new(&w.path) == root);
    if !known {
        return Err(ApiError::forbidden(
            "File search is limited to your workspaces.",
        ));
    }
    let query = q.q.to_lowercase();
    let results = tokio::task::spawn_blocking(move || {
        const MAX_SCAN: usize = 20_000;
        let mut scored: Vec<(i64, FileSuggestion)> = Vec::new();
        let walker = ignore::WalkBuilder::new(&root)
            .hidden(false)
            .git_ignore(true)
            .max_depth(Some(12))
            .build();
        for entry in walker.flatten().take(MAX_SCAN) {
            let Ok(rel) = entry.path().strip_prefix(&root) else {
                continue;
            };
            let rel_s = rel.display().to_string();
            if rel_s.is_empty() || rel_s.starts_with(".git/") || rel_s == ".git" {
                continue;
            }
            if let Some(score) = fuzzy_score(&rel_s.to_lowercase(), &query) {
                let is_dir = entry.file_type().is_some_and(|t| t.is_dir());
                scored.push((
                    score,
                    FileSuggestion {
                        path: if is_dir { format!("{rel_s}/") } else { rel_s },
                        is_dir,
                    },
                ));
            }
        }
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.path.len().cmp(&b.1.path.len()))
        });
        scored
            .into_iter()
            .take(50)
            .map(|(_, f)| f)
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|e| ApiError::from(anyhow::anyhow!(e)))?;
    Ok(Json(results))
}

/// Subsequence match; rewards consecutive hits and matches in the file name.
fn fuzzy_score(hay: &str, needle: &str) -> Option<i64> {
    if needle.is_empty() {
        return Some(-(hay.matches('/').count() as i64));
    }
    let name_start = hay.rfind('/').map(|i| i + 1).unwrap_or(0);
    let mut score = 0i64;
    let mut last: Option<usize> = None;
    let mut chars = hay.char_indices();
    for n in needle.chars() {
        let (i, _) = chars.by_ref().find(|(_, c)| *c == n)?;
        score += 10;
        if last.is_some_and(|l| l + 1 == i) {
            score += 15;
        }
        if i >= name_start {
            score += 5;
        }
        last = Some(i);
    }
    if hay[name_start..].starts_with(needle) {
        score += 50;
    }
    Some(score - hay.len() as i64 / 4)
}

pub async fn doctor(State(s): State<AppState>) -> Json<DoctorReport> {
    Json(s.engine.doctor(true).await)
}

pub async fn reload_env(State(s): State<AppState>) -> Json<serde_json::Value> {
    let env = s.engine.reload_env().await;
    s.engine.notify_config("environment");
    Json(json!({"source": env.source}))
}

pub async fn live(State(s): State<AppState>) -> Json<serde_json::Value> {
    Json(json!({
        "sessions": s.engine.sessions.statuses(),
        "external": s.engine.external_sessions(),
        "terminals": s.engine.ptys.list(),
    }))
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OpenTerminal {
    #[serde(flatten)]
    pub kind: PtyKind,
    pub cwd: Option<String>,
    pub cols: Option<u16>,
    pub rows: Option<u16>,
}

pub async fn open_terminal(
    State(s): State<AppState>,
    Json(req): Json<OpenTerminal>,
) -> ApiResult<Json<PtyInfo>> {
    let mut handoff = None;
    let bin = match req.kind {
        PtyKind::AgyLogin => s.engine.sessions.agy_bin(),
        _ => s.engine.sessions.claude_bin(),
    };
    let cwd: PathBuf = match (&req.kind, &req.cwd) {
        (
            PtyKind::Codex {
                session_id: Some(id),
            },
            _,
        ) => {
            if let Some(existing) = s.engine.ptys.for_session(id) {
                return Ok(Json(existing.info()));
            }
            if let Some(reason) = s.engine.sessions.terminal_unavailable(id).await {
                return Err(ApiError::conflict("terminal_unavailable", reason));
            }
            handoff = s.engine.sessions.get(id);
            let live_cwd = handoff.as_ref().map(|live| live.snapshot().cwd);
            if s.engine
                .external_sessions()
                .iter()
                .any(|e| &e.session_id == id)
            {
                return Err(ApiError::conflict(
                    "external_running",
                    "This session is running in another window.",
                ));
            }
            match live_cwd {
                Some(cwd) => PathBuf::from(cwd),
                None => {
                    let summary = s
                        .engine
                        .indexer
                        .get_fresh(id)
                        .await?
                        .ok_or_else(|| ApiError::not_found("No such session."))?;
                    PathBuf::from(summary.cwd.ok_or_else(|| {
                        ApiError::conflict("missing_folder", "No folder recorded.")
                    })?)
                }
            }
        }
        (_, Some(cwd)) => expand(&s, cwd),
        (_, None) => s.engine.paths.home.clone(),
    };
    if !cwd.is_dir() {
        return Err(ApiError::bad_request(format!(
            "{} doesn't exist.",
            cwd.display()
        )));
    }
    let env: Vec<(String, String)> = s
        .engine
        .sessions
        .environment()
        .child_env()
        .into_iter()
        .collect();
    let launch = s
        .engine
        .ptys
        .reserve(PtySpec {
            kind: req.kind,
            cwd,
            cols: req.cols.unwrap_or(100),
            rows: req.rows.unwrap_or(30),
        })
        .map_err(|e| ApiError::conflict("terminal_failed", e.to_string()))?;
    if let Some(live) = handoff
        && !live.hand_off_to_terminal().await
    {
        return Err(ApiError::conflict(
            "session_busy",
            "The session has active work. Stop it before opening a terminal.",
        ));
    }
    let pty = launch
        .spawn(bin, env)
        .map_err(|e| ApiError::conflict("terminal_failed", e.to_string()))?;
    let info = pty.info();
    if matches!(pty.kind, PtyKind::Login | PtyKind::AgyLogin) {
        // The tab may disconnect or close the dialog before the CLI exits.
        let engine = std::sync::Arc::downgrade(&s.engine);
        tokio::spawn(async move {
            pty.wait_for_exit().await;
            if let Some(engine) = engine.upgrade() {
                engine.control.probes.clear_account_usage();
                engine.notify_config("account");
            }
        });
    }
    Ok(Json(info))
}

pub async fn terminals(State(s): State<AppState>) -> Json<Vec<PtyInfo>> {
    Json(s.engine.ptys.list())
}

pub async fn close_terminal(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    s.engine
        .ptys
        .close(&id)
        .await
        .map_err(|e| ApiError::conflict("terminal_close_failed", e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn terminal_ws(
    State(s): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let pty = s
        .engine
        .ptys
        .get(&id)
        .ok_or_else(|| ApiError::not_found("No such terminal."))?;
    let access = s
        .auth
        .socket_access(&caller.device.id, caller.remote)
        .await?;
    // Close the gap between the policy middleware and registering this connection.
    if caller.remote
        && crate::policy::remote_policy(&s).await == crate::policy::RemotePolicy::ViewOnly
    {
        return Err(ApiError::forbidden("Remote devices are set to View only."));
    }
    Ok(ws.on_upgrade(move |socket| async move {
        tokio::select! {
            biased;
            _ = access.closed() => {},
            _ = pump_terminal(socket, pty) => {},
        }
    }))
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum TermClientMsg {
    Resize { cols: u16, rows: u16 },
    Input { data: String },
}

/// RIS ("reset to initial state"): clears the screen, scrollback and modes before a redraw.
const TERMINAL_RESET: &[u8] = b"\x1bc";

async fn pump_terminal(socket: WebSocket, pty: std::sync::Arc<cui_engine::pty::PtySession>) {
    let (mut tx, mut rx) = socket.split();
    let (replay, mut out, mut exit) = pty.subscribe();
    if !replay.is_empty() && tx.send(Message::Binary(replay.into())).await.is_err() {
        return;
    }
    let writer = pty.clone();
    let (fault, mut pause) = tokio::sync::mpsc::channel::<String>(1);
    let input = async move {
        let mut accepting = true;
        while let Some(Ok(msg)) = rx.next().await {
            if !accepting {
                if matches!(msg, Message::Close(_)) {
                    break;
                }
                continue;
            }
            let result = match msg {
                Message::Binary(b) => writer.write_wait(&b).await,
                Message::Text(t) => match serde_json::from_str::<TermClientMsg>(t.as_str()) {
                    Ok(TermClientMsg::Resize { cols, rows }) => writer.resize(cols, rows),
                    Ok(TermClientMsg::Input { data }) => writer.write_wait(data.as_bytes()).await,
                    Err(_) => continue,
                },
                Message::Close(_) => break,
                _ => continue,
            };
            if let Err(e) = result {
                accepting = false;
                let _ = fault.send(e.to_string()).await;
            }
        }
    };
    tokio::pin!(input);
    let failure = pty.input_failed();
    tokio::pin!(failure);
    let mut reading = true;
    loop {
        let code = *exit.borrow_and_update();
        // No new chunks can be published after exit. Deliver the entire queue
        // before telling the client to tear down its view.
        if let Some(code) = code
            && out.is_empty()
        {
            let _ = tx
                .send(Message::Text(
                    json!({"type":"exit","code":code}).to_string().into(),
                ))
                .await;
            break;
        }
        tokio::select! {
            _ = &mut input => break,
            Some(error) = pause.recv(), if reading => {
                reading = false;
                if tx.send(Message::Text(json!({"type":"input_error","message":error}).to_string().into())).await.is_err() { break; }
            }
            _ = &mut failure, if reading => {
                reading = false;
                if tx.send(Message::Text(json!({"type":"input_error","message":"The terminal could not accept all input."}).to_string().into())).await.is_err() { break; }
            }
                chunk = out.recv() => match chunk {
                    Ok(bytes) => if tx.send(Message::Binary(bytes)).await.is_err() { break },
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        // This client fell behind and missed output (escape sequences included), so
                        // what it shows is garbled. Start over: a full reset, then the replay buffer.
                        let (replay, fresh, _) = pty.subscribe();
                        out = fresh;
                        let mut redraw = TERMINAL_RESET.to_vec();
                        redraw.extend_from_slice(&replay);
                        if tx.send(Message::Binary(redraw.into())).await.is_err() { break }
                    }
                    Err(_) => break,
                },

            changed = exit.changed() => {
                if changed.is_err() { break; }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fuzzy_score;

    #[test]
    fn fuzzy_prefers_file_name_prefix() {
        let a = fuzzy_score("src/components/button.tsx", "butt").unwrap();
        let b = fuzzy_score("src/b/u/t/t.tsx", "butt").unwrap();
        assert!(a > b);
        assert!(fuzzy_score("readme.md", "xyz").is_none());
    }
}
