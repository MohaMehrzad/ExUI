//! Codex MCP inventory, app-server discovery, OAuth, and transactional TOML edits.

use super::CliValidator;
use super::probe::array;
use super::settings::{PatchOp, Scope, SettingsError, SettingsFile, SettingsStore, hash_content};
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use serde_json::{Value, json};
use ts_rs::TS;

use super::cli::CliRunner;
use super::probe::{LoginAccess, ProbeManager};
use crate::claude::{LiveSession, SessionManager};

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
    /// Binds an edit to the original registration, scope and file revision.
    pub revision: Option<String>,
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
        revision: None,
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

fn revision(file: &SettingsFile, name: &str) -> String {
    hash_content(
        json!([file.scope, file.path, name, file.hash])
            .to_string()
            .as_bytes(),
    )
}

enum RegistrationChange<'a> {
    Add(&'a Value),
    Replace(&'a Value),
    Toggle(bool),
    Remove,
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

#[derive(Debug, Serialize)]
pub struct ReloadReport {
    pub reloaded: usize,
    pub failed: Vec<String>,
}

pub(crate) async fn reload_idle(
    sessions: Vec<LiveSession>,
    project: Option<&Path>,
) -> ReloadReport {
    let tasks = sessions
        .into_iter()
        .filter(|live| {
            !live.standalone_agy()
                && live.idle_check(None).is_some()
                && project.is_none_or(|cwd| Path::new(&live.snapshot().cwd) == cwd)
        })
        .map(|live| async move {
            let result = live.request("mcp_reconnect", json!({})).await;
            result.map(|_| ()).map_err(|_| live.id.clone())
        });
    let results = futures_util::future::join_all(tasks).await;
    let reloaded = results.iter().filter(|result| result.is_ok()).count();
    ReloadReport {
        reloaded,
        failed: results.into_iter().filter_map(Result::err).collect(),
    }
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
    fn checked_file(
        &self,
        cwd: &Path,
        scope: Scope,
        name: &str,
        version: &str,
    ) -> Result<SettingsFile> {
        let file = self.file(cwd, scope)?;
        if revision(&file, name) != version
            || file
                .value
                .as_ref()
                .is_none_or(|v| v["mcp_servers"].get(name).is_none())
        {
            return Err(SettingsError::Conflict(Box::new(file)).into());
        }
        Ok(file)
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
            let file = self.file(cwd, scope)?;
            if let Some(v) = &file.value
                && let Some(map) = v["mcp_servers"].as_object()
            {
                for (name, config) in map {
                    configs.insert(name.clone(), (label, config.clone(), revision(&file, name)));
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
            if let Some(mut server) = parse_server(&registration(
                name,
                scope,
                existing.as_ref().map(|v| &v.1),
                Some(&entry),
            )) {
                server.revision = existing.map(|tuple| tuple.2);
                servers.push(server);
            }
        }
        for (name, (scope, cfg, version)) in configs {
            if let Some(mut server) = parse_server(&registration(&name, scope, Some(&cfg), None)) {
                server.revision = Some(version);
                servers.push(server);
            }
        }
        servers.sort_by_key(|s| s.name.to_lowercase());
        Ok(servers)
    }
    pub fn secret(
        &self,
        cwd: &Path,
        name: &str,
        scope: &str,
        version: &str,
        field: &str,
        key: &str,
    ) -> Result<Option<String>> {
        let native = match field {
            "env" => "env",
            "headers" => "http_headers",
            _ => bail!("Unknown secret field."),
        };
        let file = self.checked_file(cwd, scope_for(scope)?, name, version)?;
        Ok(file.value.and_then(|v| {
            v["mcp_servers"][name][native]
                .get(key)?
                .as_str()
                .map(str::to_owned)
        }))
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
        version: Option<&str>,
        change: RegistrationChange<'_>,
    ) -> Result<()> {
        if !valid_name(name) {
            bail!("Use letters, numbers, dots, underscores or dashes in the server name.")
        }
        let file = if matches!(change, RegistrationChange::Add(_)) {
            self.file(cwd, scope)?
        } else {
            self.checked_file(cwd, scope, name, version.unwrap_or_default())?
        };
        let old = file.value.as_ref().and_then(|v| v["mcp_servers"].get(name));
        let path = format!("/mcp_servers/{name}");
        let op = match change {
            RegistrationChange::Add(_) if old.is_some() => {
                bail!("A server with this name already exists.")
            }
            RegistrationChange::Add(config) | RegistrationChange::Replace(config) => PatchOp::Set {
                path,
                value: native_config(config, old)?,
            },
            RegistrationChange::Toggle(enabled) => PatchOp::Set {
                path: format!("{path}/enabled"),
                value: json!(enabled),
            },
            RegistrationChange::Remove => PatchOp::Remove { path },
        };
        let validator = CliValidator {
            probes: self.probes.clone(),
        };
        self.settings
            .patch(scope, Some(cwd), Some(&file.hash), &[op], &validator)
            .await?;
        self.recheck_logins();
        Ok(())
    }
    pub async fn add(&self, cwd: &Path, name: &str, scope: &str, config: &Value) -> Result<()> {
        self.save(
            cwd,
            name,
            scope_for(scope)?,
            None,
            RegistrationChange::Add(config),
        )
        .await
    }
    pub async fn update(
        &self,
        cwd: &Path,
        name: &str,
        scope: &str,
        version: &str,
        config: &Value,
    ) -> Result<()> {
        self.save(
            cwd,
            name,
            scope_for(scope)?,
            Some(version),
            RegistrationChange::Replace(config),
        )
        .await
    }
    pub async fn remove(&self, cwd: &Path, name: &str, scope: &str, version: &str) -> Result<()> {
        self.save(
            cwd,
            name,
            scope_for(scope)?,
            Some(version),
            RegistrationChange::Remove,
        )
        .await
    }
    pub async fn toggle(
        &self,
        cwd: &Path,
        name: &str,
        scope: &str,
        version: &str,
        enabled: bool,
    ) -> Result<()> {
        self.save(
            cwd,
            name,
            scope_for(scope)?,
            Some(version),
            RegistrationChange::Toggle(enabled),
        )
        .await
    }
    pub async fn reconnect(&self, cwd: &Path, name: &str) -> Result<ReloadReport> {
        let state = self
            .list(cwd)
            .await?
            .into_iter()
            .find(|s| s.name == name)
            .ok_or_else(|| anyhow!("Unknown server."))?;
        if state.status != "connected" {
            bail!("The server is {}.", state.status);
        }
        // A failed or stalled reload cannot prevent peer sessions from trying.
        let candidates = self
            .sessions
            .statuses()
            .into_iter()
            .filter_map(|status| self.sessions.get(&status.session_id))
            .collect();
        Ok(reload_idle(
            candidates,
            (cwd != self.probes.neutral_cwd()).then_some(cwd),
        )
        .await)
    }
    fn login_revision(&self, cwd: &Path, name: &str) -> Result<String> {
        let mut settings = Vec::new();
        for scope in [Scope::User, Scope::Project] {
            if scope == Scope::Project && cwd == self.probes.neutral_cwd() {
                continue;
            }
            let file = self.file(cwd, scope)?;
            if file.read_only || file.parse_error.is_some() {
                bail!("Cannot verify the MCP server in the current settings.");
            }
            settings.push(file.value.and_then(|v| v["mcp_servers"].get(name).cloned()));
        }
        Ok(hash_content(&serde_json::to_vec(&settings)?))
    }

    pub fn recheck_logins(&self) {
        self.probes.recheck_logins(|cwd, name, version| {
            self.login_revision(cwd, name)
                .is_ok_and(|current| current == version)
        });
    }

    pub fn confirm_login(&self, device: &str, name: &str, handle: &str) -> bool {
        // The raw editor or an external tool can replace the registration
        // between returning the URL and the browser acknowledging receipt.
        self.recheck_logins();
        self.probes.confirm_login(device, name, handle)
    }

    pub async fn login(&self, cwd: &Path, name: &str, mut access: LoginAccess) -> Result<Value> {
        if !valid_name(name) {
            bail!("Invalid server name.")
        }
        let version = self.login_revision(cwd, name)?;
        let (service, path, server, expected) = (
            self.clone(),
            cwd.to_owned(),
            name.to_owned(),
            version.clone(),
        );
        let lost_access = access.closed;
        access.closed = Box::pin(async move {
            // External config changes have no in-process notification. Only
            // check while a provider is waiting for a callback.
            let changed = async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    let (service, path, server) = (service.clone(), path.clone(), server.clone());
                    let current =
                        tokio::task::spawn_blocking(move || service.login_revision(&path, &server))
                            .await;
                    if !matches!(current, Ok(Ok(version)) if version == expected) {
                        break;
                    }
                }
            };
            tokio::select! {
                _ = lost_access => {}
                _ = changed => {}
            }
        });
        let response = self
            .probes
            .start_login(
                cwd,
                access,
                version.clone(),
                json!({"name":name,"timeoutSecs":600}),
                None,
            )
            .await?;
        if self.login_revision(cwd, name).ok().as_ref() != Some(&version) {
            self.recheck_logins();
            bail!("The server changed. Start sign-in again.");
        }
        Ok(json!({"authUrl":response["authorizationUrl"],"loginHandle": response["loginHandle"]}))
    }
    pub async fn logout(&self, cwd: &Path, name: &str) -> Result<()> {
        if !valid_name(name) {
            bail!("Invalid server name.")
        }
        self.probes.invalidate_login(None, name);
        self.cli
            .run_ok(&["mcp".into(), "logout".into(), name.into()], cwd, None)
            .await?;
        Ok(())
    }
    pub async fn test(
        &self,
        cwd: &Path,
        name: &str,
        config: &Value,
        editing: Option<(&str, &str)>,
    ) -> Result<McpServer> {
        if !valid_name(name) {
            bail!("Invalid server name.")
        }
        let prior = editing
            .map(|(scope, version)| self.checked_file(cwd, scope_for(scope)?, name, version))
            .transpose()?;
        let old = prior
            .as_ref()
            .and_then(|f| f.value.as_ref())
            .and_then(|v| v["mcp_servers"].get(name));
        let mut native = native_config(config, old)?;
        // Test the proposed command even when the saved registration is off.
        // Only the isolated test home gets the override.
        native["enabled"] = json!(true);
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
