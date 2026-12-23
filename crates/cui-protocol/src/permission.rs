//! Replies to `can_use_tool` (permissions, AskUserQuestion answers, plan approval).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

/// Wire shape: `{"behavior":"allow","updatedInput":{…},"updatedPermissions":[…]}` or
/// `{"behavior":"deny","message":"…","interrupt":true}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "behavior", rename_all = "lowercase")]
#[ts(export)]
pub enum PermissionDecision {
    Allow {
        #[serde(rename = "updatedInput")]
        #[ts(type = "unknown")]
        updated_input: Value,
        /// "Always allow": the CLI's own `permission_suggestions`, echoed back.
        #[serde(
            rename = "updatedPermissions",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        #[ts(type = "unknown[] | null", optional)]
        updated_permissions: Option<Vec<Value>>,
    },
    Deny {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        interrupt: Option<bool>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn allow_serializes_like_the_sdk() {
        let d = PermissionDecision::Allow {
            updated_input: json!({"a": 1}),
            updated_permissions: None,
        };
        assert_eq!(
            serde_json::to_value(&d).unwrap(),
            json!({"behavior": "allow", "updatedInput": {"a": 1}})
        );
    }

    #[test]
    fn deny_serializes_like_the_sdk() {
        let d = PermissionDecision::Deny {
            message: "no".into(),
            interrupt: None,
        };
        assert_eq!(
            serde_json::to_value(&d).unwrap(),
            json!({"behavior": "deny", "message": "no"})
        );
    }
}
