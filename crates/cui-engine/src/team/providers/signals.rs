//! Translate provider diagnostics into safe, typed control signals. Never
//! include a CLI message, stderr, rejected prompt or credentials in a report.
use anyhow::Result;
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FailureKind {
    RateLimited,
    Unavailable,
    Transient,
    Incomplete,
    Rejected,
}

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub(super) struct Failure {
    pub(super) kind: FailureKind,
    pub(super) retry_after: Option<Duration>,
    pub(super) local_cooldown: bool,
    message: &'static str,
}

pub(crate) fn failure_kind(error: &anyhow::Error) -> FailureKind {
    error
        .downcast_ref::<Failure>()
        .map_or(FailureKind::Rejected, |e| e.kind)
}

impl Failure {
    pub(super) fn new(kind: FailureKind, message: &'static str) -> Self {
        Self {
            kind,
            message,
            retry_after: None,
            local_cooldown: false,
        }
    }

    pub(super) fn incomplete(message: &'static str) -> Self {
        Self::new(FailureKind::Incomplete, message)
    }

    pub(super) fn unavailable(message: &'static str) -> Self {
        Self::new(FailureKind::Unavailable, message)
    }

    pub(super) fn cooling() -> Self {
        Self {
            local_cooldown: true,
            ..Self::new(
                FailureKind::RateLimited,
                "Provider quota cooldown is still active.",
            )
        }
    }

    pub(super) fn provider(data: &Value, fallback: &'static str) -> Self {
        // Codex provides an error enum or a tagged error with httpStatusCode.
        // Antigravity can instead return a status, error string or error object.
        let detail = data.get("error").filter(|v| !v.is_null()).unwrap_or(data);
        let meta = detail.get("data").unwrap_or(detail);
        let info = &meta["codexErrorInfo"];
        let network = info.as_object().and_then(|fields| fields.values().next());
        let sources = [network.unwrap_or(&Value::Null), info, meta, detail, data];
        let code = sources.iter().find_map(|v| {
            [
                "httpStatusCode",
                "statusCode",
                "status_code",
                "code",
                "status",
            ]
            .iter()
            .find_map(|key| nonnegative(&v[key]).filter(|n| (100..600).contains(n)))
        });
        let status = sources
            .iter()
            .flat_map(|v| {
                ["status", "reason", "code", "type"]
                    .into_iter()
                    .filter_map(|k| v[k].as_str())
            })
            .chain(info.as_str())
            .collect::<Vec<_>>();
        let message = detail
            .as_str()
            .or_else(|| detail["message"].as_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let named = |names: &[&str]| {
            status
                .iter()
                .any(|s| names.iter().any(|n| n.eq_ignore_ascii_case(s)))
        };
        // An explicit policy error outranks incidental error text. Never route
        // around a denial by reinterpreting its message as unavailability.
        if named(&[
            "inferenceHookDenied",
            "badRequest",
            "cyberPolicy",
            "bioPolicy",
            "misalignmentPolicyViolation",
            "sandboxError",
            "tooManyDenials",
            "sessionBudgetExceeded",
            "apiKeySpendLimitExceeded",
            "projectSpendLimitExceeded",
            "organizationSpendLimitExceeded",
            "gatewaySpendLimitExceeded",
            "PERMISSION_DENIED",
            "content_filter",
        ]) || code == Some(403)
        {
            return Self::new(FailureKind::Rejected, fallback);
        }
        if code == Some(429)
            || named(&[
                "usageLimitExceeded",
                "rateLimitExceeded",
                "RESOURCE_EXHAUSTED",
                "rate_limit_exceeded",
                "quota_exceeded",
            ])
            || [
                "rate limit exceeded",
                "too many requests",
                "quota exceeded",
                "resource_exhausted",
                "http 429",
                "status 429",
                "429 too many requests",
            ]
            .iter()
            .any(|s| message.contains(s))
        {
            return Self {
                retry_after: sources.iter().filter_map(|v| retry_after(v)).max(),
                ..Self::new(
                    FailureKind::RateLimited,
                    "The provider reported a rate or quota limit.",
                )
            };
        }
        if code == Some(401)
            || named(&[
                "unauthorized",
                "UNAUTHENTICATED",
                "modelNotFound",
                "MODEL_NOT_FOUND",
                "flexUnavailable",
            ])
            || message.starts_with("unauthenticated")
            || message.starts_with("not logged in")
        {
            return Self::unavailable(
                "Model unavailable. Check the provider sign-in and model access.",
            );
        }
        if matches!(code, Some(408 | 500 | 502 | 503 | 504))
            || named(&[
                "serverOverloaded",
                "internalServerError",
                "UNAVAILABLE",
                "DEADLINE_EXCEEDED",
            ])
            || (network.is_some() && code.is_none())
            || [
                "service is currently unavailable",
                "unavailable (code 503)",
                "http 503",
                "status 503",
                "503 service unavailable",
                "deadline exceeded",
                "stream idle timeout",
                "load code assist",
                "fetchavailablemodels failed",
                "temporarily unavailable",
                "bad gateway",
                "gateway timeout",
                "connection reset",
                "unexpected eof",
            ]
            .iter()
            .any(|s| message.contains(s))
        {
            return Self::new(
                FailureKind::Transient,
                "The model service temporarily failed to respond.",
            );
        }
        if named(&[
            "contextWindowExceeded",
            "incomplete",
            "TIMEOUT",
            "WAITING",
            "RUNNING",
            "max_output_tokens",
            "max_tokens",
            "length",
        ]) {
            return Self::incomplete("The provider did not finish its response.");
        }
        Self::new(FailureKind::Rejected, fallback)
    }
}

fn nonnegative(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.trim().parse().ok())
}

// Only numeric durations are trustworthy here. Neither CLI supplies raw HTTP
// headers as a stable contract. Bound malformed numeric delays before Instant +.
fn retry_after(v: &Value) -> Option<Duration> {
    const MAX_DELAY: Duration = Duration::from_secs(7 * 24 * 60 * 60);
    let duration = ["retryAfterMs", "retry_after_ms"]
        .iter()
        .find_map(|k| nonnegative(&v[k]).map(Duration::from_millis))
        .or_else(|| {
            [
                "retryAfterSeconds",
                "retry_after_seconds",
                "retryAfter",
                "retry_after",
                "retry-after",
                "Retry-After",
            ]
            .iter()
            .find_map(|key| nonnegative(&v[key]).or_else(|| nonnegative(&v["headers"][key])))
            .map(Duration::from_secs)
        })?;
    Some(duration.min(MAX_DELAY))
}

pub(super) fn ensure_complete(value: &Value) -> Result<()> {
    for key in ["finishReason", "finish_reason", "stop_reason", "stopReason"] {
        if let Some(reason) = value.get(key).filter(|v| !v.is_null())
            && !matches!(
                reason.as_str(),
                Some("stop" | "STOP" | "end_turn" | "completed" | "COMPLETED")
            )
        {
            return Err(Failure::incomplete("The provider did not report a clean finish.").into());
        }
    }
    for flag in ["truncated", "incomplete"] {
        if value.get(flag).is_some_and(|v| !v.is_null() && v != false) {
            return Err(Failure::incomplete("The provider marked this result incomplete.").into());
        }
    }
    if !value["incomplete_details"].is_null() || !value["incompleteDetails"].is_null() {
        return Err(Failure::incomplete("The provider returned an incomplete response.").into());
    }
    Ok(())
}
