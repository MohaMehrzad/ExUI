//! Codex MCP inventory, app-server discovery, OAuth, and transactional TOML edits.

use super::CliValidator;
use super::probe::array;
use super::settings::{PatchOp, Scope, SettingsFile, SettingsStore};
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use serde_json::{Value, json};
use ts_rs::TS;

use super::cli::CliRunner;
use super::probe::ProbeManager;
use crate::claude::{RunState, SessionManager};

pub const MASK: &str = "••••••";
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct McpTool {
    pub name: String,
    pub description: Option<String>,
    pub read_only: bool,
    pub destructive: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct McpServer {
    pub name: String,
    /// connected | failed | needs-auth | pending | disabled
    pub status: String,
    pub error: Option<String>,
    /// user | project | dynamic | plugin | managed …
    pub scope: Option<String>,
    /// user | project | plugin | managed …
    pub source: Option<String>,
    pub transport: Option<String>,
    /// Server config with secret values masked.
    #[ts(type = "Record<string, unknown> | null")]
    pub config: Option<Value>,
    pub tools: Vec<McpTool>,
    pub tool_count: usize,
    /// Only explicit user and project registrations can be edited.
    pub editable: bool,
}

#[derive(Clone)]
pub struct McpService {
    probes: ProbeManager,
    cli: CliRunner,
    sessions: SessionManager,
    settings: SettingsStore,
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

fn mask(config: &Value) -> Value {
    let mut c = config.clone();
    for key in ["env", "headers"] {
        if let Some(obj) = c.get_mut(key).and_then(Value::as_object_mut) {
            for v in obj.values_mut() {
                *v = Value::from(MASK);
            }
        }
    }
    c
}

fn parse_server(v: &Value) -> Option<McpServer> {
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let tools: Vec<McpTool> = v
        .get("tools")
        .and_then(Value::as_array)
        .map(|ts| {
            ts.iter()
                .filter_map(|t| {
                    let ann = t.get("annotations");
                    Some(McpTool {
                        name: t.get("name")?.as_str()?.to_owned(),
                        description: t
                            .get("description")
                            .and_then(Value::as_str)
                            .map(|d| d.chars().take(400).collect()),
                        read_only: ann
                            .and_then(|a| a.get("readOnlyHint").or_else(|| a.get("readOnly")))
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        destructive: ann
                            .and_then(|a| a.get("destructiveHint").or_else(|| a.get("destructive")))
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let scope = s("scope");
    Some(McpServer {
        name: s("name")?,
        status: s("status").unwrap_or_else(|| "pending".into()),
        error: s("error"),
        editable: matches!(scope.as_deref(), Some("user" | "project")),
        scope,
        source: s("source"),
        transport: s("transport"),
        config: v.get("config").map(mask),
        tool_count: v
            .get("toolCount")
            .and_then(Value::as_u64)
            .map(|n| n as usize)
            .unwrap_or(tools.len()),
        tools,
    })
}

fn scope_for(scope: &str) -> Result<Scope> {
    match scope {
        "user" => Ok(Scope::User),
        "project" => Ok(Scope::Project),
        _ => bail!("Choose a user or project configuration."),
    }
}

fn native_config(config: &Value, previous: Option<&Value>) -> Result<Value> {
    McpService::check_config(config)?;
    let mut next = previous.cloned().unwrap_or_else(|| json!({}));
    let obj = next
        .as_object_mut()
        .ok_or_else(|| anyhow!("Invalid MCP registration."))?;
    for key in ["command", "args", "env", "url", "http_headers"] {
        obj.remove(key);
    }
    if config["type"] == "http" {
        obj.remove("env_vars");
        obj.remove("cwd");
        obj.insert("url".into(), config["url"].clone());
    } else {
        for key in [
            "bearer_token_env_var",
            "env_http_headers",
            "oauth_resource",
            "scopes",
        ] {
            obj.remove(key);
        }
        obj.insert("command".into(), config["command"].clone());
        if config["args"].is_array() {
            obj.insert("args".into(), config["args"].clone());
        }
    }
    for (client, server) in [("env", "env"), ("headers", "http_headers")] {
        if let Some(values) = config[client].as_object() {
            let mut fields = values.clone();
            for (k, v) in &mut fields {
                if v.as_str() == Some(MASK) {
                    *v = previous
                        .and_then(|prev| prev[server].get(k))
                        .cloned()
                        .ok_or_else(|| anyhow!("Re-enter the missing secret."))?;
                }
            }
            obj.insert(server.into(), Value::Object(fields));
        }
    }
    Ok(next)
}

fn browser_config(native: &Value) -> Value {
    let mut cfg = json!({});
    if native["url"].is_string() {
        cfg["type"] = json!("http");
        cfg["url"] = native["url"].clone();
        if native["http_headers"].is_object() {
            cfg["headers"] = native["http_headers"].clone();
        }
    } else {
        cfg["type"] = json!("stdio");
        for key in ["command", "args", "env"] {
            if let Some(val) = native.get(key) {
                cfg[key] = val.clone();
            }
        }
    }
    cfg
}

fn registration(name: &str, scope: &str, cfg: Option<&Value>, status: Option<&Value>) -> Value {
    let empty = Value::Null;
    let status = status.unwrap_or(&empty);
    let state = match status["runtimeStatus"].as_str() {
        _ if cfg.is_some_and(|c| c["enabled"] == false) => "disabled",
        Some("disabled") => "disabled",
        Some("authenticationRequired") => "needs-auth",
        _ if status["authStatus"] == "notLoggedIn" => "needs-auth",
        Some("failed" | "cancelled") => "failed",
        _ if status["toolsError"].is_string() => "failed",
        Some("notStarted" | "starting") => "pending",
        _ if status.is_null() => "failed",
        _ => "connected",
    };
    let tools: Vec<Value> = status["tools"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values().cloned())
        .collect();
    let config = cfg.map(browser_config);
    json!({"name":name,"source":scope,"scope":scope,"status":state,
        "error":if state=="failed"{Some("Codex could not discover tools. Check the command, credentials and project trust.")}else{None},
        "transport":config.as_ref().map(|v|v["type"].clone()),"tools":tools,"config":config})
}

impl McpService {
    pub fn new(
        probes: ProbeManager,
        cli: CliRunner,
        sessions: SessionManager,
        settings: SettingsStore,
    ) -> Self {
        Self {
            probes,
            cli,
            sessions,
            settings,
        }
    }
    fn file(&self, cwd: &Path, scope: Scope) -> Result<SettingsFile> {
        if scope == Scope::Project && cwd == self.probes.neutral_cwd() {
            bail!("Choose a project first.")
        }
        Ok(self.settings.read(scope, Some(cwd))?)
    }
    fn lookup(&self, cwd: &Path, name: &str) -> Result<Option<(Scope, Value)>> {
        for scope in [Scope::Project, Scope::User] {
            if scope == Scope::Project && cwd == self.probes.neutral_cwd() {
                continue;
            }
            if let Some(cfg) = self
                .file(cwd, scope)?
                .value
                .and_then(|v| v["mcp_servers"].get(name).cloned())
            {
                return Ok(Some((scope, cfg)));
            }
        }
        Ok(None)
    }
    async fn discover(&self, cwd: &Path, home: Option<&Path>) -> Result<Vec<Value>> {
        let raw = self
            .probes
            .rpc(cwd, "mcpServerStatus/list", json!({"limit":100}), home)
            .await?;
        Ok(array(&raw["data"]).to_vec())
    }
    pub async fn list(&self, cwd: &Path) -> Result<Vec<McpServer>> {
        let mut configs = std::collections::BTreeMap::new();
        for (scope, label) in [(Scope::User, "user"), (Scope::Project, "project")] {
            if scope == Scope::Project && cwd == self.probes.neutral_cwd() {
                continue;
            }
            if let Some(v) = self.file(cwd, scope)?.value
                && let Some(map) = v["mcp_servers"].as_object()
            {
                for (name, config) in map {
                    configs.insert(name.clone(), (label, config.clone()));
                }
            }
        }
        let live = self.discover(cwd, None).await?;
        let mut servers = Vec::new();
        for entry in live {
            let Some(name) = entry["name"].as_str() else {
                continue;
            };
            let existing = configs.remove(name);
            let scope = existing.as_ref().map(|v| v.0).unwrap_or_else(|| {
                if entry["pluginId"].is_string() {
                    "plugin"
                } else {
                    "managed"
                }
            });
            if let Some(server) = parse_server(&registration(
                name,
                scope,
                existing.as_ref().map(|v| &v.1),
                Some(&entry),
            )) {
                servers.push(server);
            }
        }
        for (name, (scope, cfg)) in configs {
            if let Some(server) = parse_server(&registration(&name, scope, Some(&cfg), None)) {
                servers.push(server);
            }
        }
        servers.sort_by_key(|s| s.name.to_lowercase());
        Ok(servers)
    }
    pub async fn secret(
        &self,
        cwd: &Path,
        name: &str,
        field: &str,
        key: &str,
    ) -> Result<Option<String>> {
        let native = match field {
            "env" => "env",
            "headers" => "http_headers",
            _ => bail!("Unknown secret field."),
        };
        Ok(self
            .lookup(cwd, name)?
            .and_then(|(_, v)| v[native].get(key)?.as_str().map(str::to_owned)))
    }
    fn check_config(config: &Value) -> Result<()> {
        let obj = config
            .as_object()
            .ok_or_else(|| anyhow!("The server settings must be an object."))?;
        for field in ["headers", "env"] {
            if let Some(values) = obj.get(field)
                && !values
                    .as_object()
                    .is_some_and(|m| m.iter().all(|(key, v)| !key.is_empty() && v.is_string()))
            {
                bail!("Expected string values for {field}.");
            }
        }
        if let Some(args) = obj.get("args")
            && !args
                .as_array()
                .is_some_and(|a| a.iter().all(Value::is_string))
        {
            bail!("Arguments must be a list of strings.");
        }
        let ty = obj.get("type").and_then(Value::as_str).unwrap_or("stdio");
        match ty {
            "stdio" => {
                if obj
                    .get("command")
                    .and_then(Value::as_str)
                    .is_none_or(|c| c.trim().is_empty())
                {
                    bail!("Enter the command that starts the server.");
                }
            }
            "http" => {
                let url = obj.get("url").and_then(Value::as_str).unwrap_or_default();
                if !(url.starts_with("https://") || url.starts_with("http://")) {
                    bail!("Enter the server's URL (https://…).");
                }
            }
            other => bail!("Unsupported server type: {other}"),
        }
        Ok(())
    }

    async fn save(
        &self,
        cwd: &Path,
        name: &str,
        scope: Scope,
        config: Option<&Value>,
        create: bool,
        toggle: Option<bool>,
    ) -> Result<()> {
        if !valid_name(name) {
            bail!("Use letters, numbers, dots, underscores or dashes in the server name.")
        }
        let file = self.file(cwd, scope)?;
        let old = file.value.as_ref().and_then(|v| v["mcp_servers"].get(name));
        if create && old.is_some() {
            bail!("A server with this name already exists.")
        }
        if !create && old.is_none() {
            bail!("The server no longer exists.")
        }
        let path = format!("/mcp_servers/{name}");
        let op = if let Some(enabled) = toggle {
            PatchOp::Set {
                path: format!("{path}/enabled"),
                value: json!(enabled),
            }
        } else if let Some(config) = config {
            PatchOp::Set {
                path,
                value: native_config(config, old)?,
            }
        } else {
            PatchOp::Remove { path }
        };
        let validator = CliValidator {
            probes: self.probes.clone(),
        };
        self.settings
            .patch(scope, Some(cwd), Some(&file.hash), &[op], &validator)
            .await?;
        Ok(())
    }
    pub async fn add(&self, cwd: &Path, name: &str, scope: &str, config: &Value) -> Result<()> {
        self.save(cwd, name, scope_for(scope)?, Some(config), true, None)
            .await
    }
    pub async fn update(&self, cwd: &Path, name: &str, scope: &str, config: &Value) -> Result<()> {
        self.save(cwd, name, scope_for(scope)?, Some(config), false, None)
            .await
    }
    pub async fn remove(&self, cwd: &Path, name: &str, scope: &str) -> Result<()> {
        self.save(cwd, name, scope_for(scope)?, None, false, None)
            .await
    }
    pub async fn toggle(&self, cwd: &Path, name: &str, enabled: bool) -> Result<()> {
        let (scope, _) = self
            .lookup(cwd, name)?
            .ok_or_else(|| anyhow!("Only explicitly configured servers can be changed."))?;
        self.save(cwd, name, scope, None, false, Some(enabled))
            .await
    }
    pub async fn reconnect(&self, cwd: &Path, name: &str) -> Result<usize> {
        let state = self
            .list(cwd)
            .await?
            .into_iter()
            .find(|s| s.name == name)
            .ok_or_else(|| anyhow!("Unknown server."))?;
        if state.status != "connected" {
            bail!("The server is {}.", state.status);
        }
        // Each live session owns its own Codex process. Refresh its registrations
        // only when idle and within the explicitly chosen project scope.
        let mut reloaded = 0;
        for status in self.sessions.statuses() {
            if status.state != RunState::Idle
                || (cwd != self.probes.neutral_cwd() && Path::new(&status.cwd) != cwd)
            {
                continue;
            }
            if let Some(live) = self.sessions.get(&status.session_id) {
                live.request("mcp_reconnect", json!({}))
                    .await
                    .map_err(|_| {
                        anyhow!("Codex could not reload the MCP settings for an open session.")
                    })?;
                reloaded += 1;
            }
        }
        Ok(reloaded)
    }
    pub async fn login(&self, cwd: &Path, name: &str) -> Result<Value> {
        if !valid_name(name) {
            bail!("Invalid server name.")
        }
        let response = self
            .probes
            .rpc(
                cwd,
                "mcpServer/oauth/login",
                json!({"name":name,"timeoutSecs":600}),
                None,
            )
            .await?;
        let url = response["authorizationUrl"]
            .as_str()
            .filter(|u| {
                u.starts_with("https://")
                    || u.starts_with("http://localhost:")
                    || u.starts_with("http://127.0.0.1:")
            })
            .ok_or_else(|| anyhow!("Invalid sign-in address."))?;
        Ok(json!({"authUrl":url}))
    }
    pub async fn logout(&self, cwd: &Path, name: &str) -> Result<()> {
        if !valid_name(name) {
            bail!("Invalid server name.")
        }
        self.cli
            .run_ok(&["mcp".into(), "logout".into(), name.into()], cwd, None)
            .await?;
        Ok(())
    }
    pub async fn test(&self, cwd: &Path, name: &str, config: &Value) -> Result<McpServer> {
        if !valid_name(name) {
            bail!("Invalid server name.")
        }
        let old = self.lookup(cwd, name)?;
        let native = native_config(config, old.as_ref().map(|v| &v.1))?;
        let scratch = tempfile::tempdir()?;
        let text = toml_edit::ser::to_string(&json!({"mcp_servers":{(name):native}}))?;
        super::settings::write_atomic(&scratch.path().join("config.toml"), text.as_bytes())?;
        let servers = self.discover(scratch.path(), Some(scratch.path())).await?;
        let found = servers.iter().find(|s| s["name"] == name);
        parse_server(&registration(name, "dynamic", Some(&native), found))
            .ok_or_else(|| anyhow!("No server result."))
    }
    pub fn neutral_cwd(&self) -> PathBuf {
        self.probes.neutral_cwd().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_secrets_and_parses_status() {
        let v = json!({"name":"github","status":"connected","scope":"user","source":"user","transport":"stdio",
            "config":{"type":"stdio","command":"npx","args":["x"],"env":{"GITHUB_TOKEN":"ghp_secret"}},
            "tools":[{"name":"create_issue","annotations":{"destructive":true}},{"name":"get_issue","annotations":{"readOnly":true}}]});
        let s = parse_server(&v).unwrap();
        assert_eq!(s.config.as_ref().unwrap()["env"]["GITHUB_TOKEN"], MASK);
        assert!(!s.config.unwrap().to_string().contains("ghp_secret"));
        assert!(s.editable);
        assert_eq!(s.tool_count, 2);
        assert!(s.tools[0].destructive && s.tools[1].read_only);
        let plugin = parse_server(
            &json!({"name":"plugin:x","status":"failed","scope":"dynamic","source":"plugin"}),
        )
        .unwrap();
        assert!(!plugin.editable);
    }

    #[test]
    fn validates_names_and_configs() {
        assert!(valid_name("my-server.v2"));
        assert!(!valid_name("bad name"));
        assert!(!valid_name("--flag"));
        assert!(McpService::check_config(&json!({"type":"stdio","command":""})).is_err());
        assert!(McpService::check_config(&json!({"type":"http","url":"ftp://x"})).is_err());
        assert!(
            McpService::check_config(&json!({"type":"http","url":"https://mcp.example.com"}))
                .is_ok()
        );
    }
}
