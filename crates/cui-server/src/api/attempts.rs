//! "Try N ways" (cui-engine/src/attempts.rs): start, look, keep one, discard all.

use axum::Json;
use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use cui_engine::attempts::{AttemptGroup, MAX_ATTEMPTS, MIN_ATTEMPTS, StartAttempts};
use cui_engine::claude::LaunchOptions;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::api::sessions::{build_content, check_launch, ensure_trusted};
use crate::error::{ApiError, ApiResult};
use crate::policy::Caller;
use crate::state::AppState;

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NewAttemptsRequest {
    pub cwd: String,
    pub text: String,
    /// How many ways (2–4).
    pub count: usize,
    #[serde(default)]
    pub options: LaunchOptions,
    /// The user confirmed the trust prompt for this folder.
    #[serde(default)]
    pub trust_folder: bool,
}

pub async fn start(
    State(s): State<AppState>,
    Extension(caller): Extension<Caller>,
    Json(req): Json<NewAttemptsRequest>,
) -> ApiResult<Json<AttemptGroup>> {
    if !(MIN_ATTEMPTS..=MAX_ATTEMPTS).contains(&req.count) {
        return Err(ApiError::bad_request(format!(
            "Try between {MIN_ATTEMPTS} and {MAX_ATTEMPTS} ways."
        )));
    }
    // The attempts start in "Accept edits" unless another mode was chosen: same rules as any start.
    let mut options = req.options.clone();
    options
        .permission_mode
        .get_or_insert_with(|| "acceptEdits".into());
    check_launch(&caller, &options)?;
    build_content(&req.text, &[])?;
    let cwd = cui_engine::claude::manager::check_folder(std::path::Path::new(&req.cwd))
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let cwd_str = cwd.display().to_string();
    ensure_trusted(&s, &caller, &cwd_str, req.trust_folder).await?;
    s.engine.workspaces.touch(&cwd_str).await?;
    // Finish allocation or rollback even if the browser disconnects. Keep a
    // write permit until all sessions and the recovery record are settled.
    let permit = s.update_gate.enter()?;
    let engine = s.engine.clone();
    let group = tokio::spawn(async move {
        let _permit = permit;
        engine
            .start_attempts(StartAttempts {
                cwd,
                text: req.text,
                count: req.count,
                options,
            })
            .await
    })
    .await
    .map_err(|_| {
        ApiError::conflict(
            "attempts_interrupted",
            "Attempt setup was interrupted. Inspect recent attempts.",
        )
    })?
    .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let _ = s
        .engine
        .app_db
        .audit(
            Some(caller.device.id.clone()),
            "attempts.start",
            Some(format!(
                "{} ×{} {}",
                group.id,
                group.attempts.len(),
                group.repo
            )),
        )
        .await;
    Ok(Json(group))
}

pub async fn get(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<AttemptGroup>> {
    s.engine
        .attempts
        .get(&id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("No such attempt."))
}

#[derive(Deserialize, Default)]
pub struct ListQuery {
    pub limit: Option<u32>,
}

pub async fn list(
    State(s): State<AppState>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Vec<AttemptGroup>>> {
    Ok(Json(
        s.engine
            .attempts
            .list(q.limit.unwrap_or(20).clamp(1, 100))
            .await?,
    ))
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AttemptDiff {
    pub diff: String,
    pub revision: String,
}

pub async fn diff(
    State(s): State<AppState>,
    Path((id, n)): Path<(String, u32)>,
) -> ApiResult<Json<AttemptDiff>> {
    let (diff, revision) = s
        .engine
        .attempts
        .diff(&id, n)
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    Ok(Json(AttemptDiff { diff, revision }))
}

#[derive(Deserialize)]
pub struct KeepRequest {
    revision: Option<String>,
}

pub async fn keep(
    State(s): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path((id, n)): Path<(String, u32)>,
    req: Option<Json<KeepRequest>>,
) -> ApiResult<StatusCode> {
    s.engine
        .keep_attempt(&id, n, req.as_ref().and_then(|r| r.revision.as_deref()))
        .await
        .map_err(|e| ApiError::conflict("not_applied", e.to_string()))?;
    let _ = s
        .engine
        .app_db
        .audit(
            Some(caller.device.id.clone()),
            "attempts.keep",
            Some(format!("{id} {n}")),
        )
        .await;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn discard(
    State(s): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    s.engine
        .discard_attempts(&id)
        .await
        .map_err(|e| ApiError::conflict("not_discarded", e.to_string()))?;
    let _ = s
        .engine
        .app_db
        .audit(Some(caller.device.id.clone()), "attempts.discard", Some(id))
        .await;
    Ok(StatusCode::NO_CONTENT)
}
