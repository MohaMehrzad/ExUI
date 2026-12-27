use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;

use crate::auth::{
    AuthedDevice, Device, PendingCodeInfo, SESSION_COOKIE, clear_cookies, cookie_value, is_remote,
    session_cookies,
};
use crate::error::{ApiError, ApiResult};
use crate::policy::{Caller, Capability};
use crate::state::AppState;

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StartCodeRequest {
    pub device_name: String,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StartCodeResponse {
    pub id: String,
    pub code: String,
    pub expires_in: u32,
}

fn user_agent(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.chars().take(300).collect())
}

fn device_name(raw: &str) -> Result<String, ApiError> {
    let name = raw.trim();
    if name.is_empty() || name.len() > 80 {
        return Err(ApiError::bad_request("Give this device a short name."));
    }
    Ok(name.to_owned())
}

fn secure(headers: &HeaderMap) -> bool {
    is_remote(headers)
}

pub async fn start_code(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<StartCodeRequest>,
) -> ApiResult<Json<StartCodeResponse>> {
    let name = device_name(&req.device_name)?;
    let (id, code) = s
        .auth
        .start_code(name, user_agent(&headers), is_remote(&headers))?;
    Ok(Json(StartCodeResponse {
        id,
        code,
        expires_in: 300,
    }))
}

/// Polled by the waiting device. Sets the session cookie once approved.
pub async fn poll_code(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    match s.auth.poll_code(&id)? {
        None => Ok(Json(json!({"status": "pending"})).into_response()),
        Some(token) => {
            let token = s
                .auth
                .finish_code(
                    token,
                    cookie_value(&headers, SESSION_COOKIE),
                    is_remote(&headers),
                )
                .await?;
            let mut resp = Json(json!({"status": "approved"})).into_response();
            for c in session_cookies(&token, secure(&headers)) {
                resp.headers_mut().append(header::SET_COOKIE, c);
            }
            Ok(resp)
        }
    }
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ApproveCodeRequest {
    pub code: String,
}

pub async fn approve_code(
    State(s): State<AppState>,
    Extension(AuthedDevice(device)): Extension<AuthedDevice>,
    Json(req): Json<ApproveCodeRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    let name = s.auth.approve_code(&req.code, Some(device.id)).await?;
    Ok(Json(json!({"deviceName": name})))
}

pub async fn pending_codes(State(s): State<AppState>) -> Json<Vec<PendingCodeInfo>> {
    Json(s.auth.pending_codes())
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExchangeRequest {
    pub token: String,
    pub device_name: String,
}

pub async fn exchange(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ExchangeRequest>,
) -> ApiResult<Response> {
    let name = device_name(&req.device_name)?;
    let token = s
        .auth
        .exchange_login_token(
            &req.token,
            &name,
            user_agent(&headers),
            is_remote(&headers),
            cookie_value(&headers, SESSION_COOKIE),
        )
        .await?;
    let mut resp = StatusCode::NO_CONTENT.into_response();
    for c in session_cookies(&token, secure(&headers)) {
        resp.headers_mut().append(header::SET_COOKIE, c);
    }
    Ok(resp)
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MeResponse {
    pub device: Device,
    pub remote: bool,
    /// Remote, and remote devices are set to View only.
    pub view_only: bool,
    /// What this device may do right now (the UI hides what it can't).
    pub can: Vec<Capability>,
    pub build_id: String,
    pub version: String,
}

pub async fn me(
    State(s): State<AppState>,
    Extension(caller): Extension<Caller>,
) -> Json<MeResponse> {
    Json(MeResponse {
        can: caller.capabilities(),
        view_only: caller.view_only,
        remote: caller.remote,
        device: caller.device,
        build_id: s.site.build_id.clone(),
        version: env!("CARGO_PKG_VERSION").into(),
    })
}

pub async fn logout(
    State(s): State<AppState>,
    Extension(AuthedDevice(device)): Extension<AuthedDevice>,
) -> ApiResult<Response> {
    s.auth.revoke(&device.id).await?;
    let mut resp = StatusCode::NO_CONTENT.into_response();
    for c in clear_cookies() {
        resp.headers_mut().append(header::SET_COOKIE, c);
    }
    Ok(resp)
}

pub async fn devices(State(s): State<AppState>) -> ApiResult<Json<Vec<Device>>> {
    Ok(Json(s.auth.list_devices().await?))
}

pub async fn revoke_device(
    State(s): State<AppState>,
    Extension(AuthedDevice(me)): Extension<AuthedDevice>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    if !s.auth.revoke(&id).await? {
        return Err(ApiError::not_found("No such device."));
    }
    let _ = s
        .engine
        .app_db
        .audit(Some(me.id), "device.revoke", Some(id))
        .await;
    Ok(StatusCode::NO_CONTENT)
}
