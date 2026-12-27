//! Management requests and CLI subcommands, backed by files under `CODEX_HOME` so the
//! Control Center can be tested end to end. Reply shapes follow the recorded real-CLI fixtures
//! (`fixtures/protocol/2.1.332/control_*.jsonl`); behaviour is a deliberately small subset.
//!
//! Files: `settings.json` (+ the project's `.codex/settings{,.local}.json`), `fake-mcp.json`
//! (servers, per-project disabled lists, signed-in servers), `fake-plugins.json`.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

pub fn config_dir() -> PathBuf {
    std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .expect("fixture requires isolated CODEX_HOME")
}

fn read_json(path: &Path) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({}))
}

fn write_json(path: &Path, v: &Value) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(
        path,
        format!("{}\n", serde_json::to_string_pretty(v).unwrap_or_default()),
    );
}

fn merge(into: &mut Value, from: &Value) {
    match (into, from) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in b {
                match (a.get_mut(k), v) {
                    (Some(Value::Array(x)), Value::Array(y)) => {
                        for item in y {
                            if !x.contains(item) {
                                x.push(item.clone());
                            }
                        }
                    }
                    (Some(existing @ Value::Object(_)), Value::Object(_)) => merge(existing, v),
                    _ => {
                        a.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (slot, v) => *slot = v.clone(),
    }
}

/// (source name, settings) in precedence order, lowest first.
fn sources(cwd: &str) -> Vec<(&'static str, Value)> {
    let mut out = vec![(
        "userSettings",
        read_json(&config_dir().join("settings.json")),
    )];
    let project = Path::new(cwd).join(".codex");
    if project.join("settings.json").exists() {
        out.push(("projectSettings", read_json(&project.join("settings.json"))));
    }
    if project.join("settings.local.json").exists() {
        out.push((
            "localSettings",
            read_json(&project.join("settings.local.json")),
        ));
    }
    out
}

fn effective(cwd: &str) -> Value {
    let mut eff = json!({});
    for (_, s) in sources(cwd) {
        merge(&mut eff, &s);
    }
    eff
}

const MODES: &[&str] = &[
    "default",
    "acceptEdits",
    "plan",
    "bypassPermissions",
    "dontAsk",
    "auto",
];

/// The keys of `candidate` the real CLI would reject (a small, representative subset).
fn invalid_keys(candidate: &Value) -> Vec<String> {
    let mut bad = Vec::new();
    let Some(obj) = candidate.as_object() else {
        return vec!["(root)".into()];
    };
    for (k, v) in obj {
        let ok = match k.as_str() {
            "cleanupPeriodDays" => v.is_u64() || v.is_null(),
            "model" | "outputStyle" | "language" | "effortLevel" => v.is_string() || v.is_null(),
            "env" => {
                v.is_null()
                    || v.as_object()
                        .is_some_and(|m| m.values().all(Value::is_string))
            }
            "hooks" => v.is_null() || v.is_object(),
            "permissions" => {
                v.is_null()
                    || v.as_object().is_some_and(|p| {
                        p.iter().all(|(pk, pv)| match pk.as_str() {
                            "allow" | "ask" | "deny" | "additionalDirectories" => pv
                                .as_array()
                                .is_some_and(|a| a.iter().all(Value::is_string)),
                            "defaultMode" => pv.as_str().is_some_and(|m| MODES.contains(&m)),
                            _ => true,
                        })
                    })
            }
            "alwaysThinkingEnabled" | "includeCoAuthoredBy" | "autoMemoryEnabled" => {
                v.is_boolean() || v.is_null()
            }
            _ => true,
        };
        if !ok {
            bad.push(k.clone());
        }
    }
    bad
}

fn rule_description(rule: &str) -> Value {
    match rule.split_once('(') {
        Some((tool, rest)) => {
            let pattern = rest
                .trim_end_matches(')')
                .trim_end_matches(":*")
                .trim_end_matches(" *");
            json!({"prefix": format!("Any {tool} command starting with "), "emphasis": pattern})
        }
        None => json!({"prefix": "Any use of ", "emphasis": rule}),
    }
}

const HOOK_EVENTS: &[(&str, &str, bool)] = &[
    ("PreToolUse", "Before tool execution", true),
    ("PostToolUse", "After tool execution", true),
    ("UserPromptSubmit", "When the user submits a prompt", false),
    ("Notification", "When notifications are sent", true),
    ("Stop", "Right before Claude concludes its response", false),
    (
        "SubagentStop",
        "Right before a subagent concludes its response",
        true,
    ),
    ("SessionStart", "When a new session is started", true),
    ("SessionEnd", "When a session is ending", true),
    ("PreCompact", "Before conversation compaction", true),
];

fn hooks_listing(cwd: &str) -> Value {
    let mut hooks = Vec::new();
    for (source, settings) in sources(cwd) {
        let Some(events) = settings.get("hooks").and_then(Value::as_object) else {
            continue;
        };
        for (event, groups) in events {
            for group in groups.as_array().into_iter().flatten() {
                let matcher = group.get("matcher").and_then(Value::as_str).unwrap_or("");
                for h in group
                    .get("hooks")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let text = h
                        .get("command")
                        .or_else(|| h.get("url"))
                        .or_else(|| h.get("prompt"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    hooks.push(json!({
                        "event": event, "matcher": matcher, "source": source,
                        "sourceLabel": source, "type": h.get("type").cloned().unwrap_or(json!("command")),
                        "displayText": text, "commandText": text, "timeout": h.get("timeout"),
                        "editable": {"matcher": matcher, "config": h}
                    }));
                }
            }
        }
    }
    let events: Vec<Value> = HOOK_EVENTS
        .iter()
        .map(|(name, summary, m)| {
            let count = hooks.iter().filter(|h| h["event"] == *name).count();
            json!({"name": name, "summary": summary, "supportsMatcher": m, "hookCount": count})
        })
        .collect();
    let catalog: Vec<Value> = HOOK_EVENTS
        .iter()
        .map(|(name, summary, m)| json!({"name": name, "summary": summary, "supportsMatcher": m}))
        .collect();
    json!({"events": events, "hooks": hooks, "eventCatalog": catalog, "policy": {"disableAllHooks": false}})
}

fn mcp_file() -> PathBuf {
    config_dir().join("fake-mcp.json")
}

/// Session-only state of one fake process.
#[derive(Default)]
pub struct State {
    dynamic: Map<String, Value>,
}

fn server_status(name: &str, config: &Value, store: &Value, cwd: &str) -> (String, Option<String>) {
    let disabled = store
        .pointer(&format!(
            "/disabled/{}",
            cwd.replace('~', "~0").replace('/', "~1")
        ))
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(|n| n == name));
    if disabled {
        return ("disabled".into(), None);
    }
    let cmd = config.get("command").and_then(Value::as_str).unwrap_or("");
    let url = config.get("url").and_then(Value::as_str).unwrap_or("");
    if cmd.contains("fail") {
        return ("failed".into(), Some("Connection closed".into()));
    }
    let authed = store
        .get("authed")
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(|n| n == name));
    if url.contains("oauth") && !authed {
        return ("needs-auth".into(), None);
    }
    ("connected".into(), None)
}

fn fake_tools(name: &str) -> Value {
    json!([
        {"name": format!("{name}_search"), "description": "Search things", "annotations": {"readOnly": true}},
        {"name": format!("{name}_delete"), "description": "Delete a thing", "annotations": {"destructive": true}}
    ])
}

fn mcp_status(state: &State, cwd: &str) -> Value {
    let store = read_json(&mcp_file());
    let mut out = Vec::new();
    for (name, entry) in store
        .get("servers")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let scope = entry.get("scope").and_then(Value::as_str).unwrap_or("user");
        if scope != "user" && entry.get("project").and_then(Value::as_str) != Some(cwd) {
            continue;
        }
        let config = entry.get("config").cloned().unwrap_or(json!({}));
        let (status, error) = server_status(name, &config, &store, cwd);
        let mut s = json!({
            "name": name, "status": status, "config": config,
            "transport": config.get("type").cloned().unwrap_or(json!("stdio")),
            "scope": scope, "source": scope,
        });
        if let Some(e) = error {
            s["error"] = json!(e);
        }
        if status == "connected" {
            s["tools"] = fake_tools(name);
        }
        out.push(s);
    }
    for (name, config) in &state.dynamic {
        let (status, error) = server_status(name, config, &store, cwd);
        let mut s = json!({"name": name, "status": status, "config": config, "transport": config.get("type").cloned().unwrap_or(json!("stdio")), "scope": "dynamic", "source": "dynamic"});
        if let Some(e) = error {
            s["error"] = json!(e);
        }
        if status == "connected" {
            s["tools"] = fake_tools(name);
        }
        out.push(s);
    }
    json!({"mcpServers": out})
}

