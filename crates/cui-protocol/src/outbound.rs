//! Host → CLI messages (stdin). Every function returns one NDJSON line without the newline.

use serde_json::{Value, json};

/// Priority of a user message sent while a turn is running.
/// `Now` steers the running turn; `Next` queues it (the CLI reports `command_lifecycle`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Now,
    Next,
    Later,
}

impl Priority {
    pub fn as_str(self) -> &'static str {
        match self {
            Priority::Now => "now",
            Priority::Next => "next",
            Priority::Later => "later",
        }
    }
}

/// A user message. `uuid` is chosen by the host; the CLI uses it in replays, lifecycle events
/// and the transcript, so the UI can correlate everything with what it sent.
pub fn user_message(uuid: &str, content: Value, priority: Option<Priority>) -> String {
    let mut msg = json!({
        "type": "user",
        "message": {"role": "user", "content": content},
        "parent_tool_use_id": null,
        "uuid": uuid,
    });
    if let Some(p) = priority {
        msg["priority"] = Value::from(p.as_str());
    }
    msg.to_string()
}

/// A host-originated control request. `body` fields are merged next to `subtype`.
pub fn control_request(request_id: &str, subtype: &str, body: Value) -> String {
    let mut request = match body {
        Value::Object(map) => Value::Object(map),
        Value::Null => json!({}),
        other => json!({ "value": other }),
    };
    request["subtype"] = Value::from(subtype);
    json!({"type": "control_request", "request_id": request_id, "request": request}).to_string()
}

pub fn control_success(request_id: &str, response: Value) -> String {
    json!({
        "type": "control_response",
        "response": {"subtype": "success", "request_id": request_id, "response": response}
    })
    .to_string()
}

pub fn control_error(request_id: &str, error: &str) -> String {
    json!({
        "type": "control_response",
        "response": {"subtype": "error", "request_id": request_id, "error": error}
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_message_shape_matches_fixture() {
        let line = user_message("u-1", Value::from("hi"), Some(Priority::Next));
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["type"], "user");
        assert_eq!(v["message"]["role"], "user");
        assert_eq!(v["message"]["content"], "hi");
        assert_eq!(v["uuid"], "u-1");
        assert_eq!(v["priority"], "next");
        assert!(v["parent_tool_use_id"].is_null());
    }

    #[test]
    fn control_request_merges_body() {
        let line = control_request(
            "cui_1",
            "rewind_files",
            json!({"user_message_id": "m", "dry_run": true}),
        );
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["request"]["subtype"], "rewind_files");
        assert_eq!(v["request"]["dry_run"], true);
        assert_eq!(v["request_id"], "cui_1");
    }
}
