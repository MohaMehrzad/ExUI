//! A conversation as Markdown: what you asked, what Codex answered, and one line per tool call
//! (tool output is left out). The records are a transcript page (`transcript::load_page`).

use serde_json::Value;

/// What the export's header says about the session.
pub struct ExportInfo<'a> {
    pub title: &'a str,
    pub session_id: &'a str,
    pub cwd: Option<&'a str>,
    pub created_at: Option<&'a str>,
    pub model: Option<&'a str>,
}

pub fn to_markdown(info: &ExportInfo<'_>, records: &[Value]) -> String {
    let mut out = format!("# {}\n\n", one_line(info.title));
    if let Some(cwd) = info.cwd {
        out.push_str(&format!("- Folder: `{cwd}`\n"));
    }
    if let Some(at) = info.created_at {
        out.push_str(&format!("- Started: {at}\n"));
    }
    if let Some(model) = info.model {
        out.push_str(&format!("- Model: {model}\n"));
    }
    out.push_str(&format!("- Session: `{}`\n", info.session_id));

    // The CLI writes one assistant turn as several records: one "Codex" heading per turn.
    let mut speaker: Option<&str> = None;
    for r in records {
        let ty = r.get("type").and_then(Value::as_str).unwrap_or_default();
        match ty {
            "user" => {
                if r.get("isMeta").and_then(Value::as_bool) == Some(true)
                    || r.get("isCompactSummary").and_then(Value::as_bool) == Some(true)
                {
                    continue;
                }
                let legacy = r.get("turnId").is_none() && r["entrypoint"] != "antigravity";
                let Some(text) = user_text(r.pointer("/message/content"), legacy) else {
                    continue;
                };
                out.push_str("\n## You\n\n");
                out.push_str(text.trim());
                out.push('\n');
                speaker = Some("user");
            }
            "assistant" => {
                let Some(blocks) = r.pointer("/message/content").and_then(Value::as_array) else {
                    continue;
                };
                if r.pointer("/message/model").and_then(Value::as_str) == Some("<synthetic>") {
                    continue;
                }
                let mut body = String::new();
                for b in blocks {
                    match b.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            let t = b
                                .get("text")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .trim();
                            if !t.is_empty() {
                                body.push_str(&format!("\n{t}\n"));
                            }
                        }
                        Some("tool_use") => body.push_str(&format!("\n- {}\n", tool_line(b))),
                        _ => {}
                    }
                }
                if body.is_empty() {
                    continue;
                }
                if speaker != Some("assistant") {
                    out.push_str("\n## Codex\n");
                    speaker = Some("assistant");
                }
                out.push_str(&body);
                if let Some(team) = r.get("team")
                    && let Some(lead) = team["options"]["lead"].as_str()
                {
                    let name = if lead == "neon" {
                        "Neon XHigh"
                    } else {
                        "Astra 6.3"
                    };
                    out.push_str(&format!("\n## Team review · {name}\n"));
                    for agent in team["agents"].as_array().into_iter().flatten() {
                        if let (Some(role), Some(model), Some(state)) = (
                            agent["role"].as_str(),
                            agent["model"].as_str(),
                            agent["state"].as_str(),
                        ) {
                            out.push_str(&format!("\n- {role} · {model} · {state}"));
                        }
                    }
                    for warning in team["warnings"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                    {
                        out.push_str(&format!("\n- {warning}"));
                    }
                    out.push_str("\n\n");
                    if let Some(answer) = team["answer"].as_str().filter(|s| !s.is_empty()) {
                        out.push_str(answer);
                    } else if team["phase"] == "complete" {
                        out.push_str("The lead endorsed the workspace reply.");
                    } else {
                        out.push_str("The workspace reply is shown above.");
                    }
                    out.push('\n');
                    speaker = None;
                }
            }
            "system" if r.get("subtype").and_then(Value::as_str) == Some("compact_boundary") => {
                out.push_str("\n---\n\n*Conversation compacted*\n");
                speaker = None;
            }
            _ => {}
        }
    }
    out
}

