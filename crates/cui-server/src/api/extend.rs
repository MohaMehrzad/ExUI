//! MCP servers, plugins/marketplaces and file-based resources (agents, skills, commands,
//! output styles, memory, rules).

use std::path::PathBuf;

use axum::Json;
use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use cui_engine::control::resources::{ResourceError, ResourceKind, ResourceSource};
use serde::Deserialize;
use serde_json::{Value, json};
use ts_rs::TS;

use super::control::{ProjectQuery, audit, known_projects, resolve_project, trusted_project};
use crate::auth::AuthedDevice;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

impl From<ResourceError> for ApiError {
    fn from(e: ResourceError) -> Self {
        match e {
            ResourceError::Conflict(_) => ApiError::conflict("changed_elsewhere", e.to_string()),
            ResourceError::Forbidden(m) => ApiError::forbidden(m),
            ResourceError::BadRequest(m) => ApiError::bad_request(m),
            ResourceError::NotFound => ApiError::not_found("Not found."),
            ResourceError::Io(err) => ApiError::from(err),
        }
    }
}

/// Where to run MCP probes and `codex mcp …`: a trusted project (it starts the project's MCP
/// servers and hooks) or the neutral folder.
async fn mcp_cwd(s: &AppState, project: Option<&str>) -> ApiResult<PathBuf> {
    let p = trusted_project(s, project).await?;
    Ok(s.engine.control.probes.cwd_for(p.as_deref()))
}

fn changed(s: &AppState, topic: &str) {
    s.engine.notify_config(topic);
}

// ---------- MCP ----------

fn mcp_error(error: anyhow::Error) -> ApiError {
    if matches!(
        error.downcast_ref::<cui_engine::control::settings::SettingsError>(),
        Some(cui_engine::control::settings::SettingsError::Conflict(_))
    ) {
        return ApiError::conflict(
            "changed_elsewhere",
            "This MCP registration changed. Reopen it to review the latest settings.",
        );
    }
    ApiError::bad_request(error.to_string())
}

fn require_revision(revision: Option<&str>) -> ApiResult<&str> {
    revision.filter(|v| !v.is_empty()).ok_or_else(|| {
        ApiError::conflict(
            "stale_registration",
            "Reopen this server before editing it.",
        )
    })
}

