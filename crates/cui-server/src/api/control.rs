//! Control Center API: settings (with history/undo), the CLI's own views (permissions, hooks,
//! models, usage, status, memory), account, background sessions, jobs, maintenance, and the
//! remote-devices policy. Every write is audited; `policy::enforce` decides who may write.

use std::path::{Path as FsPath, PathBuf};

use axum::Json;
use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use cui_engine::control::probe::{ProbeError, ProbeKind};
use cui_engine::control::settings::{PatchOp, Scope, SettingsError, SettingsFile};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ts_rs::TS;

use crate::auth::AuthedDevice;
use crate::error::{ApiError, ApiResult};
use crate::policy::{self, Capability, POLICY_KEY};
use crate::state::AppState;

impl From<ProbeError> for ApiError {
    fn from(e: ProbeError) -> Self {
        match e {
            ProbeError::Cli(m) => ApiError::conflict("cli_error", m),
            ProbeError::Timeout => {
                ApiError::new(StatusCode::GATEWAY_TIMEOUT, "timeout", e.to_string())
            }
            other => ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "probe_unavailable",
                other.to_string(),
            ),
        }
    }
}

impl From<SettingsError> for ApiError {
    fn from(e: SettingsError) -> Self {
        match e {
            SettingsError::Conflict(_) => ApiError::conflict("changed_elsewhere", e.to_string()),
            SettingsError::Invalid(m) => {
                ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_settings", m)
            }
            SettingsError::BadRequest(m) => ApiError::bad_request(m),
            SettingsError::ReadOnly => ApiError::forbidden(e.to_string()),
            SettingsError::Io(err) => ApiError::from(err),
        }
    }
}

/// Validates `?project=` against known workspaces (Control Center never acts on arbitrary paths).
pub async fn resolve_project(s: &AppState, project: Option<&str>) -> ApiResult<Option<PathBuf>> {
    let Some(p) = project.filter(|p| !p.is_empty()) else {
        return Ok(None);
    };
    let canonical = std::fs::canonicalize(p)
        .map_err(|_| ApiError::bad_request("That project folder doesn't exist."))?;
    let known = s
        .engine
        .workspaces
        .list(&s.engine.indexer)
        .await?
        .into_iter()
        .any(|w| FsPath::new(&w.path) == canonical);
    if !known {
        return Err(ApiError::forbidden("Open this folder in ExUI first."));
    }
    Ok(Some(canonical))
}

/// `resolve_project` for reads that start Codex in the folder, which runs its hooks and
/// MCP servers: the folder must be trusted first.
pub async fn trusted_project(s: &AppState, project: Option<&str>) -> ApiResult<Option<PathBuf>> {
    let p = resolve_project(s, project).await?;
    if let Some(p) = &p
        && !s
            .engine
            .workspaces
            .is_trusted(&p.display().to_string())
            .await?
    {
        return Err(ApiError::conflict(
            "untrusted_folder",
            "Trust this folder first: reading its setup starts Codex there, which runs its hooks and MCP servers.",
        ));
    }
    Ok(p)
}

/// All known project folders (allowlist for file edits).
pub async fn known_projects(s: &AppState) -> ApiResult<Vec<PathBuf>> {
    Ok(s.engine
        .workspaces
        .list(&s.engine.indexer)
        .await?
        .into_iter()
        .filter(|w| w.exists)
        .filter_map(|w| std::fs::canonicalize(&w.path).ok())
        .collect())
}

pub async fn audit(s: &AppState, device: &AuthedDevice, action: &str, detail: String) {
    let _ = s
        .engine
        .app_db
        .audit(Some(device.0.id.clone()), action, Some(detail))
        .await;
}

#[derive(Deserialize, Default)]
pub struct ProjectQuery {
    pub project: Option<String>,
}

async fn probe_cwd(s: &AppState, project: Option<&str>) -> ApiResult<PathBuf> {
    let p = trusted_project(s, project).await?;
    Ok(s.engine.control.probes.cwd_for(p.as_deref()))
}

