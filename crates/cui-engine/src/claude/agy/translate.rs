//! Translates Antigravity ACP notifications & permission requests into ExUI's
//! normalized session protocol (`assistant` tool_use, `user` tool_result,
//! `control_request` can_use_tool, and Codex-compatible `fileChange` records
//! for the Changes tab and Rewind checkpoints).

use super::diff::{line_stats, unified_diff, workspace_relative};
use crate::claude::continuity::{CommandSummary, FileChangeSummary, tail_chars};
use serde_json::{Value, json};
use std::path::Path;

pub fn map_mode_to_acp(exui_mode: &str) -> &'static str {
    match exui_mode {
        "acceptEdits" => "accept-edits",
        "plan" => "plan",
        "bypassPermissions" => "auto",
        // `dontAsk` uses ACP's default mode while ExUI auto-rejects permission prompts.
        _ => "default",
    }
}

/// Extracted file diff artifact from a completed `tool_call_update`.
#[derive(Clone, Debug)]
pub struct ExtractedEdit {
    pub path: String,
    pub rel_path: Option<String>,
    pub kind: &'static str, // "add" | "update" | "delete"
    pub old_text: Option<String>,
    pub new_text: Option<String>,
    pub patch: String,
    pub added: usize,
    pub removed: usize,
}

impl ExtractedEdit {
    /// Codex-compatible `fileChange` record stored under `team:edits:<session>:<turn>`
    /// so ExUI's Changes tab displays Antigravity edits identically on history reload.
    pub fn as_file_change_item(&self, call_id: &str) -> Value {
        let change = match self.kind {
            "add" => json!({
                "path": self.path,
                "kind": {"type": "add"},
                "content": self.new_text.as_deref().unwrap_or_default(),
                "diff": self.patch
            }),
            "delete" => json!({
                "path": self.path,
                "kind": {"type": "delete"},
                "content": self.old_text.as_deref().unwrap_or_default(),
                "diff": self.patch
            }),
            _ => json!({
                "path": self.path,
                "kind": {"type": "update"},
                "unified_diff": self.patch,
                "diff": self.patch
            }),
        };
        json!({
            "type": "fileChange",
            "id": call_id,
            "status": "completed",
            "changes": [change]
        })
    }

    pub fn as_ledger_summary(&self) -> FileChangeSummary {
        let kind = match self.kind {
            "add" => "add",
            "delete" => "delete",
            _ => "edit",
        };
        FileChangeSummary {
            path: self.rel_path.clone().unwrap_or_else(|| self.path.clone()),
            kind: kind.into(),
            detail: Some(format!("+{} -{}", self.added, self.removed)),
        }
    }
}