fn edit_mcp(f: impl FnOnce(&mut Value)) {
    let path = mcp_file();
    let mut store = read_json(&path);
    f(&mut store);
    write_json(&path, &store);
}

/// Handles a management control request. `None` = not a management request.
pub fn control(
    subtype: &str,
    req: &Value,
    cwd: &str,
    state: &mut State,
) -> Option<Result<Value, String>> {
    let server = req
        .get("serverName")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    Some(Ok(match subtype {
        "get_settings" => json!({
            "effective": effective(cwd),
            "sources": sources(cwd).into_iter().map(|(s, v)| json!({"source": s, "settings": v})).collect::<Vec<_>>(),
            "applied": {"model": "fake-sonnet", "effort": "medium"}
        }),
        "apply_flag_settings" => {
            let bad = invalid_keys(req.get("settings").unwrap_or(&Value::Null));
            if !bad.is_empty() {
                return Some(Err(format!(
                    "apply_flag_settings: nothing in this request was applied and earlier settings stay in force. Fix or remove these invalid settings and send it again: {}",
                    bad.join(", ")
                )));
            }
            Value::Null
        }
        "list_permission_rules" => {
            let mut rules = Vec::new();
            for (source, s) in sources(cwd) {
                for behavior in ["allow", "ask", "deny"] {
                    for r in s
                        .pointer(&format!("/permissions/{behavior}"))
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        let rule = r.as_str().unwrap_or_default();
                        rules.push(json!({"behavior": behavior, "source": source, "rule": rule, "description": rule_description(rule), "editability": "persistent"}));
                    }
                }
            }
            let dirs = effective(cwd)
                .pointer("/permissions/additionalDirectories")
                .cloned()
                .unwrap_or(json!([]));
            json!({"state": {"rules": rules, "workspaceDirectories": dirs, "originalCwd": cwd, "managedOnly": false}})
        }
        "get_hooks_listing" if std::env::var("FAKE_CLAUDE_BREAK").as_deref() == Ok("hooks") => {
            return Some(Err(format!("unsupported control request: {subtype}")));
        }
        "get_hooks_listing" => hooks_listing(cwd),
        "list_models" => json!({"models": [
            {"value": "default", "resolvedModel": "fake-sonnet", "displayName": "Default (recommended)", "description": "Fake Sonnet · Everyday tasks", "supportsEffort": true, "supportedEffortLevels": ["low", "medium", "high"], "supportsFastMode": false, "supportsAutoMode": true},
            {"value": "opus", "resolvedModel": "fake-opus", "displayName": "Opus", "description": "Most capable", "supportsEffort": true, "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"], "supportsFastMode": true, "supportsAutoMode": true},
            {"value": "haiku", "resolvedModel": "fake-haiku", "displayName": "Haiku", "description": "Fastest", "supportsEffort": false, "supportedEffortLevels": [], "supportsFastMode": false, "supportsAutoMode": false}
        ]}),
        "get_usage" => json!({
            "session": {"total_cost_usd": 0, "model_usage": {}},
            "subscription_type": "max", "rate_limits_available": true,
            "rate_limits": {
                "five_hour": {"utilization": 42, "resets_at": "2030-01-01T05:00:00+00:00"},
                "seven_day": {"utilization": 8, "resets_at": "2030-01-07T07:00:00+00:00"},
                "seven_day_opus": null
            }
        }),
        "get_status" => json!({"sections": [
            {"title": "Session", "rows": [{"label": "Version", "value": "2.1.332 (Fake Claude)"}, {"label": "cwd", "value": cwd}]},
            {"title": "Environment", "rows": [{"label": "Model", "value": "fake-sonnet"}]}
        ]}),
        "get_memory_dialog" => {
            let user = config_dir().join("AGENTS.md");
            let project = Path::new(cwd).join("AGENTS.md");
            json!({
                "files": [
                    {"kind": "user", "path": user, "label": "User instructions", "exists": user.exists()},
                    {"kind": "project", "path": project, "label": "Project instructions", "exists": project.exists()}
                ],
                "folders": [], "memories": [],
                "auto_memory": {"enabled": true, "toggleable": true, "status": "on"}
            })
        }
        "reload_skills" => {
            let mut skills = Vec::new();
            if let Ok(rd) = std::fs::read_dir(config_dir().join("skills")) {
                for e in rd.flatten() {
                    if e.path().join("SKILL.md").exists() {
                        skills.push(json!({"name": e.file_name().to_string_lossy(), "description": "(user)", "argumentHint": ""}));
                    }
                }
            }
            json!({"skills": skills})
        }
        "reload_output_styles" => {
            json!({"available_output_styles": ["default", "Explanatory", "Learning"]})
        }
        "reload_plugins" => json!({"reloaded": true}),
        "get_plan" => json!({"exists": false}),
        "get_workspace_diff" => {
            json!({"diff": {"stats": {"filesCount": 0, "linesAdded": 0, "linesRemoved": 0}, "perFileStats": [], "hunks": [], "source": {"kind": "working-tree"}}})
        }
        "mcp_status" => mcp_status(state, cwd),
        "mcp_toggle" => {
            let enabled = req.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            let cwd = cwd.to_owned();
            edit_mcp(|store| {
                let disabled = store
                    .as_object_mut()
                    .map(|o| o.entry("disabled").or_insert_with(|| json!({})))
                    .and_then(Value::as_object_mut);
                if let Some(d) = disabled {
                    let list = d.entry(cwd).or_insert_with(|| json!([]));
                    if let Some(a) = list.as_array_mut() {
                        a.retain(|n| n != &json!(server));
                        if !enabled {
                            a.push(json!(server));
                        }
                    }
                }
            });
            Value::Null
        }
        "mcp_set_servers" => {
            let servers = req
                .get("servers")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let removed: Vec<String> = state
                .dynamic
                .keys()
                .filter(|k| !servers.contains_key(*k))
                .cloned()
                .collect();
            let added: Vec<String> = servers
                .keys()
                .filter(|k| !state.dynamic.contains_key(*k))
                .cloned()
                .collect();
            let mut errors = Map::new();
            for (name, config) in &servers {
                if config
                    .get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|c| c.contains("fail"))
                {
                    errors.insert(name.clone(), json!("Connection closed"));
                }
            }
            state.dynamic = servers;
            json!({"added": added, "removed": removed, "errors": errors})
        }
        "mcp_reconnect" => Value::Null,
        "mcp_authenticate" => {
            json!({"authUrl": format!("https://auth.example.test/authorize?server={server}"), "requiresUserAction": true})
        }
        "mcp_oauth_callback_url" => {
            edit_mcp(|store| {
                if let Some(o) = store.as_object_mut() {
                    let a = o.entry("authed").or_insert_with(|| json!([]));
                    if let Some(a) = a.as_array_mut() {
                        a.push(json!(server));
                    }
                }
            });
            Value::Null
        }
        "mcp_clear_auth" => {
            edit_mcp(|store| {
                if let Some(a) = store.get_mut("authed").and_then(Value::as_array_mut) {
                    a.retain(|n| n != &json!(server));
                }
            });
            Value::Null
        }
        _ => return None,
    }))
}