async fn probe(
    s: &AppState,
    project: Option<&str>,
    subtype: &str,
    body: Value,
) -> ApiResult<Value> {
    let cwd = probe_cwd(s, project).await?;
    Ok(s.engine
        .control
        .probes
        .request(&cwd, ProbeKind::Config, subtype, body)
        .await?)
}

// ---------- settings ----------

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SettingsView {
    pub files: Vec<SettingsFile>,
    /// Codex's merged result + per-source values (`get_settings`), when available.
    #[ts(type = "unknown")]
    pub cli: Option<Value>,
    pub cli_error: Option<String>,
}

fn safe_preferences(value: &mut Value) {
    if let Some(map) = value.as_object_mut() {
        map.retain(|k, _| {
            matches!(
                k.as_str(),
                "model"
                    | "model_reasoning_effort"
                    | "model_verbosity"
                    | "web_search"
                    | "approval_policy"
                    | "sandbox_mode"
                    | "service_tier"
            )
        });
    }
}

pub async fn get_settings(
    State(s): State<AppState>,
    Extension(caller): Extension<policy::Caller>,
    Query(q): Query<ProjectQuery>,
) -> ApiResult<Json<SettingsView>> {
    let project = trusted_project(&s, q.project.as_deref()).await?;
    let store = &s.engine.control.settings;
    let mut files = vec![store.read(Scope::User, None)?];
    if let Some(p) = &project {
        files.push(store.read(Scope::Project, Some(p))?);
    }
    let managed = store.read(Scope::Managed, None)?;
    if managed.exists {
        files.push(managed);
    }
    let cwd = s.engine.control.probes.cwd_for(project.as_deref());
    let (mut cli, cli_error) = match s
        .engine
        .control
        .probes
        .request(&cwd, ProbeKind::Config, "get_settings", json!({}))
        .await
    {
        Ok(v) => (Some(v), None),
        Err(e) => (None, Some(e.to_string())),
    };
    // Config may contain credentials in MCP headers, provider keys and environment
    // variables. A view-only device gets only the non-secret controls, never raw TOML.
    if caller.view_only {
        for file in &mut files {
            file.content = None;
            file.read_only = true;
            if let Some(value) = file.value.as_mut() {
                safe_preferences(value);
            }
        }
        if let Some(value) = cli.as_mut() {
            safe_preferences(&mut value["effective"]);
            value["sources"] = json!([]);
        }
    }
    Ok(Json(SettingsView {
        files,
        cli,
        cli_error,
    }))
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PatchSettings {
    pub base_hash: Option<String>,
    pub ops: Vec<PatchOp>,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SavedSettings {
    pub file: SettingsFile,
    /// False when Codex couldn't be asked to validate (saved anyway, parse-checked).
    pub validated: bool,
}

fn parse_scope(raw: &str) -> ApiResult<Scope> {
    match raw {
        "user" => Ok(Scope::User),
        "project" => Ok(Scope::Project),
        "local" => Ok(Scope::Local),
        "managed" => Ok(Scope::Managed),
        _ => Err(ApiError::bad_request("unknown scope")),
    }
}

async fn after_settings_write(s: &AppState, device: &AuthedDevice, scope: Scope, what: String) {
    s.engine.control.probes.invalidate(None).await;
    s.engine.notify_config("settings");
    audit(s, device, "settings.write", format!("{scope:?} {what}")).await;
}

pub async fn patch_settings(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Path(scope): Path<String>,
    Query(q): Query<ProjectQuery>,
    Json(req): Json<PatchSettings>,
) -> ApiResult<Json<SavedSettings>> {
    let scope = parse_scope(&scope)?;
    let project = resolve_project(&s, q.project.as_deref()).await?;
    if req.ops.is_empty() || req.ops.len() > 200 {
        return Err(ApiError::bad_request("Nothing to change."));
    }
    let summary = req
        .ops
        .iter()
        .map(|op| match op {
            PatchOp::Set { path, .. } => format!("set {path}"),
            PatchOp::Remove { path } => format!("remove {path}"),
            PatchOp::Append { path, .. } => format!("add to {path}"),
            PatchOp::RemoveValue { path, .. } => format!("remove from {path}"),
        })
        .collect::<Vec<_>>()
        .join(", ");
    let (file, validated) = s
        .engine
        .control
        .settings
        .patch(
            scope,
            project.as_deref(),
            req.base_hash.as_deref(),
            &req.ops,
            s.engine.control.validator.as_ref(),
        )
        .await?;
    after_settings_write(&s, &device, scope, summary).await;
    Ok(Json(SavedSettings { file, validated }))
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReplaceSettings {
    pub base_hash: String,
    pub content: String,
}

pub async fn replace_settings(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Path(scope): Path<String>,
    Query(q): Query<ProjectQuery>,
    Json(req): Json<ReplaceSettings>,
) -> ApiResult<Json<SavedSettings>> {
    let scope = parse_scope(&scope)?;
    let project = resolve_project(&s, q.project.as_deref()).await?;
    let (file, validated) = s
        .engine
        .control
        .settings
        .replace(
            scope,
            project.as_deref(),
            &req.base_hash,
            &req.content,
            s.engine.control.validator.as_ref(),
        )
        .await?;
    after_settings_write(&s, &device, scope, "edited the file".into()).await;
    Ok(Json(SavedSettings { file, validated }))
}

pub async fn settings_history(
    State(s): State<AppState>,
    Path(scope): Path<String>,
    Query(q): Query<ProjectQuery>,
) -> ApiResult<Json<Value>> {
    let scope = parse_scope(&scope)?;
    let project = resolve_project(&s, q.project.as_deref()).await?;
    let path = s
        .engine
        .control
        .settings
        .path_for(scope, project.as_deref())?;
    Ok(Json(
        json!({"path": path, "versions": s.engine.control.settings.history(&path)}),
    ))
}

#[derive(Deserialize)]
pub struct VersionQuery {
    pub project: Option<String>,
    pub id: String,
}

pub async fn settings_version(
    Extension(caller): Extension<policy::Caller>,
    State(s): State<AppState>,
    Path(scope): Path<String>,
    Query(q): Query<VersionQuery>,
) -> ApiResult<Json<Value>> {
    let scope = parse_scope(&scope)?;
    let project = resolve_project(&s, q.project.as_deref()).await?;
    let path = s
        .engine
        .control
        .settings
        .path_for(scope, project.as_deref())?;
    caller.require(Capability::Configure)?;
    let content = s.engine.control.settings.history_content(&path, &q.id)?;
    Ok(Json(json!({"content": content})))
}

// ---------- the CLI's own views (read-only) ----------

pub async fn permissions(
    State(s): State<AppState>,
    Query(q): Query<ProjectQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        probe(&s, q.project.as_deref(), "list_permission_rules", json!({})).await?,
    ))
}

pub async fn hooks(
    State(s): State<AppState>,
    Query(q): Query<ProjectQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        probe(&s, q.project.as_deref(), "get_hooks_listing", json!({})).await?,
    ))
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TeamCatalog {
    pub google: cui_engine::team::AntigravityCatalog,
    pub performance: Vec<cui_engine::team::Performance>,
    pub max_workers: usize,
    pub astra: String,
    pub neon: String,
}

