//! Sessions: list/search, transcript pages, start, send (auto-resume), answer, control, fork,
//! rename, delete.

use std::collections::HashMap;
use std::path::PathBuf;

use axum::Json;
use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use cui_engine::claude::{
    LaunchOptions, LiveSession, LiveStatus, PERMISSION_MODES, SessionSnapshot, StartSpec, Target,
};
use cui_engine::history::indexer::SessionQuery;
use cui_engine::history::{ExternalSession, SessionSummary, TranscriptPage};
use cui_engine::pty::PtyInfo;
use cui_engine::store::params;
use cui_engine::team::{self, TeamOptions};
use cui_protocol::outbound::Priority;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ts_rs::TS;

use crate::auth::AuthedDevice;
use crate::error::{ApiError, ApiResult};
use crate::policy::{self, Caller, Capability};
use crate::state::AppState;

const MAX_IMAGE_BASE64: usize = 7 * 1024 * 1024;
const MAX_IMAGES: usize = 10;
const MAX_TEXT: usize = 400_000;
const IMAGE_TYPES: &[&str] = &["image/png", "image/jpeg", "image/gif", "image/webp"];

#[derive(Serialize, TS, Clone)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionItem {
    #[serde(flatten)]
    pub summary: SessionSummary,
    pub pinned: bool,
    pub archived: bool,
    pub live: Option<LiveStatus>,
    /// Running in another process (e.g. the terminal).
    pub external: bool,
    #[ts(optional)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    pub cwd: Option<String>,
    pub q: Option<String>,
    pub before: Option<String>,
    pub limit: Option<i64>,
    #[serde(default)]
    pub archived: bool,
}

struct Meta {
    title: Option<String>,
    pinned: bool,
    archived: bool,
}

async fn load_meta(s: &AppState) -> anyhow::Result<HashMap<String, Meta>> {
    s.engine
        .app_db
        .call(|c| {
            let mut st =
                c.prepare("SELECT session_id, title, pinned, archived FROM session_meta")?;
            st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Meta {
                        title: r.get(1)?,
                        pinned: r.get(2)?,
                        archived: r.get(3)?,
                    },
                ))
            })?
            .collect()
        })
        .await
}

fn synthesize(status: &LiveStatus) -> SessionSummary {
    SessionSummary {
        session_id: status.session_id.clone(),
        path: PathBuf::new(),
        cwd: Some(status.cwd.clone()),
        title: status.title.clone().unwrap_or_else(|| "New session".into()),
        title_source: "none".into(),
        first_prompt: None,
        created_at: None,
        updated_at: Some("9999".into()),
        git_branch: None,
        version: None,
        entrypoint: Some("sdk-cli".into()),
        leaf_uuid: None,
        message_count: 0,
        cost_usd: None,
        model: None,
        forked_from: None,
        size: 0,
        snippet: None,
    }
}