fn arg<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn plugins_file() -> PathBuf {
    config_dir().join("fake-plugins.json")
}

fn catalog() -> Value {
    json!([
        {"pluginId": "formatter@fake-market", "name": "formatter", "description": "Formats code after every edit", "marketplaceName": "fake-market", "version": "1.2.0", "installCount": 1200},
        {"pluginId": "reviewer@fake-market", "name": "reviewer", "description": "Adds a /review command and a code-review agent", "marketplaceName": "fake-market", "version": "0.4.1", "installCount": 830}
    ])
}

fn installed() -> Vec<Value> {
    read_json(&plugins_file())
        .get("installed")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn save_installed(list: Vec<Value>) {
    write_json(&plugins_file(), &json!({"installed": list}));
}

pub fn logged_in() -> bool {
    !config_dir().join("fake-signed-out").exists()
}

/// Runs a CLI subcommand (`mcp`, `plugin`, `agents`, `auth`, …). `None` = not a subcommand.
pub fn subcommand(args: &[String]) -> Option<i32> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let json_out = |v: Value| {
        println!("{v}");
        0
    };
    let fail = |msg: &str| {
        eprintln!("Error: {msg}");
        1
    };
    Some(match a.as_slice() {
        ["login", "status"] => {
            if logged_in() {
                0
            } else {
                fail("Not logged in")
            }
        }
        ["auth", "status", ..] | ["auth"] if !logged_in() => json_out(json!({"loggedIn":false})),
        ["auth", "status", ..] | ["auth"] => json_out(
            json!({"loggedIn": true, "authMethod": "claude.ai", "subscriptionType": "max", "email": "fake@example.test"}),
        ),
        ["logout"] | ["auth", "logout", ..] => {
            let dir = config_dir();
            if std::fs::create_dir_all(&dir)
                .and_then(|()| std::fs::write(dir.join("fake-signed-out"), []))
                .is_err()
            {
                return Some(fail("Cannot persist fixture logout"));
            }
            println!("Successfully logged out.");
            0
        }
        ["mcp", "add-json", name, config, ..] => {
            let Ok(config) = serde_json::from_str::<Value>(config) else {
                return Some(fail("Invalid JSON"));
            };
            let scope = arg(args, "-s")
                .or_else(|| arg(args, "--scope"))
                .unwrap_or("local")
                .to_owned();
            let project = std::env::current_dir()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let exists = read_json(&mcp_file())
                .pointer(&format!("/servers/{name}"))
                .is_some();
            if exists {
                return Some(fail(&format!(
                    "MCP server {name} already exists in {scope} config"
                )));
            }
            let name = name.to_string();
            edit_mcp(|store| {
                if let Some(o) = store.as_object_mut() {
                    let servers = o.entry("servers").or_insert_with(|| json!({}));
                    servers[&name] = json!({"config": config, "scope": scope, "project": project});
                }
            });
            println!("Added stdio MCP server {name} to {scope} config");
            0
        }
        ["mcp", "remove", name, ..] => {
            let found = read_json(&mcp_file())
                .pointer(&format!("/servers/{name}"))
                .is_some();
            if !found {
                return Some(fail(&format!("No MCP server found with name: {name}")));
            }
            edit_mcp(|store| {
                if let Some(s) = store.get_mut("servers").and_then(Value::as_object_mut) {
                    s.shift_remove(*name);
                }
            });
            println!("Removed MCP server {name}");
            0
        }
        ["plugin", "list", ..] => {
            let inst = installed();
            if a.contains(&"--available") {
                let ids: Vec<Value> = inst.iter().map(|p| p["id"].clone()).collect();
                let avail: Vec<Value> = catalog()
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|c| !ids.contains(&c["pluginId"]))
                    .collect();
                json_out(json!({"installed": inst, "available": avail}))
            } else {
                json_out(json!(inst))
            }
        }
        ["plugin", "marketplace", "list", ..] => json_out(
            json!([{"name": "fake-market", "source": "github", "repo": "example/fake-market"}]),
        ),
        ["plugin", "marketplace", "add", src, ..] => {
            println!("Adding marketplace {src}…");
            json_out(json!({"ok": true, "name": "added-market"}))
        }
        ["plugin", "marketplace", "update", ..] => {
            println!("Updating marketplaces…");
            0
        }
        ["plugin", "marketplace", "remove", ..] => json_out(json!({"ok": true})),
        ["plugin", "install", id, ..] => {
            let Some(entry) = catalog()
                .as_array()
                .and_then(|c| c.iter().find(|p| p["pluginId"] == *id).cloned())
            else {
                return Some(fail(&format!("Plugin {id} not found")));
            };
            println!("Installing {id}…");
            let delay = std::env::var("FAKE_INSTALL_DELAY_MS")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(300)
                .min(5000);
            std::thread::sleep(std::time::Duration::from_millis(delay));
            println!("Downloaded {}", entry["version"]);
            let mut list = installed();
            list.retain(|p| p["id"] != *id);
            list.push(json!({"id": id, "version": entry["version"], "scope": arg(args, "-s").unwrap_or("user"), "enabled": true, "description": entry["description"]}));
            save_installed(list);
            json_out(json!({"ok": true, "pluginId": id}))
        }
        ["plugin", "uninstall", id, ..] => {
            let mut list = installed();
            let before = list.len();
            list.retain(|p| p["id"] != *id);
            if list.len() == before {
                return Some(fail(&format!("Plugin {id} is not installed")));
            }
            save_installed(list);
            json_out(json!({"ok": true}))
        }
        ["plugin", action @ ("enable" | "disable"), id, ..] => {
            let mut list = installed();
            let Some(p) = list.iter_mut().find(|p| p["id"] == *id) else {
                return Some(fail(&format!("Plugin {id} is not installed")));
            };
            p["enabled"] = json!(*action == "enable");
            save_installed(list);
            json_out(json!({"ok": true}))
        }
        ["plugin", "update", id, ..] => {
            println!("Checking {id} for updates…");
            json_out(json!({"ok": true, "updated": false}))
        }
        ["plugin", "details", name, ..] => {
            println!("{name}\n  Commands: 1\n  Agents: 1\n  Estimated tokens: 1,200");
            0
        }
        ["plugin", "configure", ..] => json_out(json!({"fields": [], "values": {}})),
        ["agents", ..] => json_out(json!([])),
        ["auto-mode", "config", ..] => {
            json_out(json!({"allow": [], "soft_deny": [], "environment": []}))
        }
        ["auto-mode", "defaults", ..] => json_out(
            json!({"allow": ["Reading files in the project"], "soft_deny": ["Deleting files outside the project"], "environment": []}),
        ),
        ["update", ..] => {
            println!(
                "Current version: 2.1.332 (Fake Claude)\nChecking for updates…\nClaude Code is up to date"
            );
            0
        }
        ["doctor", ..] => {
            println!(
                "Diagnostics\n └ Currently running: fake (2.1.332)\n └ Config install method: native\nAll checks passed"
            );
            0
        }
        ["purge", project, ..] => {
            if a.contains(&"--dry-run") {
                println!("Would delete 0 sessions for {project}");
            } else {
                println!("Deleted 0 sessions for {project}");
            }
            0
        }
        ["logs" | "stop" | "rm" | "respawn", id, ..] => {
            fail(&format!("No background session {id}"))
        }
        _ => return None,
    })
}