#[derive(Default, Deserialize)]
pub struct CatalogQuery {
    #[serde(default)]
    preview: bool,
}

pub async fn team_catalog(
    State(s): State<AppState>,
    Query(query): Query<CatalogQuery>,
) -> ApiResult<Json<Value>> {
    let dir = s.engine.paths.data_dir.clone();
    if query.preview {
        let preview = tokio::task::spawn_blocking(move || {
            cui_engine::team::AntigravityCatalog::preview(&dir).ok()
        })
        .await
        .map_err(anyhow::Error::from)?;
        return Ok(Json(json!(preview)));
    }
    let (google, performance) = tokio::join!(
        s.engine.sessions.antigravity(),
        cui_engine::team::performance(&s.engine.app_db)
    );
    let labels = google.clone();
    if !matches!(
        tokio::task::spawn_blocking(move || labels.save_preview(&dir)).await,
        Ok(Ok(()))
    ) {
        tracing::warn!("Could not update the Antigravity model preview.");
    }
    Ok(Json(json!(TeamCatalog {
        google,
        performance: performance?,
        max_workers: cui_engine::team::MAX_WORKERS,
        astra: cui_engine::team::ASTRA.into(),
        neon: cui_engine::team::NEON.into(),
    })))
}

pub async fn models(
    State(s): State<AppState>,
    Query(q): Query<ProjectQuery>,
) -> ApiResult<Json<Value>> {
    if s.engine.sessions.claude_bin().is_none() {
        return Ok(Json(json!({"models": [], "configuredModel": null})));
    }
    Ok(Json(
        probe(&s, q.project.as_deref(), "list_models", json!({})).await?,
    ))
}