/// Normalizes an ACP tool name + rawInput into ExUI's `(tool_name, input)` pair
/// expected by `web/features/chat/tool-call.tsx` and `web/features/session/input-cards.tsx`.
pub fn normalize_tool(update: &Value, cwd: &Path) -> (String, Value) {
    let raw_name = update["name"].as_str().unwrap_or("Tool");
    let args = update
        .get("rawInput")
        .filter(|v| v.is_object())
        .or_else(|| update.get("args").filter(|v| v.is_object()))
        .cloned()
        .unwrap_or_else(|| json!({}));

    // Check if the completed update already carries structured ACP diff blocks.
    let diff_block = update["content"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| c["type"] == "diff");

    match raw_name {
        "run_command" | "execute_command" | "bash" | "shell" => {
            let cmd = args["CommandLine"]
                .as_str()
                .or_else(|| args["command"].as_str())
                .or_else(|| args["cmd"].as_str())
                .or_else(|| update["title"].as_str())
                .unwrap_or_default();
            let dir = args["Cwd"]
                .as_str()
                .or_else(|| args["cwd"].as_str())
                .map(str::to_owned)
                .unwrap_or_else(|| cwd.display().to_string());
            let mut inp = json!({"command": cmd, "cwd": dir});
            if let Some(summary) = args["toolSummary"].as_str() {
                inp["description"] = json!(summary);
            }
            ("Bash".into(), inp)
        }
        "read_file" | "view_file" | "view_file_outline" | "view_code_item" => {
            let path = extract_path(&args, update);
            ("Read".into(), json!({"file_path": path}))
        }
        "write_file" | "write_to_file" => {
            let path = diff_block
                .and_then(|d| d["path"].as_str())
                .map(str::to_owned)
                .unwrap_or_else(|| extract_path(&args, update));
            let old = diff_block.and_then(|d| d["oldText"].as_str());
            let new = diff_block
                .and_then(|d| d["newText"].as_str())
                .or_else(|| args["Content"].as_str())
                .or_else(|| args["CodeContent"].as_str())
                .or_else(|| args["content"].as_str())
                .unwrap_or_default();
            if let Some(old_text) = old.filter(|s| !s.is_empty()) {
                (
                    "Edit".into(),
                    json!({"file_path": path, "old_string": old_text, "new_string": new}),
                )
            } else {
                ("Write".into(), json!({"file_path": path, "content": new}))
            }
        }
        "edit_file" | "replace_file_content" | "multi_replace_file_content" | "patch_file" => {
            let path = diff_block
                .and_then(|d| d["path"].as_str())
                .map(str::to_owned)
                .unwrap_or_else(|| extract_path(&args, update));
            if let Some(d) = diff_block {
                let old_text = d["oldText"].as_str().unwrap_or_default();
                let new_text = d["newText"].as_str().unwrap_or_default();
                (
                    "Edit".into(),
                    json!({"file_path": path, "old_string": old_text, "new_string": new_text}),
                )
            } else if let Some(edits) = args["Edits"].as_array() {
                let mapped: Vec<Value> = edits
                    .iter()
                    .map(|e| {
                        json!({
                            "old_string": e["Target"].as_str().unwrap_or_default(),
                            "new_string": e["Replacement"].as_str().unwrap_or_default()
                        })
                    })
                    .collect();
                (
                    "MultiEdit".into(),
                    json!({"file_path": path, "edits": mapped}),
                )
            } else {
                let old_text = args["Target"]
                    .as_str()
                    .or_else(|| args["TargetContent"].as_str())
                    .or_else(|| args["old_string"].as_str())
                    .unwrap_or_default();
                let new_text = args["Replacement"]
                    .as_str()
                    .or_else(|| args["ReplacementContent"].as_str())
                    .or_else(|| args["new_string"].as_str())
                    .unwrap_or_default();
                (
                    "Edit".into(),
                    json!({"file_path": path, "old_string": old_text, "new_string": new_text}),
                )
            }
        }
        "grep_search" | "grep" => {
            let pattern = args["Query"]
                .as_str()
                .or_else(|| args["pattern"].as_str())
                .unwrap_or_default();
            let path = args["SearchPath"]
                .as_str()
                .or_else(|| args["path"].as_str());
            ("Grep".into(), json!({"pattern": pattern, "path": path}))
        }
        "find_by_name" | "list_dir" | "glob" => {
            let pattern = args["Pattern"]
                .as_str()
                .or_else(|| args["pattern"].as_str())
                .unwrap_or("*");
            let path = args["SearchDirectory"]
                .as_str()
                .or_else(|| args["DirectoryPath"].as_str())
                .or_else(|| args["path"].as_str());
            ("Glob".into(), json!({"pattern": pattern, "path": path}))
        }
        "search_web" | "web_search" => {
            let query = args["query"]
                .as_str()
                .or_else(|| args["Query"].as_str())
                .unwrap_or_default();
            ("WebSearch".into(), json!({"query": query}))
        }
        "read_url_content" | "web_fetch" => {
            let url = args["Url"]
                .as_str()
                .or_else(|| args["url"].as_str())
                .unwrap_or_default();
            ("WebFetch".into(), json!({"url": url}))
        }
        "update_steps" | "todo_write" => {
            let todos: Vec<Value> = args["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| {
                    json!({
                        "content": s["title"].as_str().unwrap_or_default(),
                        "status": s["status"].as_str().unwrap_or("pending")
                    })
                })
                .collect();
            ("TodoWrite".into(), json!({"todos": todos}))
        }
        "invoke_subagent" => (
            "Agent".into(),
            json!({
                "description": args["Role"].as_str().unwrap_or("Subagent"),
                "subagent_type": args["TypeName"].as_str().unwrap_or("agent"),
                "prompt": args["Prompt"].as_str().unwrap_or_default()
            }),
        ),
        other => (other.to_owned(), args),
    }
}

