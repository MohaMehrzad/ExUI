//! API errors: `{"error": {"code": "...", "message": "..."}}` with a proper status code.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", message)
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", message)
    }
    pub fn conflict(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, code, message)
    }
    pub fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Sign in to continue.",
        )
    }
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", message)
    }
    pub fn too_many() -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "Too many attempts. Wait a minute and try again.",
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if self.status.is_server_error() {
            tracing::error!(code = self.code, message = %self.message, "request failed");
        }
        (
            self.status,
            Json(json!({"error": {"code": self.code, "message": self.message}})),
        )
            .into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            format!("{e:#}"),
        )
    }
}

impl From<cui_engine::claude::StartError> for ApiError {
    fn from(e: cui_engine::claude::StartError) -> Self {
        use cui_engine::claude::StartError as E;
        let code = match &e {
            E::CliMissing => "cli_missing",
            E::LockedByTerminal => "locked_by_terminal",
            E::ParentBusy => "parent_busy",
            E::TooMany(_) => "too_many_sessions",
            E::MissingFolder(_) => "missing_folder",
            E::Invalid(_) => "invalid",
            E::Other(_) => "start_failed",
        };
        let status = match &e {
            E::Invalid(_) => StatusCode::BAD_REQUEST,
            E::Other(_) => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::CONFLICT,
        };
        Self::new(status, code, e.to_string())
    }
}

impl From<cui_engine::claude::SessionError> for ApiError {
    fn from(e: cui_engine::claude::SessionError) -> Self {
        use cui_engine::claude::SessionError as E;
        match e {
            E::Exited => Self::conflict("not_live", "The session isn't running."),
            E::Timeout => Self::new(
                StatusCode::GATEWAY_TIMEOUT,
                "timeout",
                "Codex didn't answer in time.",
            ),
            E::Cli(m) => Self::conflict("cli_error", m),
        }
    }
}