pub async fn status(
    State(s): State<AppState>,
    Query(q): Query<ProjectQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        probe(&s, q.project.as_deref(), "get_status", json!({})).await?,
    ))
}

pub async fn memory(
    State(s): State<AppState>,
    Query(q): Query<ProjectQuery>,
) -> ApiResult<Json<Value>> {
    let project = resolve_project(&s, q.project.as_deref()).await?;
    let files = s.engine.control.resources.list(
        cui_engine::control::resources::ResourceKind::Memory,
        project.as_deref(),
    );
    Ok(Json(json!({"files":files})))
}

pub async fn context(
    State(s): State<AppState>,
    Query(q): Query<ProjectQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        probe(
            &s,
            q.project.as_deref(),
            "get_context_usage",
            json!({"detail": "summary"}),
        )
        .await?,
    ))
}

pub async fn cli_skills(
    State(s): State<AppState>,
    Query(q): Query<ProjectQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        probe(&s, q.project.as_deref(), "reload_skills", json!({})).await?,
    ))
}

pub async fn output_styles(
    State(s): State<AppState>,
    Query(q): Query<ProjectQuery>,
) -> ApiResult<Json<Value>> {
    let settings = probe(&s, q.project.as_deref(), "get_settings", json!({})).await?;
    Ok(Json(
        json!({"model_verbosity":settings["effective"]["model_verbosity"]}),
    ))
}

/// The CLI's `initialize` reply: commands, agents, models, account, output styles…
pub async fn cli_info(
    State(s): State<AppState>,
    Query(q): Query<ProjectQuery>,
) -> ApiResult<Json<Value>> {
    let cwd = probe_cwd(&s, q.project.as_deref()).await?;
    let caps = s.engine.control.probes.capabilities(&cwd).await?;
    Ok(Json(caps))
}

pub async fn usage(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(
        probe(&s, None, "get_usage", json!({"skip_behaviors": true})).await?,
    ))
}

#[derive(Deserialize)]
pub struct HistoryQuery {
    pub by: Option<String>,
    pub since: Option<String>,
}

pub async fn usage_history(
    State(s): State<AppState>,
    Query(q): Query<HistoryQuery>,
) -> ApiResult<Json<Value>> {
    let rows = s
        .engine
        .indexer
        .cost_breakdown(q.by.as_deref().unwrap_or("day"), q.since)
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    Ok(Json(json!({"rows": rows})))
}

pub async fn auto_mode(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    let settings = probe(&s, None, "get_settings", json!({})).await?;
    Ok(Json(
        json!({"approvals_reviewer":settings["effective"]["approvals_reviewer"],"approval_policy":settings["effective"]["approval_policy"]}),
    ))
}

// ---------- account ----------

pub async fn account(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    let status = probe(&s, None, "get_status", json!({})).await?;
    let account = &status["account"];
    Ok(Json(
        json!({"loggedIn":account.is_object(),"email":account["email"],"authMethod":account["type"],
        "planTier":account["planType"],"orgName":account["workspaceName"]}),
    ))
}

