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
        .find(|c| c["type"] == "diff" && c["oldText"] != c["newText"] && c["path"].is_string());
    if let Some(diff) = diff_block
        && (update["kind"] == "edit" || raw_name == "Tool")
    {
        let path = &diff["path"];
        let new = diff["newText"].as_str().unwrap_or_default();
        return if let Some(before) = diff["oldText"].as_str() {
            (
                "Edit".into(),
                json!({"file_path":path,"old_string":before,"new_string":new}),
            )
        } else {
            ("Write".into(), json!({"file_path":path,"content":new}))
        };
    }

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
            if let Some(old_text) = old {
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
    if conflicting_diffs(update) {
        return out;
    }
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
        if old_text == new_text {
            continue;
        }
        let kind = match (&old_text, &new_text) {
            (None, Some(_)) => "add",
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
    let is_error = matches!(
        status,
        "failed" | "cancelled" | "canceled" | "denied" | "declined"
    ) || exit_code.is_some_and(|c| c != 0);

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
    if !crate::history::codex::command_ran(&update["status"], exit_code) {
        return None;
    }
    let (output, _) = extract_tool_output(update);
    let output_tail = (!output.trim().is_empty()).then(|| tail_chars(&output, 400));
    Some(CommandSummary {
        command: cmd,
        exit_code,
        output_tail,
    })
}

/// ACP call IDs are scoped to a prompt. Lengths keep IDs containing separators
/// or "-result" distinct from each other and the generated result records.
pub(crate) fn tool_id(turn_id: &str, call_id: &str) -> String {
    format!(
        "agy-tool:{}:{turn_id}:{}:{call_id}",
        turn_id.len(),
        call_id.len()
    )
}

/// Preserve the original file through both cumulative and chained snapshots.
/// An omitted oldText can be refined by a later before-image. Explicit null
/// denotes a creation and conflicts with an unrelated original file.
fn merge_diff(old: &mut Value, patch: &Value) -> bool {
    let same_output = old.get("newText") == patch.get("newText");
    if let Some(before) = patch.get("oldText") {
        let chained = old.get("newText") == Some(before);
        if old.get("oldText").is_none() && !chained {
            old["oldText"] = before.clone();
        } else if !chained
            && old.get("oldText") != Some(before)
            && !(same_output && old.get("exuiLastBefore") == Some(before))
        {
            return false;
        }
        if !same_output || !chained {
            old["exuiLastBefore"] = before.clone();
        }
    }
    if let Some(after) = patch.get("newText") {
        old["newText"] = after.clone();
    }
    true
}

pub(super) fn conflicting_diffs(update: &Value) -> bool {
    update["exuiConflict"] == true
        || update["content"].as_array().is_some_and(|blocks| {
            blocks.iter().any(|block| {
                block["type"] == "diff"
                    && (block["path"].as_str().is_none_or(str::is_empty)
                        || !matches!(block.get("newText"), Some(Value::Null | Value::String(_)))
                        || !matches!(
                            block.get("oldText"),
                            None | Some(Value::Null | Value::String(_))
                        ))
            })
        })
}

/// ACP notifications are sparse patches. A terminal status or a separate
/// output chunk must not discard an earlier input or structured diff.
pub(super) fn apply_tool_update(current: &mut Value, patch: &Value) {
    let Some(fields) = patch.as_object() else {
        return;
    };
    for (key, value) in fields {
        if value.is_null() || key == "exuiConflict" {
            continue;
        }
        if key == "content"
            && let Some(blocks) = value.as_array()
        {
            let mut merged = current[key]
                .take()
                .as_array_mut()
                .map(std::mem::take)
                .unwrap_or_default();
            for block in blocks {
                if block["type"] == "diff" {
                    if let Some(old) = merged
                        .iter_mut()
                        .find(|old| old["type"] == "diff" && old["path"] == block["path"])
                    {
                        if !merge_diff(old, block) {
                            current["exuiConflict"] = json!(true);
                        }
                        continue;
                    }
                    let mut first = block.clone();
                    if let Some(fields) = first.as_object_mut() {
                        fields.remove("exuiLastBefore");
                    }
                    merged.push(first);
                    continue;
                } else if merged.last() == Some(block) {
                    continue;
                }
                merged.push(block.clone());
            }
            current[key] = Value::Array(merged);
        } else if let (Some(original), Some(next)) =
            (current[key].as_object_mut(), value.as_object())
        {
            original.extend(next.clone());
        } else {
            current[key] = value.clone();
        }
    }
}

/// Builds an ExUI `assistant` (`tool_use`) message frame for an ACP tool call.
pub fn tool_use_frame(
    call_id: &str,
    turn_id: &str,
    model: &str,
    name: &str,
    input: Value,
) -> Value {
    let raw_id = call_id;
    let call_id = tool_id(turn_id, call_id);
    json!({
        "type": "assistant",
        "agyCallId": raw_id,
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
    let raw_id = call_id;
    let call_id = tool_id(turn_id, call_id);
    let uuid = format!("{call_id}-result");
    json!({
        "type": "user",
        "agyCallId": raw_id,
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
    let call_id = tool_call["toolCallId"].as_str().unwrap_or_default();
    let edits = extract_edits(tool_call, cwd);
    let (tool_name, input) = if edits.len() > 1 {
        let changes: Vec<_> = edits
            .iter()
            .map(|e| e.as_file_change_item(call_id)["changes"][0].take())
            .collect();
        ("Edit".into(), json!({"changes":changes}))
    } else {
        normalize_tool(tool_call, cwd)
    };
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
                    if suggestions.is_empty() {
                        suggestions.push(json!({"type": "agyAlways"}));
                    }
                }
                "reject_once" => reject_once = Some(opt_id.to_owned()),
                _ => {}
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
            "allow_once": pending.allow_once.is_some(),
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
        for status in ["cancelled", "denied", "declined", "failed"] {
            let mut skipped = run_update.clone();
            skipped["status"] = json!(status);
            skipped["rawOutput"] = Value::Null;
            assert!(extract_command_summary(&skipped).is_none());
        }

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

    #[tokio::test]
    async fn a_late_before_image_rewinds_an_existing_file_instead_of_deleting_it() {
        use crate::claude::rewind;
        use crate::store::Db;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sample");
        let db = Db::open_app(&dir.path().join("test.db")).unwrap();
        let original = b"original\r\nlast line";
        std::fs::write(&file, original).unwrap();
        let mut update = json!({"kind":"edit"});
        apply_tool_update(
            &mut update,
            &json!({"content":[
                {"type":"diff","path":"sample","newText":"new\n"}
            ]}),
        );
        std::fs::write(&file, "new\n").unwrap();
        apply_tool_update(
            &mut update,
            &json!({"status":"completed","content":[
                {"type":"diff","path":"sample","oldText":"original\r\nlast line","newText":"new\n"}
            ]}),
        );
        let edits = extract_edits(&update, dir.path());
        assert_eq!(edits.len(), 1);
        rewind::record(&db, "s", "turn", Some(edits[0].patch.clone()))
            .await
            .unwrap();
        let preview = rewind::apply(&db, "s", dir.path(), "turn", true, "")
            .await
            .unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"new\n");
        rewind::apply(
            &db,
            "s",
            dir.path(),
            "turn",
            false,
            preview["previewToken"].as_str().unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), original);
        assert_eq!(edits[0].kind, "update");
    }

    #[test]
    fn same_result_cannot_hide_a_conflicting_before_image() {
        for before in [json!("first"), Value::Null] {
            let mut update = json!({});
            for old in [before, json!("different")] {
                apply_tool_update(
                    &mut update,
                    &json!({"content":[{"type":"diff","path":"sample","oldText":old,"newText":"same"}]}),
                );
            }
            assert_eq!(update["exuiConflict"], true);
            assert!(extract_edits(&update, Path::new("/tmp")).is_empty());
        }
    }

    #[test]
    fn unnamed_edits_and_leading_noops_use_the_first_effective_diff() {
        let dir = tempfile::tempdir().unwrap();
        for name in [Value::Null, json!("edit_file")] {
            let mut update = json!({"name":name,"kind":"edit"});
            apply_tool_update(
                &mut update,
                &json!({"content":[
                    {"type":"diff","path":"unchanged","oldText":"a","newText":"a"},
                    {"type":"diff","path":"changed","oldText":"a","newText":"b"}
                ]}),
            );
            apply_tool_update(&mut update, &json!({"status":"completed"}));
            let (tool, input) = normalize_tool(&update, dir.path());
            assert_eq!(tool, "Edit");
            assert_eq!(input["file_path"], "changed");
            assert_eq!(input["old_string"], "a");
            assert_eq!(input["new_string"], "b");
            assert_eq!(extract_edits(&update, dir.path()).len(), 1);
        }
    }

    #[test]
    fn sparse_diffs_preserve_original_content_and_empty_files() {
        let dir = tempfile::tempdir().unwrap();
        let patch = |old: &str, new: &str| json!({"content":[{"type":"diff","path":"sample","oldText":old,"newText":new}]});
        let mut update = json!({"name":"write_file"});
        for part in [
            patch("", "B"),
            patch("B", "C"),
            patch("B", "C"),
            patch("", "D"),
            json!({"status":"completed"}),
        ] {
            apply_tool_update(&mut update, &part);
        }
        let edits = extract_edits(&update, dir.path());
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].kind, "update");
        assert_eq!(edits[0].old_text.as_deref(), Some(""));
        assert_eq!(edits[0].new_text.as_deref(), Some("D"));
        assert!(!edits[0].patch.contains("/dev/null"));
        assert!(update["exuiConflict"].is_null());
        apply_tool_update(&mut update, &patch("unrelated", "E"));
        assert_eq!(update["exuiConflict"], true);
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