/// A user record's text: typed prompts and slash commands, not tool results or injected context.
fn user_text(content: Option<&Value>, legacy: bool) -> Option<String> {
    let text = match content? {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => {
            if blocks
                .iter()
                .any(|b| b.get("type").and_then(Value::as_str) == Some("tool_result"))
            {
                return None;
            }
            blocks
                .iter()
                .filter_map(|b| match b["type"].as_str() {
                    Some("text") => b["text"]
                        .as_str()
                        .filter(|t| !legacy || !super::legacy_context(t)),
                    Some("image") => Some("[Image attachment]"),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n\n")
        }
        _ => return None,
    };
    if legacy
        && super::legacy_command(&text)
        && let Some(cmd) = tag(&text, "command-name")
    {
        let args = tag(&text, "command-args").unwrap_or_default();
        let name = if cmd.starts_with('/') {
            cmd
        } else {
            format!("/{cmd}")
        };
        return Some(format!("`{}`", format!("{name} {args}").trim()));
    }
    let t = text.trim();
    if t.is_empty()
        || (legacy && (super::legacy_context(t) || t.starts_with("[Request interrupted by user")))
    {
        return None;
    }
    Some(t.to_owned())
}

fn tag(text: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(text[start..end].trim().to_owned())
}

/// "**Edit** `src/app.ts`", "**Bash** `npm test`": the tool and what it touched.
fn tool_line(b: &Value) -> String {
    let name = b.get("name").and_then(Value::as_str).unwrap_or("Tool");
    let input = b.get("input").cloned().unwrap_or(Value::Null);
    let s = |k: &str| input.get(k).and_then(Value::as_str);
    let target = s("file_path")
        .or_else(|| s("notebook_path"))
        .or_else(|| s("command"))
        .or_else(|| s("pattern"))
        .or_else(|| s("url"))
        .or_else(|| s("query"))
        .or_else(|| s("description"))
        .map(one_line);
    match target {
        Some(t) if !t.is_empty() => format!("**{name}** `{}`", t.replace('`', "'")),
        _ => format!("**{name}**"),
    }
}

/// The first line, at most 160 characters.
fn one_line(s: &str) -> String {
    let line = s
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    if line.chars().count() > 160 {
        format!("{}…", line.chars().take(160).collect::<String>())
    } else {
        line.to_owned()
    }
}

/// A file name for the export: the title's words, lowercased and joined by dashes.
pub fn file_name(title: &str) -> String {
    let slug: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|w| !w.is_empty())
        .take(8)
        .collect::<Vec<_>>()
        .join("-");
    format!(
        "{}.md",
        if slug.is_empty() {
            "conversation"
        } else {
            &slug
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn exports_markup_and_image_only_turns_without_attachment_bytes() {
        let image = json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":"PRIVATE_BYTES"}});
        let reply =
            json!({"type":"assistant","message":{"content":[{"type":"text","text":"Done"}]}});
        let records = vec![
            json!({"type":"user","message":{"content":[{"type":"text","text":"<system-reminder>internal</system-reminder>"},{"type":"text","text":"<p>valid</p>"},image]}}),
            reply.clone(),
            json!({"type":"user","message":{"content":[image]}}),
            reply,
        ];
        let md = to_markdown(
            &ExportInfo {
                title: "Test",
                session_id: "test",
                cwd: None,
                created_at: None,
                model: None,
            },
            &records,
        );
        assert!(md.contains("<p>valid</p>"));
        let markup = json!("<command-name>build</command-name> explain this XML");
        assert_eq!(user_text(Some(&markup), true).as_deref(), markup.as_str());
        let native = json!("<command-name>build</command-name>");
        assert_eq!(user_text(Some(&native), false).as_deref(), native.as_str());
        assert_eq!(md.matches("## You").count(), 2);
        assert_eq!(md.matches("## Codex").count(), 2);
        assert_eq!(md.matches("[Image attachment]").count(), 2);
        assert!(!md.contains("PRIVATE_BYTES"));
        assert!(!md.contains("internal"));
    }

    #[test]
    fn exports_prompts_answers_and_tool_lines() {
        let records = vec![
            json!({"type":"user","message":{"content":"Fix the login bug"}}),
            json!({"type":"assistant","message":{"model":"m","content":[{"type":"thinking","thinking":"hmm"},{"type":"text","text":"Looking at it."}]}}),
            json!({"type":"assistant","message":{"model":"m","content":[{"type":"tool_use","name":"Edit","input":{"file_path":"/p/src/login.ts","old_string":"a","new_string":"b"}}]}}),
            json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t","content":"secret output"}]}}),
            json!({"type":"assistant","message":{"model":"m","content":[{"type":"text","text":"Fixed."}]}}),
            json!({"type":"user","isMeta":true,"message":{"content":"<system-reminder>x</system-reminder>"}}),
            json!({"type":"system","subtype":"compact_boundary"}),
            json!({"type":"user","message":{"content":"<command-name>/model</command-name><command-args>opus</command-args>"}}),
        ];
        let md = to_markdown(
            &ExportInfo {
                title: "Login fix\nsecond line",
                session_id: "s1",
                cwd: Some("/p"),
                created_at: None,
                model: Some("codex-x"),
            },
            &records,
        );
        assert!(md.starts_with("# Login fix\n"), "{md}");
        assert!(md.contains("- Folder: `/p`"));
        assert!(md.contains("## You\n\nFix the login bug"));
        // One heading for the whole turn, the tool call as a line, no thinking, no tool output.
        assert_eq!(md.matches("## Codex").count(), 1, "{md}");
        assert!(md.contains("- **Edit** `/p/src/login.ts`"));
        assert!(!md.contains("hmm"));
        assert!(!md.contains("secret output"));
        assert!(!md.contains("system-reminder"));
        assert!(md.contains("*Conversation compacted*"));
        assert!(md.contains("## You\n\n`/model opus`"), "{md}");
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(file_name("Fix the login bug!"), "fix-the-login-bug.md");
        assert_eq!(file_name("../../etc/passwd"), "etc-passwd.md");
        assert_eq!(file_name("???"), "conversation.md");
    }
}
