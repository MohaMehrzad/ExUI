//! Only an operator with Configure permission can inspect a project file,
//! edit knowledge or grant sharing. No notes or paths go into the audit log.
use super::control::{audit, trusted_project};
use crate::auth::AuthedDevice;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use axum::Json;
use axum::extract::{Extension, Query, State};
use axum::http::StatusCode;
use cui_engine::team::memory::{self, MemoryError, ProjectMemory, ProjectMemoryChange};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use tokio::sync::Semaphore;

static READERS: Semaphore = Semaphore::const_new(4);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    project: String,
    scope: Option<String>,
}

impl From<MemoryError> for ApiError {
    fn from(err: MemoryError) -> Self {
        match err {
            MemoryError::Conflict => Self::conflict("changed_elsewhere", err.to_string()),
            MemoryError::Scope => Self::forbidden(err.to_string()),
            MemoryError::Invalid(message) => Self::bad_request(message),
            MemoryError::Unavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "memory_unavailable",
                err.to_string(),
            ),
        }
    }
}

async fn project(s: &AppState, target: &Target) -> ApiResult<PathBuf> {
    let path = trusted_project(s, Some(&target.project))
        .await?
        .ok_or_else(|| ApiError::bad_request("Choose an ExUI project."))?;
    if path == s.engine.paths.home
        || path.starts_with(&s.engine.paths.claude_dir)
        || path.starts_with(&s.engine.paths.data_dir)
    {
        return Err(MemoryError::Scope.into());
    }
    Ok(path)
}

pub async fn get(
    State(s): State<AppState>,
    Query(target): Query<Target>,
) -> ApiResult<Json<ProjectMemory>> {
    let _permit = READERS.try_acquire().map_err(|_| ApiError::too_many())?;
    let cwd = project(&s, &target).await?;
    Ok(Json(memory::read(&s.engine.app_db, &cwd).await?))
}

pub async fn post(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    Query(target): Query<Target>,
    Json(change): Json<ProjectMemoryChange>,
) -> ApiResult<Json<Value>> {
    let _permit = READERS.try_acquire().map_err(|_| ApiError::too_many())?;
    let cwd = project(&s, &target).await?;
    let scope = target.scope.as_deref().ok_or(MemoryError::Conflict)?;
    if let ProjectMemoryChange::Preview(req) = change {
        let preview = memory::preview(
            &s.engine.app_db,
            &cwd,
            scope,
            req.expected_revision,
            req.anchor,
        )
        .await?;
        return Ok(Json(json!(preview)));
    }
    let action = change.action();
    let updated = memory::change(&s.engine.app_db, &cwd, scope, change).await?;
    audit(
        &s,
        &device,
        action,
        format!("revision {}", updated.revision),
    )
    .await;
    let _ = s.engine.config_changed.send("team-memory".into());
    Ok(Json(json!(updated)))
}