pub async fn logout_account(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
) -> ApiResult<StatusCode> {
    s.engine.control.ops.logout().await?;
    s.engine.control.probes.clear_account_usage();
    s.engine.control.probes.invalidate(None).await;
    audit(&s, &device, "account.logout", String::new()).await;
    s.engine.notify_config("account");
    Ok(StatusCode::NO_CONTENT)
}

// ---------- background sessions ----------

pub async fn background(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    let mut sessions:Vec<Value>=s.engine.sessions.statuses().into_iter().map(|live|{
        let started=s.engine.sessions.get(&live.session_id).map(|v|v.snapshot().started_at);
        json!({"id":live.session_id,"sessionId":live.session_id,"cwd":live.cwd,"name":live.title,"kind":"live","state":live.state,"startedAt":started})
    }).collect();
    sessions.extend(s.engine.external_sessions().into_iter().map(|external|
        json!({"id":external.session_id,"sessionId":external.session_id,"cwd":external.cwd,"name":external.name,
        "kind":"interactive","pid":external.pid,"status":external.status})));
    Ok(Json(Value::Array(sessions)))
}

pub async fn background_logs(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let Json(page) = super::sessions::messages(
        State(s),
        Path(id),
        Query(super::sessions::PageQuery {
            before: None,
            limit: Some(50),
        }),
    )
    .await?;
    let mut lines = vec![];
    for record in page.records {
        let content = &record["message"]["content"];
        if let Some(line) = content.as_str() {
            lines.push(line.to_owned());
        }
        if let Some(blocks) = content.as_array() {
            for block in blocks {
                if let Some(text) = block["text"].as_str().or_else(|| block["content"].as_str()) {
                    lines.push(text.to_owned());
                }
            }
        }
    }
    let mut text = lines.join("\n\n");
    if text.len() > 64 * 1024 {
        text = text.split_off(text.ceil_char_boundary(text.len() - 64 * 1024));
    }
    Ok(Json(json!({"text":text})))
}

pub async fn background_action(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Path((id, action)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    if !matches!(action.as_str(), "stop" | "remove") {
        return Err(ApiError::bad_request("Open the session to resume it."));
    }
    let session =
        s.engine.sessions.get(&id).ok_or_else(|| {
            ApiError::not_found("Only sessions started by ExUI can be stopped here.")
        })?;
    session.stop().await;
    let text = "Stopped. The conversation remains in history.";
    audit(&s, &device, "background.action", format!("{action} {id}")).await;
    Ok(Json(json!({"text": text})))
}

// ---------- jobs & maintenance ----------

pub async fn jobs(State(s): State<AppState>) -> Json<Value> {
    Json(json!({"jobs": s.engine.control.jobs.list()}))
}

pub async fn cancel_job(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    if s.engine.control.jobs.cancel(&id) {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("That job already finished."))
    }
}

pub async fn update_cli(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
) -> ApiResult<Json<Value>> {
    audit(&s, &device, "cli.update", String::new()).await;
    Ok(Json(json!({"job": s.engine.control.ops.update_cli()})))
}