pub async fn mcp_list(
    State(s): State<AppState>,
    Query(q): Query<ProjectQuery>,
) -> ApiResult<Json<Value>> {
    let cwd = mcp_cwd(&s, q.project.as_deref()).await?;
    Ok(Json(
        json!({"servers": s.engine.control.mcp.list(&cwd).await?}),
    ))
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct McpSave {
    pub project: Option<String>,
    pub revision: Option<String>,
    pub name: String,
    /// user | project
    pub scope: String,
    #[ts(type = "Record<string, unknown>")]
    pub config: Value,
}

pub async fn mcp_add(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Json(req): Json<McpSave>,
) -> ApiResult<StatusCode> {
    let cwd = mcp_cwd(&s, req.project.as_deref()).await?;
    if req.scope != "user" && req.project.is_none() {
        return Err(ApiError::bad_request(
            "Choose a project for project-level servers.",
        ));
    }
    s.engine
        .control
        .mcp
        .add(&cwd, &req.name, &req.scope, &req.config)
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    audit(
        &s,
        &device,
        "mcp.add",
        format!("{} ({})", req.name, req.scope),
    )
    .await;
    changed(&s, "mcp");
    Ok(StatusCode::NO_CONTENT)
}

pub async fn mcp_update(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Path(name): Path<String>,
    Json(req): Json<McpSave>,
) -> ApiResult<StatusCode> {
    let cwd = mcp_cwd(&s, req.project.as_deref()).await?;
    if name != req.name {
        return Err(ApiError::bad_request(
            "The server name does not match this registration.",
        ));
    }
    s.engine
        .control
        .mcp
        .update(
            &cwd,
            &name,
            &req.scope,
            require_revision(req.revision.as_deref())?,
            &req.config,
        )
        .await
        .map_err(mcp_error)?;
    audit(&s, &device, "mcp.update", format!("{name} ({})", req.scope)).await;
    changed(&s, "mcp");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct McpRemoveQuery {
    pub project: Option<String>,
    pub revision: Option<String>,
    pub scope: String,
}

pub async fn mcp_remove(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Path(name): Path<String>,
    Query(q): Query<McpRemoveQuery>,
) -> ApiResult<StatusCode> {
    let cwd = mcp_cwd(&s, q.project.as_deref()).await?;
    s.engine
        .control
        .mcp
        .remove(
            &cwd,
            &name,
            &q.scope,
            require_revision(q.revision.as_deref())?,
        )
        .await
        .map_err(mcp_error)?;
    audit(&s, &device, "mcp.remove", format!("{name} ({})", q.scope)).await;
    changed(&s, "mcp");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct McpAction {
    pub project: Option<String>,
    pub login_handle: Option<String>,
    pub require_receipt: Option<bool>,
    pub scope: Option<String>,
    pub revision: Option<String>,
    pub enabled: Option<bool>,
}

pub async fn mcp_action(
    State(s): State<AppState>,
    Extension(caller): Extension<crate::policy::Caller>,
    Extension(device): Extension<AuthedDevice>,
    Path((name, action)): Path<(String, String)>,
    Json(req): Json<McpAction>,
) -> ApiResult<Json<Value>> {
    // Releasing an existing callback never starts the project again. Allow it
    // even after the folder is removed or its trust has been revoked.
    if matches!(action.as_str(), "close-login" | "confirm-login") {
        let handle = req
            .login_handle
            .as_deref()
            .ok_or_else(|| ApiError::bad_request("Missing sign-in handle."))?;
        let probes = &s.engine.control.probes;
        if action == "confirm-login" {
            return Ok(Json(
                json!({"active": s.engine.control.mcp.confirm_login(&device.0.id, &name, handle)}),
            ));
        }
        probes.close_login(&device.0.id, &name, handle)?;
        return Ok(Json(Value::Null));
    }
    let cwd = mcp_cwd(&s, req.project.as_deref()).await?;
    let mcp = &s.engine.control.mcp;
    let reply = match action.as_str() {
        "toggle" => {
            let enabled = req
                .enabled
                .ok_or_else(|| ApiError::bad_request("enabled is required"))?;
            let revision = require_revision(req.revision.as_deref())?;
            mcp.toggle(
                &cwd,
                &name,
                req.scope.as_deref().unwrap_or_default(),
                revision,
                enabled,
            )
            .await
            .map_err(mcp_error)?;
            audit(&s, &device, "mcp.toggle", format!("{name} → {enabled}")).await;
            Value::Null
        }
        "reconnect" => {
            let reloaded = mcp
                .reconnect(&cwd, &name)
                .await
                .map_err(|e| ApiError::bad_request(e.to_string()))?;
            audit(&s, &device, "mcp.reconnect", name.clone()).await;
            json!(reloaded)
        }
        "login" => {
            // Subscribe before starting the callback to close the race with
            // logout and a switch to view-only access on a remote device.
            let access = s.auth.socket_access(&device.0.id, caller.remote).await?;
            let owner = cui_engine::control::probe::LoginAccess {
                device: device.0.id.clone(),
                remote: caller.remote,
                closed: Box::pin(access.closed()),
                require_receipt: req.require_receipt.unwrap_or(false),
            };
            let link = mcp.login(&cwd, &name, owner).await.map_err(mcp_error)?;
            return Ok(Json(link));
        }
        "logout" => {
            mcp.logout(&cwd, &name)
                .await
                .map_err(|e| ApiError::bad_request(e.to_string()))?;
            audit(&s, &device, "mcp.logout", name.clone()).await;
            Value::Null
        }
        _ => return Err(ApiError::bad_request("unknown action")),
    };
    changed(&s, "mcp");
    Ok(Json(reply))
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct McpTest {
    pub project: Option<String>,
    pub scope: Option<String>,
    pub revision: Option<String>,
    pub name: String,
    #[ts(type = "Record<string, unknown>")]
    pub config: Value,
}

pub async fn mcp_test(
    Extension(device): Extension<AuthedDevice>,
    State(s): State<AppState>,
    Path(action): Path<String>,
    Json(req): Json<McpTest>,
) -> ApiResult<Json<Value>> {
    if action != "test" {
        return Err(ApiError::not_found("Unknown MCP action."));
    }
    // Testing runs the server's command on the Mac.
    let cwd = mcp_cwd(&s, req.project.as_deref()).await?;
    audit(&s, &device, "mcp.test", req.name.clone()).await;
    let result = s
        .engine
        .control
        .mcp
        .test(
            &cwd,
            &req.name,
            &req.config,
            req.revision
                .as_deref()
                .map(|rev| (req.scope.as_deref().unwrap_or_default(), rev)),
        )
        .await
        .map_err(mcp_error)?;
    Ok(Json(json!({"server": result})))
}

#[derive(Deserialize)]
pub struct SecretQuery {
    pub project: Option<String>,
    pub scope: String,
    pub revision: Option<String>,
    pub field: String,
    pub key: String,
}

pub async fn mcp_secret(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Path(name): Path<String>,
    Query(q): Query<SecretQuery>,
) -> ApiResult<Json<Value>> {
    s.auth.rate_limit("secret.reveal", 30.0)?;
    let cwd = mcp_cwd(&s, q.project.as_deref()).await?;
    let value = s
        .engine
        .control
        .mcp
        .secret(
            &cwd,
            &name,
            &q.scope,
            require_revision(q.revision.as_deref())?,
            &q.field,
            &q.key,
        )
        .map_err(mcp_error)?;
    audit(
        &s,
        &device,
        "secret.reveal",
        format!("mcp {name} {} {}", q.field, q.key),
    )
    .await;
    Ok(Json(json!({"value": value})))
}

// ---------- plugins ----------

#[derive(Deserialize)]
pub struct PluginListQuery {
    #[serde(default)]
    pub available: bool,
}

pub async fn plugins(
    State(s): State<AppState>,
    Query(q): Query<PluginListQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(s.engine.control.plugins.list(q.available).await?))
}

pub async fn marketplaces(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"marketplaces": s.engine.control.plugins.marketplaces().await?}),
    ))
}

