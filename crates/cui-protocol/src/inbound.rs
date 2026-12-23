//! CLI → host messages (stdout).

use serde::Deserialize;
use serde_json::Value;

/// One stdout line: the raw JSON plus its classification.
#[derive(Debug, Clone)]
pub struct CliLine {
    pub raw: Value,
    pub kind: CliKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CliKind {
    /// The CLI asks the host something (`can_use_tool`, `elicitation`, …).
    ControlRequest {
        request_id: String,
        subtype: String,
        request: Value,
    },
    /// Reply to a host request, or the CLI echoing the host's own reply (ignore unknown ids).
    ControlResponse {
        request_id: String,
        result: Result<Value, String>,
    },
    /// The CLI withdraws a pending request (e.g. a permission prompt that is no longer needed).
    ControlCancel {
        request_id: String,
    },
    /// `system/init`: sent at the start of every turn; merge, never reset.
    SystemInit(Box<SystemInit>),
    /// `system/status`: `status` is "requesting" | "compacting" | null; may carry a mode change.
    Status {
        status: Option<String>,
        permission_mode: Option<String>,
    },
    /// `system/session_state_changed`: idle | running | requires_action.
    SessionState {
        state: String,
    },
    /// `system/session_title_changed`.
    TitleChanged {
        title: String,
    },
    /// Lifecycle of one host user message: queued | started | completed | cancelled.
    CommandLifecycle {
        command_uuid: String,
        state: String,
    },
    /// Partial Anthropic SSE event (only with `--include-partial-messages`).
    StreamEvent {
        event_type: String,
        parent_tool_use_id: Option<String>,
    },
    Assistant,
    /// A user message: replay of a host prompt (`is_replay`) or tool results.
    User {
        is_replay: bool,
    },
    Result(Box<ResultInfo>),
    KeepAlive,
    /// Anything else (rate_limit_event, other system subtypes, future types): forwarded as-is.
    Other,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct SystemInit {
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default, rename = "permissionMode")]
    pub permission_mode: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub claude_code_version: Option<String>,
    #[serde(default)]
    pub slash_commands: Vec<String>,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct ResultInfo {
    #[serde(default)]
    pub subtype: String,
    #[serde(default)]
    pub is_error: bool,
    #[serde(default)]
    pub total_cost_usd: Option<f64>,
    #[serde(default)]
    pub num_turns: Option<u64>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub terminal_reason: Option<String>,
    #[serde(default)]
    pub result: Option<String>,
}

/// Top-level message types this version understands (some pass straight through to the UI).
const KNOWN_TYPES: &[&str] = &[
    "control_request",
    "control_response",
    "control_cancel_request",
    "system",
    "command_lifecycle",
    "stream_event",
    "assistant",
    "user",
    "result",
    "keep_alive",
    "rate_limit_event",
];

/// Names a stdout message this version of ExUI doesn't understand: a top-level type it has
/// never seen, or an `init` / `result` whose shape changed so it can't be read. None otherwise.
/// A newer driver that sends these may show things the chat leaves out.
pub fn unrecognized(raw: &Value, kind: &CliKind) -> Option<String> {
    let ty = str_field(raw, "type").unwrap_or("(no type)");
    if !KNOWN_TYPES.contains(&ty) {
        return Some(ty.to_owned());
    }
    if *kind == CliKind::Other {
        if ty == "result" {
            return Some("result (unreadable)".into());
        }
        if ty == "system" && str_field(raw, "subtype") == Some("init") {
            return Some("system/init (unreadable)".into());
        }
    }
    None
}

fn str_field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// Parses and classifies one stdout line.
pub fn parse_line(line: &str) -> Result<CliLine, serde_json::Error> {
    let raw: Value = serde_json::from_str(line)?;
    let kind = classify(&raw);
    Ok(CliLine { raw, kind })
}

pub fn classify(raw: &Value) -> CliKind {
    let ty = str_field(raw, "type").unwrap_or_default();
    match ty {
        "control_request" => {
            let request = raw.get("request").cloned().unwrap_or(Value::Null);
            CliKind::ControlRequest {
                request_id: str_field(raw, "request_id").unwrap_or_default().to_owned(),
                subtype: str_field(&request, "subtype")
                    .unwrap_or_default()
                    .to_owned(),
                request,
            }
        }
        "control_response" => {
            let resp = raw.get("response").cloned().unwrap_or(Value::Null);
            let request_id = str_field(&resp, "request_id")
                .unwrap_or_default()
                .to_owned();
            let result = if str_field(&resp, "subtype") == Some("error") {
                Err(str_field(&resp, "error")
                    .unwrap_or("unknown error")
                    .to_owned())
            } else {
                Ok(resp.get("response").cloned().unwrap_or(Value::Null))
            };
            CliKind::ControlResponse { request_id, result }
        }
        "control_cancel_request" => CliKind::ControlCancel {
            request_id: str_field(raw, "request_id").unwrap_or_default().to_owned(),
        },
        "system" => match str_field(raw, "subtype").unwrap_or_default() {
            "init" => match SystemInit::deserialize(raw) {
                Ok(init) => CliKind::SystemInit(Box::new(init)),
                Err(_) => CliKind::Other,
            },
            "status" => CliKind::Status {
                status: str_field(raw, "status").map(str::to_owned),
                permission_mode: str_field(raw, "permissionMode").map(str::to_owned),
            },
            "session_state_changed" => CliKind::SessionState {
                state: str_field(raw, "state").unwrap_or_default().to_owned(),
            },
            "session_title_changed" => CliKind::TitleChanged {
                title: str_field(raw, "title").unwrap_or_default().to_owned(),
            },
            _ => CliKind::Other,
        },
        "command_lifecycle" => CliKind::CommandLifecycle {
            command_uuid: str_field(raw, "command_uuid")
                .unwrap_or_default()
                .to_owned(),
            state: str_field(raw, "state").unwrap_or_default().to_owned(),
        },
        "stream_event" => CliKind::StreamEvent {
            event_type: raw
                .get("event")
                .and_then(|e| str_field(e, "type"))
                .unwrap_or_default()
                .to_owned(),
            parent_tool_use_id: str_field(raw, "parent_tool_use_id").map(str::to_owned),
        },
        "assistant" => CliKind::Assistant,
        "user" => CliKind::User {
            is_replay: raw
                .get("isReplay")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        },
        "result" => match ResultInfo::deserialize(raw) {
            Ok(info) => CliKind::Result(Box::new(info)),
            Err(_) => CliKind::Other,
        },
        "keep_alive" => CliKind::KeepAlive,
        _ => CliKind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixtures_dir() -> PathBuf {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/protocol");
        std::fs::read_dir(&root)
            .expect("fixtures/protocol exists")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .max()
            .expect("at least one fixture version")
    }

    /// Every recorded stdout line parses, and the kinds the driver depends on all occur.
    #[test]
    fn all_fixture_lines_parse_and_classify() {
        let mut seen = std::collections::BTreeSet::new();
        for entry in std::fs::read_dir(fixtures_dir()).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            for line in std::fs::read_to_string(&path).unwrap().lines() {
                let rec: Value = serde_json::from_str(line).unwrap();
                if rec["dir"] != "out" {
                    continue;
                }
                let kind = classify(&rec["payload"]);
                assert_eq!(
                    unrecognized(&rec["payload"], &kind),
                    None,
                    "recorded traffic must all be understood: {line} in {path:?}"
                );
                let label = match &kind {
                    CliKind::ControlRequest { subtype, .. } => format!("control_request/{subtype}"),
                    CliKind::ControlResponse { .. } => "control_response".into(),
                    CliKind::SystemInit(init) => {
                        assert!(
                            !init.session_id.is_empty(),
                            "init without session id in {path:?}"
                        );
                        "init".into()
                    }
                    CliKind::Status { .. } => "status".into(),
                    CliKind::CommandLifecycle { state, .. } => format!("lifecycle/{state}"),
                    CliKind::StreamEvent { .. } => "stream_event".into(),
                    CliKind::Assistant => "assistant".into(),
                    CliKind::User { is_replay } => format!("user/replay={is_replay}"),
                    CliKind::Result(r) => format!("result/{}", r.subtype),
                    CliKind::TitleChanged { .. } => "title".into(),
                    other => format!("{other:?}").chars().take(20).collect(),
                };
                seen.insert(label);
            }
        }
        for required in [
            "control_request/can_use_tool",
            "control_response",
            "init",
            "status",
            "lifecycle/queued",
            "lifecycle/started",
            "lifecycle/completed",
            "lifecycle/cancelled",
            "stream_event",
            "assistant",
            "user/replay=true",
            "user/replay=false",
            "result/success",
            "result/error_during_execution",
            "title",
        ] {
            assert!(
                seen.contains(required),
                "fixtures never produced {required}; saw {seen:?}"
            );
        }
    }

    #[test]
    fn classifies_control_error_reply() {
        let kind = classify(&serde_json::json!({
            "type": "control_response",
            "response": {"subtype": "error", "request_id": "req_3", "error": "File rewinding is not enabled."}
        }));
        assert_eq!(
            kind,
            CliKind::ControlResponse {
                request_id: "req_3".into(),
                result: Err("File rewinding is not enabled.".into())
            }
        );
    }

    #[test]
    fn unknown_and_unreadable_messages_are_named() {
        let named = |v: Value| unrecognized(&v, &classify(&v));
        assert_eq!(
            named(serde_json::json!({"type": "brand_new_thing"})),
            Some("brand_new_thing".into())
        );
        assert_eq!(
            named(serde_json::json!({"type": "result", "is_error": "no"})),
            Some("result (unreadable)".into())
        );
        assert_eq!(
            named(serde_json::json!({"type": "system", "subtype": "init", "session_id": 7})),
            Some("system/init (unreadable)".into())
        );
        // Known types, and system subtypes the UI shows or ignores, are fine.
        assert_eq!(
            named(serde_json::json!({"type": "system", "subtype": "compact_boundary"})),
            None
        );
        assert_eq!(named(serde_json::json!({"type": "rate_limit_event"})), None);
    }

    #[test]
    fn unknown_types_are_other() {
        assert_eq!(
            classify(&serde_json::json!({"type": "brand_new_thing"})),
            CliKind::Other
        );
        assert_eq!(
            classify(&serde_json::json!({"no_type": true})),
            CliKind::Other
        );
    }
}