fn extract_path(args: &Value, update: &Value) -> String {
    args["Path"]
        .as_str()
        .or_else(|| args["TargetFile"].as_str())
        .or_else(|| args["AbsolutePath"].as_str())
        .or_else(|| args["file_path"].as_str())
        .or_else(|| args["path"].as_str())
        .or_else(|| update["locations"][0]["path"].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// Extracts all structured file edits (`content: [{type: "diff", ...}]`) from a completed ACP tool call.
pub fn extract_edits(update: &Value, cwd: &Path) -> Vec<ExtractedEdit> {
    let mut out = Vec::new();
    let Some(items) = update["content"].as_array() else {
        return out;
    };
    for block in items {
        if block["type"] != "diff" {
            continue;
        }
        let Some(path) = block["path"].as_str().filter(|p| !p.is_empty()) else {
            continue;
        };
        let old_text = block["oldText"].as_str().map(str::to_owned);
        let new_text = block["newText"].as_str().map(str::to_owned);
        let kind = match (&old_text, &new_text) {
            (None, Some(_)) => "add",
            (Some(old), Some(_)) if old.is_empty() && update["name"] == "write_file" => "add",
            (Some(_), None) => "delete",
            _ => "update",
        };
        let rel_path = workspace_relative(cwd, path);
        let patch = if let Some(rel) = &rel_path {
            let old_opt = if kind == "add" {
                None
            } else {
                old_text.as_deref()
            };
            let new_opt = if kind == "delete" {
                None
            } else {
                new_text.as_deref()
            };
            unified_diff(rel, old_opt, new_opt)
        } else {
            String::new()
        };
        let (added, removed) = if !patch.is_empty() {
            line_stats(&patch)
        } else {
            (
                new_text.as_deref().map_or(0, |s| s.lines().count()),
                old_text.as_deref().map_or(0, |s| s.lines().count()),
            )
        };
        out.push(ExtractedEdit {
            path: path.to_owned(),
            rel_path,
            kind,
            old_text,
            new_text,
            patch,
            added,
            removed,
        });
    }
    out
}

/// Extracts text output + error flag from a completed or failed ACP `tool_call_update`.
pub fn extract_tool_output(update: &Value) -> (String, bool) {
    let status = update["status"].as_str().unwrap_or_default();
    let exit_code = update
        .pointer("/rawOutput/exit_code")
        .or_else(|| update.pointer("/rawOutput/exitCode"))
        .and_then(Value::as_i64);
    let is_error = matches!(status, "failed" | "cancelled" | "canceled" | "denied")
        || exit_code.is_some_and(|c| c != 0);

    let mut parts = Vec::new();
    if let Some(items) = update["content"].as_array() {
        for item in items {
            match item["type"].as_str().unwrap_or_default() {
                "content" => {
                    if let Some(text) = item.pointer("/content/text").and_then(Value::as_str)
                        && !text.is_empty()
                    {
                        parts.push(text.to_owned());
                    }
                }
                "text" => {
                    if let Some(text) = item["text"].as_str()
                        && !text.is_empty()
                    {
                        parts.push(text.to_owned());
                    }
                }
                "diff" => {
                    if let Some(path) = item["path"].as_str() {
                        parts.push(format!("Updated {path}"));
                    }
                }
                _ => {}
            }
        }
    }
    if parts.is_empty() {
        if let Some(s) = update["rawOutput"].as_str() {
            parts.push(s.to_owned());
        } else if let Some(s) = update.pointer("/rawOutput/output").and_then(Value::as_str) {
            parts.push(s.to_owned());
        } else if let Some(s) = update.pointer("/rawOutput/error").and_then(Value::as_str) {
            parts.push(s.to_owned());
        } else if is_error {
            parts.push(format!("Tool {status}"));
        }
    }
    (parts.join("\n"), is_error)
}

/// Extracts a `CommandSummary` for the continuity ledger if this completed update ran a command.
pub fn extract_command_summary(update: &Value) -> Option<CommandSummary> {
    let name = update["name"].as_str().unwrap_or_default();
    let kind = update["kind"].as_str().unwrap_or_default();
    if kind != "execute" && !matches!(name, "run_command" | "execute_command" | "bash" | "shell") {
        return None;
    }
    let args = update.get("rawInput").or_else(|| update.get("args"))?;
    let cmd = args["CommandLine"]
        .as_str()
        .or_else(|| args["command"].as_str())
        .or_else(|| args["cmd"].as_str())
        .or_else(|| update["title"].as_str())?
        .to_owned();
    let exit_code = update
        .pointer("/rawOutput/exit_code")
        .or_else(|| update.pointer("/rawOutput/exitCode"))
        .and_then(Value::as_i64);
    let (output, _) = extract_tool_output(update);
    let output_tail = (!output.trim().is_empty()).then(|| tail_chars(&output, 400));
    Some(CommandSummary {
        command: cmd,
        exit_code,
        output_tail,
    })
}

/// Builds an ExUI `assistant` (`tool_use`) message frame for an ACP tool call.
pub fn tool_use_frame(
    call_id: &str,
    turn_id: &str,
    model: &str,
    name: &str,
    input: Value,
) -> Value {
    json!({
        "type": "assistant",
        "uuid": call_id,
        "turnId": turn_id,
        "message": {
            "role": "assistant",
            "id": call_id,
            "model": model,
            "content": [{
                "type": "tool_use",
                "id": call_id,
                "name": name,
                "input": input
            }]
        }
    })
}

/// Builds an ExUI `user` (`tool_result`) message frame for a completed ACP tool call.
pub fn tool_result_frame(call_id: &str, turn_id: &str, output: &str, is_error: bool) -> Value {
    let uuid = format!("{call_id}-result");
    json!({
        "type": "user",
        "uuid": uuid,
        "turnId": turn_id,
        "message": {
            "role": "user",
            "id": uuid,
            "content": [{
                "type": "tool_result",
                "tool_use_id": call_id,
                "content": output,
                "is_error": is_error
            }]
        }
    })
}

/// Translates an ACP `session/request_permission` request into an ExUI `control_request`
/// (`can_use_tool`) UI frame plus option mapping metadata.
#[derive(Clone, Debug)]
pub struct PendingPermission {
    pub rpc_id: Value,
    pub allow_once: Option<String>,
    pub allow_always: Option<String>,
    pub reject_once: Option<String>,
}

pub fn translate_permission(
    rpc_id: Value,
    params: &Value,
    cwd: &Path,
) -> (String, PendingPermission, Value) {
    let key = format!("agy:{rpc_id}");
    let tool_call = &params["toolCall"];
    let (tool_name, input) = normalize_tool(tool_call, cwd);
    let call_id = tool_call["toolCallId"].as_str().unwrap_or_default();
    let description = tool_call["rawInput"]["toolSummary"]
        .as_str()
        .or_else(|| tool_call["title"].as_str())
        .map(str::to_owned);

    let mut allow_once = None;
    let mut allow_always = None;
    let mut reject_once = None;
    let mut suggestions = Vec::new();

    if let Some(opts) = params["options"].as_array() {
        for opt in opts {
            let Some(opt_id) = opt["optionId"].as_str() else {
                continue;
            };
            let kind = opt["kind"].as_str().unwrap_or_default();
            match kind {
                "allow_once" => allow_once = Some(opt_id.to_owned()),
                "allow_always" => {
                    allow_always = Some(opt_id.to_owned());
                    let rule = input["command"]
                        .as_str()
                        .or_else(|| input["file_path"].as_str())
                        .unwrap_or_default();
                    suggestions.push(json!({
                        "type": "addRules",
                        "destination": "session",
                        "rules": [{"toolName": tool_name, "ruleContent": rule}]
                    }));
                }
                "reject_once" | "reject_always" => {
                    reject_once.get_or_insert_with(|| opt_id.to_owned());
                }
                _ => {
                    if opt_id.contains("allow") && allow_once.is_none() {
                        allow_once = Some(opt_id.to_owned());
                    } else if opt_id.contains("deny") || opt_id.contains("reject") {
                        reject_once.get_or_insert_with(|| opt_id.to_owned());
                    }
                }
            }
        }
    }

    let pending = PendingPermission {
        rpc_id,
        allow_once,
        allow_always,
        reject_once,
    };
    let frame = json!({
        "type": "control_request",
        "request_id": key,
        "request": {
            "subtype": "can_use_tool",
            "tool_name": tool_name,
            "input": input,
            "tool_use_id": call_id,
            "description": description,
            "permission_suggestions": suggestions
        }
    });
    (key, pending, frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_run_command_and_edit_file_accurately() {
        let dir = tempfile::tempdir().unwrap();
        let run_update = json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "c1",
            "name": "run_command",
            "kind": "execute",
            "status": "completed",
            "rawInput": {"CommandLine": "cargo test", "toolSummary": "Run tests"},
            "rawOutput": {"output": "ok\n", "exit_code": 0},
            "content": [{"type": "content", "content": {"type": "text", "text": "ok\n"}}]
        });
        let (name, input) = normalize_tool(&run_update, dir.path());
        assert_eq!(name, "Bash");
        assert_eq!(input["command"], "cargo test");
        let cmd = extract_command_summary(&run_update).unwrap();
        assert_eq!(cmd.exit_code, Some(0));
        assert_eq!(cmd.output_tail.as_deref(), Some("ok"));

        let file = dir.path().join("hello.txt");
        let edit_update = json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "c2",
            "name": "edit_file",
            "kind": "edit",
            "status": "completed",
            "rawInput": {"Path": file.display().to_string(), "Target": "hi\n", "Replacement": "hello\n"},
            "content": [{"type": "diff", "path": file.display().to_string(), "oldText": "hi\n", "newText": "hello\n"}]
        });
        let (ename, einput) = normalize_tool(&edit_update, dir.path());
        assert_eq!(ename, "Edit");
        assert_eq!(einput["old_string"], "hi\n");
        assert_eq!(einput["new_string"], "hello\n");
        let edits = extract_edits(&edit_update, dir.path());
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].rel_path.as_deref(), Some("hello.txt"));
        assert!(edits[0].patch.contains("-hi\n+hello\n"));
    }

    #[test]
    fn translates_permission_request_with_options() {
        let dir = tempfile::tempdir().unwrap();
        let params = json!({
            "toolCall": {
                "toolCallId": "call_1",
                "name": "run_command",
                "kind": "execute",
                "title": "echo hi",
                "rawInput": {"CommandLine": "echo hi", "toolSummary": "Print hi"}
            },
            "options": [
                {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                {"optionId": "always", "name": "Always", "kind": "allow_always"},
                {"optionId": "deny", "name": "Deny", "kind": "reject_once"}
            ]
        });
        let (key, pending, frame) = translate_permission(json!("1"), &params, dir.path());
        assert_eq!(key, "agy:\"1\"");
        assert_eq!(pending.allow_once.as_deref(), Some("allow"));
        assert_eq!(pending.allow_always.as_deref(), Some("always"));
        assert_eq!(pending.reject_once.as_deref(), Some("deny"));
        assert_eq!(frame["request"]["tool_name"], "Bash");
        assert_eq!(frame["request"]["input"]["command"], "echo hi");
        assert_eq!(
            frame["request"]["permission_suggestions"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }
}