pub async fn plugin_details(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"text": s.engine.control.plugins.details(&id).await?}),
    ))
}

pub async fn plugin_config(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(s.engine.control.plugins.config(&id).await?))
}

pub async fn plugin_set_config(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Path(id): Path<String>,
    Json(values): Json<Value>,
) -> ApiResult<Json<Value>> {
    let out = s.engine.control.plugins.set_config(&id, &values).await?;
    audit(&s, &device, "plugin.configure", id).await;
    changed(&s, "plugins");
    Ok(Json(out))
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PluginInstall {
    pub id: String,
    pub request_id: Option<String>,
    pub scope: Option<String>,
    #[serde(default)]
    pub accept_command: bool,
}

pub async fn plugin_install(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Json(req): Json<PluginInstall>,
) -> ApiResult<Json<Value>> {
    let job = s
        .engine
        .control
        .plugins
        .install(
            &req.id,
            req.scope.as_deref().unwrap_or("user"),
            req.accept_command,
            req.request_id.as_deref(),
        )
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    audit(&s, &device, "plugin.install", req.id).await;
    Ok(Json(json!({"job": job})))
}

#[derive(Deserialize, TS, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct PluginAction {
    pub scope: Option<String>,
    pub keep_data: bool,
}

pub async fn plugin_action(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Path((id, action)): Path<(String, String)>,
    Json(req): Json<PluginAction>,
) -> ApiResult<Json<Value>> {
    let p = &s.engine.control.plugins;
    let reply = match action.as_str() {
        "enable" | "disable" => {
            p.set_enabled(&id, req.scope.as_deref(), action == "enable")
                .await
                .map_err(|e| ApiError::bad_request(e.to_string()))?;
            changed(&s, "plugins");
            Value::Null
        }
        "update" => {
            json!({"job": p.update(&id, req.scope.as_deref()).map_err(|e| ApiError::bad_request(e.to_string()))?})
        }
        "uninstall" => json!({"job": p
            .uninstall(&id, req.scope.as_deref().unwrap_or("user"), req.keep_data)
            .map_err(|e| ApiError::bad_request(e.to_string()))?}),
        _ => return Err(ApiError::bad_request("unknown action")),
    };
    audit(&s, &device, &format!("plugin.{action}"), id).await;
    Ok(Json(reply))
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MarketplaceAdd {
    pub source: String,
}

pub async fn marketplace_add(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Json(req): Json<MarketplaceAdd>,
) -> ApiResult<Json<Value>> {
    let job = s
        .engine
        .control
        .plugins
        .add_marketplace(&req.source)
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    audit(&s, &device, "marketplace.add", req.source).await;
    Ok(Json(json!({"job": job})))
}

pub async fn marketplace_update(
    Extension(device): Extension<AuthedDevice>,
    State(s): State<AppState>,
    Path(name): Path<String>,
) -> ApiResult<Json<Value>> {
    audit(&s, &device, "marketplace.update", name.clone()).await;
    let name = (name != "all").then_some(name);
    let job = s
        .engine
        .control
        .plugins
        .update_marketplace(name.as_deref())
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    Ok(Json(json!({"job": job})))
}

pub async fn marketplace_remove(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Path(name): Path<String>,
) -> ApiResult<StatusCode> {
    s.engine
        .control
        .plugins
        .remove_marketplace(&name)
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    audit(&s, &device, "marketplace.remove", name).await;
    changed(&s, "plugins");
    Ok(StatusCode::NO_CONTENT)
}

// ---------- resources (agents, skills, commands, output styles, memory, rules) ----------

#[derive(Deserialize)]
pub struct ResourceListQuery {
    pub kind: ResourceKind,
    pub project: Option<String>,
}

pub async fn resources(
    State(s): State<AppState>,
    Query(q): Query<ResourceListQuery>,
) -> ApiResult<Json<Value>> {
    let project = resolve_project(&s, q.project.as_deref()).await?;
    let rf = s.engine.control.resources.clone();
    let items = tokio::task::spawn_blocking(move || rf.list(q.kind, project.as_deref()))
        .await
        .map_err(|e| ApiError::from(anyhow::anyhow!(e)))?;
    Ok(Json(json!({"items": items})))
}

#[derive(Deserialize)]
pub struct PathQuery {
    pub path: String,
}

pub async fn resource_get(
    State(s): State<AppState>,
    Query(q): Query<PathQuery>,
) -> ApiResult<Json<Value>> {
    let projects = known_projects(&s).await?;
    let content = s
        .engine
        .control
        .resources
        .read(std::path::Path::new(&q.path), &projects)?;
    Ok(Json(json!(content)))
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ResourceSave {
    pub path: String,
    pub project: Option<String>,
    /// "" when creating a file that doesn't exist yet.
    pub base_hash: String,
    pub content: String,
}

pub async fn resource_put(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Json(req): Json<ResourceSave>,
) -> ApiResult<Json<Value>> {
    let project = resolve_project(&s, req.project.as_deref()).await?;
    let projects = project.as_slice();
    s.engine
        .control
        .resources
        .validate_candidate(
            std::path::Path::new(&req.path),
            &req.content,
            projects,
            &s.engine.control.probes,
        )
        .await?;
    let saved = s.engine.control.resources.write(
        std::path::Path::new(&req.path),
        &req.base_hash,
        &req.content,
        projects,
    )?;
    audit(&s, &device, "file.write", req.path).await;
    s.engine.control.probes.invalidate(None).await;
    changed(&s, "resources");
    Ok(Json(json!(saved)))
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ResourceCreate {
    pub kind: ResourceKind,
    /// user | project
    pub source: ResourceSource,
    pub project: Option<String>,
    pub name: String,
    pub content: String,
}

pub async fn resource_create(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Json(req): Json<ResourceCreate>,
) -> ApiResult<Json<Value>> {
    let project = resolve_project(&s, req.project.as_deref()).await?;
    let path =
        s.engine
            .control
            .resources
            .new_path(req.kind, req.source, project.as_deref(), &req.name)?;
    let projects = project.as_slice();
    let Some(base_hash) = s
        .engine
        .control
        .resources
        .creation_base(&path, req.kind, projects)?
    else {
        return Err(ApiError::conflict(
            "exists",
            "Something with that name already exists.",
        ));
    };
    s.engine
        .control
        .resources
        .validate_candidate(&path, &req.content, projects, &s.engine.control.probes)
        .await?;
    let saved = s
        .engine
        .control
        .resources
        .write(&path, &base_hash, &req.content, projects)?;
    audit(&s, &device, "file.create", path.display().to_string()).await;
    s.engine.control.probes.invalidate(None).await;
    changed(&s, "resources");
    Ok(Json(json!(saved)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceDelete {
    path: String,
    project: Option<String>,
    base_hash: String,
}

pub async fn resource_delete(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Query(q): Query<ResourceDelete>,
) -> ApiResult<StatusCode> {
    let project = resolve_project(&s, q.project.as_deref()).await?;
    let rf = s.engine.control.resources.clone();
    let path = q.path.clone();
    tokio::task::spawn_blocking(move || {
        rf.delete(
            std::path::Path::new(&path),
            &q.base_hash,
            project.as_slice(),
        )
    })
    .await
    .map_err(|e| ApiError::from(anyhow::anyhow!(e)))??;
    audit(&s, &device, "file.delete", q.path).await;
    s.engine.control.probes.invalidate(None).await;
    changed(&s, "resources");
    Ok(StatusCode::NO_CONTENT)
}

pub async fn resource_history(
    State(s): State<AppState>,
    Query(q): Query<PathQuery>,
) -> ApiResult<Json<Value>> {
    let projects = known_projects(&s).await?;
    // Only for files the caller may read.
    s.engine
        .control
        .resources
        .read(std::path::Path::new(&q.path), &projects)?;
    Ok(Json(
        json!({"versions": s.engine.control.resources.history(std::path::Path::new(&q.path))}),
    ))
}

#[derive(Deserialize)]
pub struct ResourceVersionQuery {
    pub path: String,
    pub id: String,
}

pub async fn resource_version(
    State(s): State<AppState>,
    Query(q): Query<ResourceVersionQuery>,
) -> ApiResult<Json<Value>> {
    let projects = known_projects(&s).await?;
    s.engine
        .control
        .resources
        .read(std::path::Path::new(&q.path), &projects)?;
    let content = s
        .engine
        .control
        .resources
        .history_content(std::path::Path::new(&q.path), &q.id)?;
    Ok(Json(json!({"content": content})))
}
