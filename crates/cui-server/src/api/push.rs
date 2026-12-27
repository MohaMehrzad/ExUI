//! Web Push for this device: the server's public key, subscribing, unsubscribing, a test.

use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use serde::Serialize;
use ts_rs::TS;

use crate::auth::AuthedDevice;
use crate::error::{ApiError, ApiResult};
use crate::push::{Message, Subscription};
use crate::state::AppState;

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PushInfo {
    /// The VAPID public key (base64url): the browser's `applicationServerKey`.
    pub public_key: String,
    /// This device gets push notifications.
    pub subscribed: bool,
    // Compare against this browser without exposing the push endpoint.
    pub endpoint_hash: Option<String>,
}

pub async fn info(
    State(s): State<AppState>,
    Extension(AuthedDevice(device)): Extension<AuthedDevice>,
) -> ApiResult<Json<PushInfo>> {
    let endpoint_hash = s.push.endpoint_hash(&device.id).await?;
    Ok(Json(PushInfo {
        public_key: s.push.public_key().to_owned(),
        subscribed: endpoint_hash.is_some(),
        endpoint_hash,
    }))
}

pub async fn subscribe(
    State(s): State<AppState>,
    Extension(AuthedDevice(device)): Extension<AuthedDevice>,
    Json(sub): Json<Subscription>,
) -> ApiResult<StatusCode> {
    s.push
        .subscribe(&device.id, sub)
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    crate::api::control::audit(
        &s,
        &AuthedDevice(device.clone()),
        "push.subscribe",
        device.name.clone(),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn unsubscribe(
    State(s): State<AppState>,
    Extension(AuthedDevice(device)): Extension<AuthedDevice>,
) -> ApiResult<StatusCode> {
    s.push.unsubscribe(&device.id).await?;
    crate::api::control::audit(
        &s,
        &AuthedDevice(device.clone()),
        "push.unsubscribe",
        device.name.clone(),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

/// Sends a notification to this device now (no delay), to check that it arrives.
pub async fn test(
    State(s): State<AppState>,
    Extension(AuthedDevice(device)): Extension<AuthedDevice>,
) -> ApiResult<StatusCode> {
    let msg = Message {
        title: "Notifications work".into(),
        body: "ExUI will tell you here when Codex needs you or finishes a long task.".into(),
        session_id: None,
        tag: Some("exui-test".into()),
        waiting: None,
        urgent: true,
    };
    if s.push.send_all(&msg, Some(&device.id)).await == 0 {
        return Err(ApiError::bad_request(
            "The push service didn't accept the notification. Turn notifications off and on again.",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}