pub async fn doctor_job(State(s): State<AppState>) -> Json<Value> {
    Json(json!({"job": s.engine.control.ops.doctor()}))
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PurgeRequest {
    pub project: String,
    pub dry_run: bool,
    #[serde(default)]
    #[ts(optional)]
    pub ids: Option<Vec<String>>,
}

pub async fn purge(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Json(req): Json<PurgeRequest>,
) -> ApiResult<Json<Value>> {
    let project = resolve_project(&s, Some(&req.project))
        .await?
        .ok_or_else(|| ApiError::bad_request("Choose a project."))?;
    // Keep the existing maintenance route, but archive only the exact previewed
    // sessions through the same reversible action as the individual session menu.
    use super::sessions::{self, ListQuery, PatchSession};
    let Json(rows) = sessions::list(
        State(s.clone()),
        Query(ListQuery {
            cwd: Some(project.display().to_string()),
            limit: Some(500),
            ..Default::default()
        }),
    )
    .await?;
    let mut eligible = Vec::new();
    let mut skipped = 0;
    for row in rows {
        let id = row.summary.session_id;
        if row.live.is_some()
            || row.external
            || row.pinned
            || row.archived
            || s.engine.ptys.for_session(&id).is_some()
        {
            skipped += 1;
        } else {
            eligible.push((id, row.summary.title));
        }
    }
    let has_more = eligible.len() > 10;
    eligible.truncate(10);
    if req.dry_run {
        let sessions: Vec<_> = eligible
            .iter()
            .map(|(id, title)| json!({"id":id,"title":title}))
            .collect();
        return Ok(Json(
            json!({"sessions":sessions,"skipped":skipped,"hasMore":has_more}),
        ));
    }
    let ids = req
        .ids
        .filter(|v| !v.is_empty() && v.len() <= 10)
        .ok_or_else(|| ApiError::bad_request("Preview the sessions first."))?;
    if ids.iter().ne(eligible.iter().map(|(id, _)| id)) {
        return Err(ApiError::conflict(
            "preview_changed",
            "Sessions changed. Review a fresh preview.",
        ));
    }
    let mut archived = vec![];
    let mut failed = vec![];
    for id in ids {
        if s.engine.sessions.get(&id).is_some()
            || s.engine.ptys.for_session(&id).is_some()
            || s.engine
                .external_sessions()
                .iter()
                .any(|x| x.session_id == id)
            || sessions::patch(
                State(s.clone()),
                Path(id.clone()),
                Json(PatchSession {
                    archived: Some(true),
                    ..Default::default()
                }),
            )
            .await
            .is_err()
        {
            failed.push(id);
        } else {
            archived.push(id);
        }
    }
    audit(
        &s,
        &device,
        "project.archive",
        format!("{} archived, {} skipped", archived.len(), failed.len()),
    )
    .await;
    Ok(Json(json!({"archived":archived,"failed":failed})))
}

// ---------- remote policy & audit ----------

/// The policy, and what View only allows (so the UI describes the real rule).
pub async fn get_policy(State(s): State<AppState>) -> Json<Value> {
    let view_only_allows: Vec<Capability> = Capability::ALL
        .into_iter()
        .filter(|c| policy::view_only_allows(*c))
        .collect();
    Json(json!({
        "policy": policy::remote_policy(&s).await.as_str(),
        "viewOnlyAllows": view_only_allows,
    }))
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PolicyRequest {
    /// "full" | "view"
    pub policy: String,
}

/// Mac only (`policy::RULES`).
pub async fn set_policy(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Json(req): Json<PolicyRequest>,
) -> ApiResult<StatusCode> {
    if !matches!(req.policy.as_str(), "full" | "view") {
        return Err(ApiError::bad_request("unknown policy"));
    }
    s.engine.app_db.kv_set(POLICY_KEY, &req.policy).await?;
    audit(&s, &device, "policy.remote", req.policy).await;
    // Signed-in devices refresh what they may do.
    s.engine.notify_config("policy");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct AuditQuery {
    pub limit: Option<i64>,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AuditEntry {
    #[ts(type = "number")]
    pub at: i64,
    pub device: Option<String>,
    pub action: String,
    pub detail: Option<String>,
}

pub async fn audit_log(
    State(s): State<AppState>,
    Query(q): Query<AuditQuery>,
) -> ApiResult<Json<Vec<AuditEntry>>> {
    let limit = q.limit.unwrap_or(50).clamp(1, 500);
    let rows = s
        .engine
        .app_db
        .call(move |c| {
            let mut st = c.prepare(
                "SELECT a.at, d.name, a.action, a.detail FROM audit_log a LEFT JOIN devices d ON d.id = a.device_id ORDER BY a.id DESC LIMIT ?1",
            )?;
            st.query_map([limit], |r| {
                Ok(AuditEntry {
                    at: r.get(0)?,
                    device: r.get(1)?,
                    action: r.get(2)?,
                    detail: r.get(3)?,
                })
            })?
            .collect()
        })
        .await?;
    Ok(Json(rows))
}