pub async fn list(
    State(s): State<AppState>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Vec<SessionItem>>> {
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let meta = load_meta(&s).await?;
    let hidden = meta
        .iter()
        .filter(|(_, m)| m.archived)
        .map(|(id, _)| id.clone())
        .collect();
    let needle =
        q.q.as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_lowercase);
    let matching_titles = meta
        .iter()
        .filter(|(_, m)| {
            needle.as_ref().is_some_and(|text| {
                m.title
                    .as_ref()
                    .is_some_and(|title| title.to_lowercase().contains(text))
            })
        })
        .map(|(id, _)| id.clone())
        .collect();
    let summaries = s
        .engine
        .indexer
        .list_archived(
            SessionQuery {
                cwd: q.cwd.clone(),
                text: q.q.clone(),
                before: q.before.clone(),
                matching_titles,
                limit,
            },
            q.archived,
            hidden,
        )
        .await?;
    let live: HashMap<String, LiveStatus> = s
        .engine
        .sessions
        .statuses()
        .into_iter()
        .map(|l| (l.session_id.clone(), l))
        .collect();
    let external: std::collections::HashSet<String> = s
        .engine
        .external_sessions()
        .into_iter()
        .map(|e| e.session_id)
        .collect();
    let mut items: Vec<SessionItem> = Vec::new();
    // Live sessions whose transcript isn't indexed yet (first seconds of a new session); never
    // in the archived list.
    if !q.archived {
        for status in live.values() {
            let m = meta.get(&status.session_id);
            if m.is_some_and(|m| m.archived)
                || q.cwd.as_deref().is_some_and(|c| c != status.cwd)
                || summaries.iter().any(|x| x.session_id == status.session_id)
                || s.engine.indexer.get(&status.session_id).await?.is_some()
            {
                continue;
            }
            let mut summary = synthesize(status);
            if let Some(title) = m.and_then(|m| m.title.clone()) {
                summary.title = title;
                summary.title_source = "custom".into();
            }
            if let Some(text) = &needle
                && !summary.title.to_lowercase().contains(text)
                && !status.cwd.to_lowercase().contains(text)
            {
                continue;
            }
            let cursor = summary.list_cursor();
            if let Some(before) = q.before.as_deref() {
                let older = match before.split_once('|') {
                    Some((at, id)) => ("9999", status.session_id.as_str()) < (at, id),
                    None => "9999" < before,
                };
                if !older {
                    continue;
                }
            }
            items.push(SessionItem {
                cursor: Some(cursor),
                summary,
                pinned: m.is_some_and(|m| m.pinned),
                archived: false,
                live: Some(status.clone()),
                external: false,
            });
        }
    }
    for mut summary in summaries {
        let m = meta.get(&summary.session_id);
        if (summary.is_archived() || m.is_some_and(|m| m.archived)) != q.archived {
            continue;
        }
        if let Some(t) = m.and_then(|m| m.title.clone()) {
            summary.title = t;
            summary.title_source = "custom".into();
        }
        let id = summary.session_id.clone();
        items.push(SessionItem {
            cursor: Some(summary.list_cursor()),
            pinned: m.is_some_and(|m| m.pinned),
            archived: summary.is_archived() || m.is_some_and(|m| m.archived),
            live: live.get(&id).cloned(),
            external: external.contains(&id),
            summary,
        });
    }
    items.sort_by(|a, b| {
        b.summary
            .updated_at
            .as_deref()
            .unwrap_or_default()
            .cmp(a.summary.updated_at.as_deref().unwrap_or_default())
            .then_with(|| b.summary.session_id.cmp(&a.summary.session_id))
    });
    items.truncate(limit as usize);
    Ok(Json(items))
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionDetail {
    pub session_id: String,
    pub summary: Option<SessionItem>,
    pub snapshot: Option<SessionSnapshot>,
    pub external: Option<ExternalSession>,
    pub terminal: Option<PtyInfo>,
    pub terminal_unavailable: Option<String>,
}

pub async fn detail(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<SessionDetail>> {
    let summary = s.engine.indexer.get_fresh(&id).await?;
    let live = s.engine.sessions.get(&id);
    let meta = load_meta(&s).await?;
    let item = summary.map(|mut summary| {
        let m = meta.get(&id);
        if let Some(t) = m.and_then(|m| m.title.clone()) {
            summary.title = t;
        }
        SessionItem {
            cursor: Some(summary.list_cursor()),
            pinned: m.is_some_and(|m| m.pinned),
            archived: summary.is_archived() || m.is_some_and(|m| m.archived),
            live: s
                .engine
                .sessions
                .statuses()
                .into_iter()
                .find(|l| l.session_id == id),
            external: false,
            summary,
        }
    });
    let snapshot = live.map(|l| l.view_snapshot());
    // A session a terminal holds exists even before the history index has read its transcript.
    let terminal = s.engine.ptys.for_session(&id).map(|p| p.info());
    if item.is_none() && snapshot.is_none() && terminal.is_none() {
        return Err(ApiError::not_found("No such session."));
    }
    Ok(Json(SessionDetail {
        external: s
            .engine
            .external_sessions()
            .into_iter()
            .find(|e| e.session_id == id),
        terminal,
        terminal_unavailable: s
            .engine
            .sessions
            .terminal_unavailable(&id)
            .await
            .map(str::to_owned),
        session_id: id,
        summary: item,
        snapshot,
    }))
}

#[derive(Deserialize)]
pub struct PageQuery {
    pub before: Option<String>,
    pub limit: Option<usize>,
}

pub async fn messages(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<PageQuery>,
) -> ApiResult<Json<TranscriptPage>> {
    let Some(summary) = s.engine.indexer.get_fresh(&id).await? else {
        // A brand-new session whose transcript isn't written yet.
        return Ok(Json(TranscriptPage {
            cursor_reset: q.before.is_some().then_some(true),
            warning: None,
            records: vec![],
            model: None,
            effort: None,
            has_more: false,
            cursor: None,
            leaf_uuid: None,
            total: 0,
        }));
    };
    let limit = q.limit.unwrap_or(150).clamp(1, 1000);
    let path = summary.path.clone();
    let mut page = tokio::task::spawn_blocking(move || {
        cui_engine::history::transcript::load_view(&path, q.before.as_deref(), limit)
    })
    .await
    .map_err(|e| ApiError::from(anyhow::anyhow!(e)))??;
    team::decorate(&s.engine.app_db, &id, &mut page.records).await?;
    Ok(Json(page))
}

pub async fn record(
    State(s): State<AppState>,
    Path((id, uuid)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let summary = s
        .engine
        .indexer
        .get_fresh(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("No such session."))?;
    let path = summary.path.clone();
    let rec = tokio::task::spawn_blocking(move || {
        cui_engine::history::transcript::load_record(&path, &uuid)
    })
    .await
    .map_err(|e| ApiError::from(anyhow::anyhow!(e)))??;
    rec.map(Json)
        .ok_or_else(|| ApiError::not_found("No such message."))
}

#[derive(Deserialize, TS, Clone)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImageInput {
    pub media_type: String,
    /// Base64 (no data: prefix).
    pub data: String,
}

pub(crate) fn build_content(
    text: &str,
    images: &[ImageInput],
) -> Result<(Value, String), ApiError> {
    if text.len() > MAX_TEXT {
        return Err(ApiError::bad_request("The message is too long."));
    }
    if text.trim().is_empty() && images.is_empty() {
        return Err(ApiError::bad_request("Type a message first."));
    }
    if images.len() > MAX_IMAGES {
        return Err(ApiError::bad_request(format!(
            "Attach at most {MAX_IMAGES} images."
        )));
    }
    let preview: String = if text.trim().is_empty() {
        format!("{} image(s)", images.len())
    } else {
        text.chars().take(140).collect()
    };
    if images.is_empty() {
        return Ok((Value::String(text.to_owned()), preview));
    }
    let mut blocks = Vec::new();
    for img in images {
        if !IMAGE_TYPES.contains(&img.media_type.as_str()) {
            return Err(ApiError::bad_request(
                "Images must be PNG, JPEG, GIF or WebP.",
            ));
        }
        if img.data.len() > MAX_IMAGE_BASE64 {
            return Err(ApiError::bad_request("An image is larger than 5 MB."));
        }
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&img.data)
            .map_err(|_| ApiError::bad_request("Image data must be base64."))?;
        if bytes.len() > 5 * 1024 * 1024 {
            return Err(ApiError::bad_request("An image is larger than 5 MB."));
        }
        let matches_type = match img.media_type.as_str() {
            "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "image/jpeg" => bytes.starts_with(b"\xff\xd8\xff"),
            "image/gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
            "image/webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
            _ => false,
        };
        if !matches_type {
            return Err(ApiError::bad_request(
                "The image is empty or the file type is incorrect.",
            ));
        }
        blocks.push(json!({"type": "image", "source": {"type": "base64", "media_type": img.media_type, "data": img.data}}));
    }
    if !text.trim().is_empty() {
        blocks.push(json!({"type": "text", "text": text}));
    }
    Ok((Value::Array(blocks), preview))
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NewSessionRequest {
    #[ts(optional)]
    pub team: Option<TeamOptions>,
    pub cwd: String,
    pub text: String,
    #[serde(default)]
    pub images: Vec<ImageInput>,
    #[serde(default)]
    pub options: LaunchOptions,
    /// The user confirmed the trust prompt for this folder.
    #[serde(default)]
    pub trust_folder: bool,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StartedSession {
    pub session_id: String,
    pub message_uuid: Option<String>,
}

const BYPASS_MAC_ONLY: &str = "Bypass mode can only be turned on from the Mac itself.";

fn check_team(
    caller: &Caller,
    team: Option<&TeamOptions>,
    text: &str,
    has_images: bool,
) -> ApiResult<()> {
    if let Some(options) = team {
        caller.require(Capability::Chat)?;
        caller.require(Capability::SessionMode)?;
        options
            .validate()
            .map_err(|e| ApiError::bad_request(e.to_string()))?;
        let message = text.trim();
        if (message.is_empty() && !has_images)
            || matches!(
                message.split_whitespace().next(),
                Some("/review" | "/compact")
            )
        {
            return Err(ApiError::bad_request(
                "Give your team a text request or attach an image. Native review and compact commands run separately.",
            ));
        }
    }
    Ok(())
}

/// Launch options this caller may use: Bypass only on the Mac, looser modes need `SessionMode`.
pub(crate) fn check_launch(caller: &Caller, options: &LaunchOptions) -> ApiResult<()> {
    if !options.add_dirs.is_empty() {
        caller.require_mac("Adding writable directories requires the Mac.")?;
    }
    if let Some(mode) = options.permission_mode.as_deref() {
        if mode == "bypassPermissions" {
            caller.require_mac(BYPASS_MAC_ONLY)?;
        }
        if policy::loosens(mode) {
            caller.require(Capability::SessionMode)?;
        }
    }
    Ok(())
}

/// Codex runs a folder's hooks, MCP servers and settings (`-p` skips its own trust
/// prompt), so ExUI only starts it in trusted folders. `trust` is the user's yes to
/// ExUI's trust prompt; it is audited.
pub(crate) async fn ensure_trusted(
    s: &AppState,
    caller: &Caller,
    cwd: &str,
    trust: bool,
) -> ApiResult<()> {
    if s.engine.workspaces.is_trusted(cwd).await? {
        return Ok(());
    }
    if !trust {
        return Err(ApiError::conflict(
            "untrusted_folder",
            "Codex hasn't been used in this folder. Its settings, hooks and MCP servers can run code — trust it first.",
        ));
    }
    caller.require(Capability::TrustFolder)?;
    s.engine
        .workspaces
        .update(cwd, None, Some(true), None)
        .await?;
    let _ = s
        .engine
        .app_db
        .audit(
            Some(caller.device.id.clone()),
            "workspace.trust",
            Some(cwd.to_owned()),
        )
        .await;
    Ok(())
}

pub async fn create(
    State(s): State<AppState>,
    Extension(caller): Extension<Caller>,
    Json(req): Json<NewSessionRequest>,
) -> ApiResult<Json<StartedSession>> {
    check_team(
        &caller,
        req.team.as_ref(),
        &req.text,
        !req.images.is_empty(),
    )?;
    check_launch(&caller, &req.options)?;
    let (content, preview) = build_content(&req.text, &req.images)?;
    let cwd = cui_engine::claude::manager::check_folder(std::path::Path::new(&req.cwd))
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let cwd_str = cwd.display().to_string();
    ensure_trusted(&s, &caller, &cwd_str, req.trust_folder).await?;
    s.engine.workspaces.touch(&cwd_str).await?;
    let session_id = uuid::Uuid::new_v4().to_string();
    let (live, uuid) = s
        .engine
        .sessions
        .start_with_team(
            StartSpec {
                cwd,
                target: Target::New {
                    session_id: session_id.clone(),
                },
                options: req.options,
            },
            content,
            preview,
            req.team,
        )
        .await?;
    Ok(Json(StartedSession {
        session_id: live.id.clone(),
        message_uuid: Some(uuid),
    }))
}

/// Returns the live session, resuming it from its transcript if needed (in a trusted folder,
/// with options the caller may use).
async fn ensure_live(
    s: &AppState,
    caller: &Caller,
    id: &str,
    options: Option<LaunchOptions>,
    trust: bool,
) -> ApiResult<LiveSession> {
    if let Some(live) = s.engine.sessions.get(id) {
        return Ok(live);
    }
    if s.engine
        .external_sessions()
        .iter()
        .any(|e| e.session_id == id)
    {
        return Err(ApiError::conflict(
            "external_running",
            "This session is running in another window (e.g. your terminal). Close it there, or fork it.",
        ));
    }
    if s.engine.ptys.for_session(id).is_some() {
        return Err(ApiError::conflict(
            "locked_by_terminal",
            "This session is open in the terminal panel. Close it first.",
        ));
    }
    let summary = s
        .engine
        .indexer
        .get_fresh(id)
        .await?
        .ok_or_else(|| ApiError::not_found("No such session."))?;
    let cwd = summary.cwd.clone().ok_or_else(|| {
        ApiError::conflict("missing_folder", "This session has no folder recorded.")
    })?;
    let options = options.unwrap_or_default();
    check_launch(caller, &options)?;
    ensure_trusted(s, caller, &cwd, trust).await?;
    let live = s
        .engine
        .sessions
        .start(StartSpec {
            cwd: PathBuf::from(cwd),
            target: Target::Resume {
                session_id: id.to_owned(),
            },
            options,
        })
        .await?;
    Ok(live)
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SendRequest {
    #[ts(optional)]
    pub team: Option<TeamOptions>,
    pub text: String,
    #[serde(default)]
    pub images: Vec<ImageInput>,
    /// Client-chosen message id (echoed by the CLI); generated if absent.
    pub uuid: Option<String>,
    /// "next" (queue behind the running turn) or "now" (steer the running turn).
    pub priority: Option<String>,
    /// Used when the session has to be resumed first.
    pub options: Option<LaunchOptions>,
    /// The user confirmed the trust prompt for the session's folder (when resuming).
    #[serde(default)]
    pub trust_folder: bool,
}

pub async fn send(
    State(s): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
    Json(req): Json<SendRequest>,
) -> ApiResult<Json<StartedSession>> {
    check_team(
        &caller,
        req.team.as_ref(),
        &req.text,
        !req.images.is_empty(),
    )?;
    let (content, preview) = build_content(&req.text, &req.images)?;
    let uuid = match req.uuid {
        Some(u) if uuid::Uuid::parse_str(&u).is_ok() => u,
        Some(_) => return Err(ApiError::bad_request("uuid must be a UUID")),
        None => uuid::Uuid::new_v4().to_string(),
    };
    let priority = match req.priority.as_deref() {
        None => None,
        Some("next") => Some(Priority::Next),
        Some("now") => Some(Priority::Now),
        Some("later") => Some(Priority::Later),
        Some(_) => return Err(ApiError::bad_request("priority must be next, now or later")),
    };
    let live = ensure_live(&s, &caller, &id, req.options, req.trust_folder).await?;
    if req.team.is_some() {
        ensure_trusted(&s, &caller, &live.snapshot().cwd, req.trust_folder).await?;
    }
    live.send_with_team(uuid.clone(), content, priority, preview, req.team)
        .await?;
    Ok(Json(StartedSession {
        session_id: id,
        message_uuid: Some(uuid),
    }))
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AnswerRequest {
    pub input_id: String,
    /// The `can_use_tool` reply: `{behavior:"allow", updatedInput?, updatedPermissions?}` or
    /// `{behavior:"deny", message}`. `updatedInput` defaults to the original input.
    #[ts(type = "unknown")]
    pub response: Value,
    /// Plan approval: switch to this permission mode right after approving.
    pub then_mode: Option<String>,
}

pub async fn answer(
    State(s): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
    Json(req): Json<AnswerRequest>,
) -> ApiResult<StatusCode> {
    let live = s
        .engine
        .sessions
        .get(&id)
        .ok_or_else(|| ApiError::conflict("not_live", "The session isn't running."))?;
    let pending = live
        .snapshot()
        .pending
        .into_iter()
        .find(|p| p.id == req.input_id)
        .ok_or_else(|| {
            ApiError::conflict("already_answered", "This request was already answered.")
        })?;
    let mut response = req.response;
    match response.get("behavior").and_then(Value::as_str) {
        Some("allow") => {
            let updates = response.get("updatedPermissions").filter(|v| !v.is_null());
            if let Some(updates) = updates
                && updates
                    .as_array()
                    .is_none_or(|values| !values.is_empty() && *values != pending.suggestions)
            {
                return Err(ApiError::bad_request(
                    "Select only an offered permission option.",
                ));
            }
            if pending.allow_once == Some(false)
                && updates.is_none_or(|v| v.as_array().is_none_or(Vec::is_empty))
            {
                return Err(ApiError::bad_request(
                    "This provider did not offer one-time permission.",
                ));
            }
            if response.get("updatedInput").is_none_or(Value::is_null) {
                response["updatedInput"] = pending.input.clone();
            }
        }
        Some("deny") => {
            if response
                .get("message")
                .and_then(Value::as_str)
                .is_none_or(str::is_empty)
            {
                response["message"] = Value::from("The user declined this action.");
            }
        }
        _ => {
            return Err(ApiError::bad_request(
                "response.behavior must be allow or deny",
            ));
        }
    }
    let outcome = response["behavior"].as_str().unwrap_or_default().to_owned();
    caller.require(policy::answer_capability(&outcome))?;
    if let Some(mode) = &req.then_mode {
        if !PERMISSION_MODES.contains(&mode.as_str()) {
            return Err(ApiError::bad_request("unknown permission mode"));
        }
        if mode == "bypassPermissions" {
            caller.require_mac(BYPASS_MAC_ONLY)?;
        }
        if policy::loosens(mode) {
            caller.require(Capability::SessionMode)?;
        }
    }
    let device = &caller.device;
    // A custom denial note is also a new user instruction to the active agent.
    if outcome == "deny"
        && (req.input_id.starts_with("rpc:") || req.input_id.starts_with("agy:"))
        && response["message"] != "The user declined this action."
        && response["message"] != "The user chose not to answer."
    {
        caller.require(Capability::Chat)?;
    }
    let native_plan = req.input_id.starts_with("plan:");
    if native_plan {
        if outcome == "allow" {
            caller.require(Capability::Chat)?;
            caller.require(Capability::SessionMode)?;
            if !matches!(req.then_mode.as_deref(), Some("default" | "acceptEdits")) {
                return Err(ApiError::bad_request(
                    "Choose a workspace mode for plan implementation.",
                ));
            }
        } else if response["message"] != "The user declined this action." {
            caller.require(Capability::Chat)?;
        }
        response["approvedMode"] = json!(req.then_mode.as_deref().unwrap_or("default"));
    }
    live.answer(&req.input_id, response, Some(device.name.clone()))
        .await?;
    let _ = s
        .engine
        .app_db
        .audit(
            Some(device.id.clone()),
            "permission.answer",
            Some(format!("{} {} {}", id, pending.tool_name, outcome)),
        )
        .await;
    if !native_plan && let (Some(mode), "allow") = (req.then_mode, outcome.as_str()) {
        live.request("set_permission_mode", json!({"mode": mode}))
            .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ControlRequest {
    pub subtype: String,
    #[serde(default)]
    #[ts(type = "unknown")]
    pub body: Value,
}

/// Host control requests the UI may send (anything else is rejected).
const ALLOWED_CONTROL: &[&str] = &[
    "interrupt",
    "set_permission_mode",
    "set_model",
    "set_effort",
    "set_max_thinking_tokens",
    "get_context_usage",
    "get_session_cost",
    "mcp_status",
    "mcp_toggle",
    "mcp_reconnect",
    "rename_session",
    "cancel_async_message",
    "rewind_files",
    "stop_task",
    "background_tasks",
    "reload_plugins",
    "reload_skills",
];

pub async fn control(
    State(s): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
    Json(req): Json<ControlRequest>,
) -> ApiResult<Json<Value>> {
    if !ALLOWED_CONTROL.contains(&req.subtype.as_str()) {
        return Err(ApiError::bad_request(format!(
            "unsupported control request: {}",
            req.subtype
        )));
    }
    caller.require(policy::control_capability(&req.subtype, &req.body))?;
    if req.subtype == "set_permission_mode" {
        let mode = req
            .body
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !PERMISSION_MODES.contains(&mode) {
            return Err(ApiError::bad_request("unknown permission mode"));
        }
        if mode == "bypassPermissions" {
            caller.require_mac(BYPASS_MAC_ONLY)?;
        }
    }
    let live = s
        .engine
        .sessions
        .get(&id)
        .ok_or_else(|| ApiError::conflict("not_live", "The session isn't running."))?;
    if req.subtype == "rename_session" {
        // Also keep our own override so the list updates before the CLI writes the transcript.
        if let Some(title) = req.body.get("title").and_then(Value::as_str) {
            set_meta_title(&s, &id, Some(title.to_owned())).await?;
        }
    }
    let rewinds = req.subtype == "rewind_files"
        && !req
            .body
            .get("dry_run")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    let anchor = req
        .body
        .get("user_message_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let mode = (req.subtype == "set_permission_mode")
        .then(|| req.body["mode"].as_str().unwrap_or_default().to_owned());
    let reply = live.request(&req.subtype, req.body).await?;
    if let Some(mode) = mode {
        let _ = s
            .engine
            .app_db
            .audit(
                Some(caller.device.id.clone()),
                "session.mode",
                Some(format!("{id} {mode}")),
            )
            .await;
    }
    // Putting files back is destructive: keep a record once the CLI says it did it.
    if rewinds && reply.get("canRewind").and_then(Value::as_bool) == Some(true) {
        let _ = s
            .engine
            .app_db
            .audit(
                Some(caller.device.id.clone()),
                "session.rewind",
                Some(format!("{id} {anchor}")),
            )
            .await;
    }
    Ok(Json(reply))
}

pub async fn rate_team(
    State(s): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
    Json(rating): Json<team::TeamRating>,
) -> ApiResult<Json<team::TeamRun>> {
    caller.require(Capability::Chat)?;
    caller.require(Capability::SessionMode)?;
    team::rate(&s.engine.app_db, &id, rating)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("No matching completed specialist report."))
}

pub async fn stop(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    s.engine.sessions.stop(&id).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, TS, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct ForkRequest {
    #[ts(optional)]
    pub team: Option<TeamOptions>,
    /// Fork immediately before this turn. Omit for the whole conversation.
    pub at: Option<String>,
    pub options: LaunchOptions,
    /// Optional first message for the fork.
    pub text: Option<String>,
    /// The user confirmed the trust prompt for the session's folder.
    pub trust_folder: bool,
}

pub async fn fork(
    State(s): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
    Json(req): Json<ForkRequest>,
) -> ApiResult<Json<StartedSession>> {
    check_team(
        &caller,
        req.team.as_ref(),
        req.text.as_deref().unwrap_or_default(),
        false,
    )?;
    check_launch(&caller, &req.options)?;
    let initial = req
        .text
        .as_deref()
        .map(|text| build_content(text, &[]))
        .transpose()?;
    let summary = s
        .engine
        .indexer
        .get_fresh(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("No such session."))?;
    let cwd = summary.cwd.ok_or_else(|| {
        ApiError::conflict("missing_folder", "This session has no folder recorded.")
    })?;
    ensure_trusted(&s, &caller, &cwd, req.trust_folder).await?;
    let spec = StartSpec {
        cwd: PathBuf::from(cwd),
        target: Target::Fork {
            from: id,
            session_id: uuid::Uuid::new_v4().to_string(),
            at: req.at,
        },
        options: req.options,
    };
    let (live, message_uuid) = if let Some((content, preview)) = initial {
        let (live, uuid) = s
            .engine
            .sessions
            .start_with_team(spec, content, preview, req.team)
            .await?;
        (live, Some(uuid))
    } else {
        (s.engine.sessions.start(spec).await?, None)
    };
    Ok(Json(StartedSession {
        session_id: live.id.clone(),
        message_uuid,
    }))
}

/// The most records an export reads (a transcript page of everything, in practice).
const EXPORT_MAX_RECORDS: usize = 200_000;

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExportedSession {
    pub file_name: String,
    pub markdown: String,
}

/// The conversation (its active branch) as Markdown, for a download.
pub async fn export(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<ExportedSession>> {
    let summary = s
        .engine
        .indexer
        .get_fresh(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("No such session."))?;
    let meta = load_meta(&s).await?;
    let title = meta
        .get(&id)
        .and_then(|m| m.title.clone())
        .unwrap_or_else(|| summary.title.clone());
    let path = summary.path.clone();
    let mut page = tokio::task::spawn_blocking(move || {
        cui_engine::history::transcript::load_view(&path, None, EXPORT_MAX_RECORDS)
    })
    .await
    .map_err(|e| ApiError::from(anyhow::anyhow!(e)))??;
    team::decorate(&s.engine.app_db, &id, &mut page.records).await?;
    let info = cui_engine::history::export::ExportInfo {
        title: &title,
        session_id: &id,
        cwd: summary.cwd.as_deref(),
        created_at: summary.created_at.as_deref(),
        model: summary.model.as_deref(),
    };
    let mut markdown = cui_engine::history::export::to_markdown(&info, &page.records);
    if let Some(warning) = page.warning {
        markdown.insert_str(0, &format!("> **Incomplete history** — {warning}\n\n"));
    }
    Ok(Json(ExportedSession {
        file_name: cui_engine::history::export::file_name(&title),
        markdown,
    }))
}

#[derive(Deserialize, TS, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct PatchSession {
    pub title: Option<String>,
    pub pinned: Option<bool>,
    pub archived: Option<bool>,
}

async fn set_meta_title(s: &AppState, id: &str, title: Option<String>) -> anyhow::Result<()> {
    let id = id.to_owned();
    let title = title
        .map(|t| t.trim().chars().take(200).collect::<String>())
        .filter(|t| !t.is_empty());
    s.engine
        .app_db
        .call(move |c| {
            c.execute(
                "INSERT INTO session_meta(session_id, title) VALUES (?1, ?2) ON CONFLICT(session_id) DO UPDATE SET title = excluded.title",
                params![id, title],
            )
        })
        .await?;
    Ok(())
}

pub async fn patch(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<PatchSession>,
) -> ApiResult<StatusCode> {
    apply_patch(s, id, req, None).await
}

pub(super) async fn archive_previewed(
    s: AppState,
    id: String,
    project: PathBuf,
) -> ApiResult<StatusCode> {
    apply_patch(
        s,
        id,
        PatchSession {
            archived: Some(true),
            ..Default::default()
        },
        Some(project),
    )
    .await
}

async fn apply_patch(
    s: AppState,
    id: String,
    req: PatchSession,
    project: Option<PathBuf>,
) -> ApiResult<StatusCode> {
    let lock = s.engine.locks.metadata(&id).await;
    // Keep the guard and the update barrier through the durable write, even
    // if an HTTP client disconnects after starting the mutation.
    let permit = s.update_gate.enter()?;
    tokio::spawn(async move {
        let _guards = (lock, permit);
        patch_locked(s, id, req, project).await
    })
    .await
    .map_err(|e| ApiError::from(anyhow::anyhow!(e)))?
}

async fn patch_locked(
    s: AppState,
    id: String,
    req: PatchSession,
    project: Option<PathBuf>,
) -> ApiResult<StatusCode> {
    if let Some(title) = req.title {
        if let Some(live) = s.engine.sessions.get(&id) {
            live.request("rename_session", json!({"title": title}))
                .await?;
        }
        set_meta_title(&s, &id, Some(title)).await?;
    }
    let mut local_archive = req.archived;
    let mut _maintenance = None;
    if let Some(archived) = req.archived {
        let active = || ApiError::conflict("active", "Stop the session before archiving.");
        if s.engine.ptys.for_session(&id).is_some()
            || s.engine
                .external_sessions()
                .iter()
                .any(|x| x.session_id == id)
        {
            return Err(active());
        }
        if let Some(live) = s.engine.sessions.get(&id)
            && (project.is_some() || !live.release_if_idle().await)
        {
            return Err(active());
        }
        _maintenance = Some(s.engine.locks.maintenance(&id).map_err(|_| active())?);
        let current = s.engine.indexer.get_fresh(&id).await?;
        if let Some(project) = project {
            let sid = id.clone();
            let protected: bool = s.engine.app_db.call(move |c| c.query_row(
                "SELECT EXISTS(SELECT 1 FROM session_meta WHERE session_id=?1 AND (pinned OR archived))",
                [sid], |row| row.get(0)
            )).await?;
            if protected
                || !current.as_ref().is_some_and(|summary| {
                    !summary.is_archived()
                        && summary.cwd.as_deref().map(std::path::Path::new)
                            == Some(project.as_path())
                })
            {
                return Err(ApiError::conflict(
                    "preview_changed",
                    "This session is no longer eligible for archiving.",
                ));
            }
        }
        if current.is_some_and(|t| t.is_codex()) {
            cui_engine::history::set_archived(
                &s.engine.indexer,
                &s.engine.control.probes,
                &id,
                archived,
            )
            .await?;
            local_archive = Some(false);
        }
    }
    if req.pinned.is_some() || local_archive.is_some() {
        let id = id.clone();
        s.engine
            .app_db
            .call(move |c| {
                c.execute("INSERT INTO session_meta(session_id) VALUES (?1) ON CONFLICT(session_id) DO NOTHING", [&id])?;
                if let Some(p) = req.pinned {
                    c.execute("UPDATE session_meta SET pinned = ?2 WHERE session_id = ?1", params![id, p])?;
                }
                if let Some(a) = local_archive {
                    c.execute("UPDATE session_meta SET archived = ?2 WHERE session_id = ?1", params![id, a])?;
                }
                Ok(())
            })
            .await?;
    }
    let _ = s.engine.sessions_changed.send(vec![id]);
    Ok(StatusCode::NO_CONTENT)
}

/// Moves the transcript (and its sidecar folder) to the macOS Trash. Reversible.
pub async fn delete(
    State(s): State<AppState>,
    Extension(AuthedDevice(device)): Extension<AuthedDevice>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let _metadata = s.engine.locks.metadata(&id).await;
    let _maintenance = s
        .engine
        .locks
        .maintenance(&id)
        .map_err(|_| ApiError::conflict("live", "Stop the session before deleting it."))?;
    if s.engine.sessions.get(&id).is_some() || s.engine.ptys.for_session(&id).is_some() {
        return Err(ApiError::conflict(
            "live",
            "Stop the session before deleting it.",
        ));
    }
    if s.engine
        .external_sessions()
        .iter()
        .any(|e| e.session_id == id)
    {
        return Err(ApiError::conflict(
            "external_running",
            "This session is running in another window.",
        ));
    }
    let summary = s
        .engine
        .indexer
        .get_fresh(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("No such session."))?;
    let file = summary.path.clone();
    // Only ever touch files inside the CLI's projects folder or ExUI's Antigravity sessions folder.
    let canonical = std::fs::canonicalize(&file).map_err(anyhow::Error::from)?;
    let allowed_roots: Vec<PathBuf> = [
        if summary.is_archived() {
            s.engine.paths.claude_dir.join("archived_sessions")
        } else {
            s.engine.paths.projects_dir()
        },
        s.engine.paths.agy_sessions_dir(),
    ]
    .into_iter()
    .filter_map(|p| std::fs::canonicalize(p).ok())
    .collect();
    if !allowed_roots.iter().any(|root| canonical.starts_with(root)) {
        return Err(ApiError::forbidden(
            "Refusing to delete a file outside ExUI's session folders.",
        ));
    }
    let sidecar = canonical.with_extension("");
    let legacy = !summary.is_codex();
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let mut ctx = trash::TrashContext::default();
        #[cfg(target_os = "macos")]
        {
            use trash::macos::{DeleteMethod, TrashContextExtMacos};
            ctx.set_delete_method(DeleteMethod::NsFileManager);
        }
        ctx.delete(&canonical)?;
        if legacy && sidecar.is_dir() && !sidecar.is_symlink() {
            ctx.delete(&sidecar)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| ApiError::from(anyhow::anyhow!(e)))??;
    let index_result = s.engine.indexer.update(file).await;
    let _ = s
        .engine
        .app_db
        .audit(Some(device.id), "session.delete", Some(id.clone()))
        .await;
    s.engine
        .app_db
        .call(move |c| {
            let tx = c.transaction()?;
            tx.execute("DELETE FROM session_meta WHERE session_id = ?1", [&id])?;
            tx.execute("DELETE FROM checkpoints WHERE session_id = ?1", [&id])?;
            tx.execute(
                "DELETE FROM kv WHERE key=?1 OR key=?2 OR key=?3",
                [
                    format!("usage:{id}"),
                    format!("team:inflight:{id}"),
                    format!("chat:ledger:{id}"),
                ],
            )?;
            if uuid::Uuid::parse_str(&id).is_ok() {
                tx.execute(
                    "DELETE FROM kv WHERE key GLOB ?1 OR key GLOB ?2 OR key GLOB ?3 OR key GLOB ?4",
                    [
                        format!("team:run:{id}:*"),
                        format!("team:metrics:{id}:*"),
                        format!("team:edits:{id}:*"),
                        format!("plan:decision:{id}:*"),
                    ],
                )?;
            }
            tx.commit()
        })
        .await?;
    index_result?;
    let _ = s.engine.sessions_changed.send(Vec::new());
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_validation() {
        assert!(build_content("  ", &[]).is_err());
        let (v, p) = build_content("hi", &[]).unwrap();
        assert_eq!((v, p.as_str()), (Value::from("hi"), "hi"));
        let img = ImageInput {
            media_type: "image/png".into(),
            data: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=".into(),
        };
        let (v, _) = build_content("look", std::slice::from_ref(&img)).unwrap();
        assert_eq!(v[0]["type"], "image");
        assert_eq!(v[1]["text"], "look");
        for data in ["", "aGVsbG8=", "===="] {
            let invalid = ImageInput {
                media_type: "image/png".into(),
                data: data.into(),
            };
            assert!(build_content("hi", &[invalid]).is_err());
        }
        let bad = ImageInput {
            media_type: "image/svg+xml".into(),
            data: "x".into(),
        };
        assert!(build_content("x", &[bad]).is_err(), "SVG is not accepted");
        let bad = ImageInput {
            media_type: "image/png".into(),
            data: "<script>".into(),
        };
        assert!(build_content("x", &[bad]).is_err());
    }
}
