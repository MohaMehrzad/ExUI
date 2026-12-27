//! Codex plugin and marketplace operations. Install and update use native
//! commands. Per-plugin preferences live in config.toml.

use super::CliValidator;
use super::settings::{PatchOp, Scope, SettingsStore};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::cli::{CliRunner, args};
use super::jobs::{CliJob, JobInfo, JobManager, JobStatus, OnDone};
use super::probe::ProbeManager;
use crate::claude::{RunState, SessionManager};

const INSTALL_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const LOCK: &str = "plugins";

#[derive(Clone)]
pub struct PluginService {
    cli: CliRunner,
    jobs: JobManager,
    sessions: SessionManager,
    probes: ProbeManager,
    home: PathBuf,
    settings: SettingsStore,
}

/// `name@marketplace` (or a bare name), without shell or flag tricks.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 200
        && !id.starts_with('-')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.@".contains(c))
}

fn valid_scope(scope: &str) -> bool {
    scope == "user"
}

fn normalize_catalog(mut catalog: Value) -> Result<Value> {
    // Installed-only versions may return a bare array.
    if catalog.is_array() {
        catalog = json!({"installed":catalog});
    }
    let installed = catalog
        .get_mut("installed")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| anyhow::anyhow!("Codex did not return an installed plugin list."))?;
    for plugin in installed {
        let id = plugin
            .get("pluginId")
            .or_else(|| plugin.get("id"))
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("Missing Codex plugin ID."))?
            .to_owned();
        plugin["id"] = json!(id);
        plugin["scope"] = json!("user");
    }
    if catalog["available"].is_null() {
        catalog["available"] = json!([]);
    } else if !catalog["available"].is_array() {
        bail!("Codex did not return an available plugin list.");
    }
    Ok(catalog)
}

impl PluginService {
    pub fn new(
        cli: CliRunner,
        jobs: JobManager,
        sessions: SessionManager,
        probes: ProbeManager,
        home: PathBuf,
        settings: SettingsStore,
    ) -> Self {
        Self {
            cli,
            jobs,
            sessions,
            probes,
            home,
            settings,
        }
    }

    /// `{installed: [...], available: [...]}`.
    pub async fn list(&self, with_available: bool) -> Result<Value> {
        let mut a = args(["plugin", "list", "--json"]);
        if with_available {
            a.push("--available".into());
        }
        normalize_catalog(self.cli.json(&a, &self.home).await?)
    }

    pub async fn marketplaces(&self) -> Result<Value> {
        let mut v: Value = self
            .cli
            .json(
                &args(["plugin", "marketplace", "list", "--json"]),
                &self.home,
            )
            .await?;
        if let Some(items) = v.get_mut("marketplaces") {
            v = items.take();
        }
        if let Some(items) = v.as_array_mut() {
            for item in items {
                if let Some(path) = item.get("root").cloned() {
                    item["path"] = path;
                }
            }
        }
        Ok(v)
    }

    pub async fn details(&self, id: &str) -> Result<String> {
        if !valid_id(id) {
            bail!("Unknown plugin.");
        }
        let list = self.list(true).await?;
        let plugin = super::probe::array(&list["installed"])
            .iter()
            .chain(super::probe::array(&list["available"]))
            .find(|p| p["id"] == id || p["pluginId"] == id)
            .ok_or_else(|| anyhow::anyhow!("Unknown plugin."))?;
        Ok(serde_json::to_string_pretty(plugin)?)
    }

    pub async fn config(&self, id: &str) -> Result<Value> {
        if !valid_id(id) {
            bail!("Invalid plugin name.")
        }
        let current = self.settings.read(Scope::User, None)?;
        Ok(current
            .value
            .and_then(|v| v["plugins"].get(id).cloned())
            .unwrap_or_else(|| json!({})))
    }

    pub async fn set_config(&self, id: &str, values: &Value) -> Result<Value> {
        if !valid_id(id) || !values.is_object() {
            bail!("Invalid plugin settings.")
        }
        let lock = self.cli.lock_for(LOCK);
        let _guard = lock.lock().await;
        let file = self.settings.read(Scope::User, None)?;
        let mut cfg = file
            .value
            .as_ref()
            .and_then(|v| v["plugins"].get(id).cloned())
            .unwrap_or_else(|| json!({}));
        let settings = cfg
            .as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("Invalid plugin configuration."))?;
        for (key, value) in values.as_object().into_iter().flatten() {
            if key != "enabled" || !value.is_boolean() {
                bail!("Only the enabled flag is supported for plugins.")
            }
            settings.insert(key.clone(), value.clone());
        }
        self.settings
            .patch(
                Scope::User,
                None,
                Some(&file.hash),
                &[PatchOp::Set {
                    path: format!("/plugins/{id}"),
                    value: cfg.clone(),
                }],
                &CliValidator {
                    probes: self.probes.clone(),
                },
            )
            .await?;
        Ok(cfg)
    }

    fn after_change(&self) -> OnDone {
        let sessions = self.sessions.clone();
        let probes = self.probes.clone();
        Box::new(move |info: JobInfo| {
            if info.status != JobStatus::Succeeded {
                return;
            }
            tokio::spawn(async move {
                probes.invalidate(None).await;
                reload_live_sessions(&sessions).await;
            });
        })
    }

    fn job(&self, kind: &str, title: &str, a: Vec<String>) -> JobInfo {
        self.jobs.spawn_cli(
            kind,
            title,
            a,
            self.home.clone(),
            Some(LOCK.into()),
            INSTALL_TIMEOUT,
            Some(self.after_change()),
        )
    }

    pub fn install(
        &self,
        id: &str,
        scope: &str,
        _accept_command: bool,
        request_id: Option<&str>,
    ) -> Result<JobInfo> {
        if !valid_id(id) || !valid_scope(scope) {
            bail!("Unknown plugin or scope.")
        }
        if request_id.is_some_and(|value| uuid::Uuid::parse_str(value).is_err()) {
            bail!("Invalid installation request ID.")
        }
        Ok(self.jobs.spawn(CliJob {
            kind: "plugin-install",
            title: &format!("Installing {id}"),
            args: args(["plugin", "add", id, "--json"]),
            cwd: self.home.clone(),
            lock: Some(LOCK.into()),
            timeout: INSTALL_TIMEOUT,
            on_done: Some(self.after_change()),
            install: Some((id, request_id)),
        }))
    }
    pub fn uninstall(&self, id: &str, scope: &str, keep_data: bool) -> Result<JobInfo> {
        if !valid_id(id) || !valid_scope(scope) || keep_data {
            bail!("Unsupported plugin removal options.")
        }
        Ok(self.job(
            "plugin-uninstall",
            &format!("Removing {id}"),
            args(["plugin", "remove", id, "--json"]),
        ))
    }
    pub fn update(&self, id: &str, scope: Option<&str>) -> Result<JobInfo> {
        if !valid_id(id) || scope.is_some_and(|s| !valid_scope(s)) {
            bail!("Unknown plugin or scope.")
        }
        Ok(self.job(
            "plugin-update",
            &format!("Installing current version of {id}"),
            args(["plugin", "add", id, "--json"]),
        ))
    }
    pub async fn set_enabled(&self, id: &str, scope: Option<&str>, enabled: bool) -> Result<()> {
        if scope.is_some_and(|s| !valid_scope(s)) {
            bail!("Unknown plugin scope.")
        }
        self.set_config(id, &json!({"enabled":enabled})).await?;
        Ok(())
    }

    pub fn add_marketplace(&self, source: &str) -> Result<JobInfo> {
        let s = source.trim();
        if s.is_empty()
            || s.len() > 500
            || s.starts_with('-')
            || s.chars().any(char::is_control)
            || (s.contains("://")
                && (s.contains('?')
                    || s.split_once("://").is_some_and(|(_, host)| {
                        host.split('/').next().is_some_and(|authority| {
                            authority.contains('@') && !s.starts_with("ssh://git@")
                        })
                    })))
        {
            bail!("Enter a GitHub repo (owner/repo), a git URL or a local path.");
        }
        Ok(self.job(
            "marketplace-add",
            &format!("Adding marketplace {s}"),
            vec![
                "plugin".into(),
                "marketplace".into(),
                "add".into(),
                s.into(),
                "--json".into(),
            ],
        ))
    }

    pub fn update_marketplace(&self, name: Option<&str>) -> Result<JobInfo> {
        let mut a = vec!["plugin".into(), "marketplace".into(), "upgrade".into()];
        if let Some(n) = name {
            if !valid_id(n) {
                bail!("Unknown marketplace.");
            }
            a.push(n.into());
        }
        a.push("--json".into());
        Ok(self.job(
            "marketplace-update",
            &format!("Updating {}", name.unwrap_or("marketplaces")),
            a,
        ))
    }

    pub async fn remove_marketplace(&self, name: &str) -> Result<()> {
        if !valid_id(name) {
            bail!("Unknown marketplace.");
        }
        let lock = self.cli.lock_for(LOCK);
        let _g = lock.lock().await;
        self.cli
            .run_ok(
                &[
                    "plugin".into(),
                    "marketplace".into(),
                    "remove".into(),
                    name.into(),
                    "--json".into(),
                ],
                &self.home,
                None,
            )
            .await?;
        Ok(())
    }
}

/// Asks idle live sessions to pick up plugin/skill changes (busy ones keep running).
pub async fn reload_live_sessions(sessions: &SessionManager) {
    for status in sessions.statuses() {
        if status.state != RunState::Idle {
            continue;
        }
        if let Some(live) = sessions.get(&status.session_id) {
            let _ = live
                .request("reload_plugins", json!({"refuse_if_busy": true}))
                .await;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn plugin_lists_accept_both_envelopes_and_reject_malformed_results() {
        use serde_json::json;
        for raw in [
            json!([{"id":"reviewer@local"}]),
            json!({"installed":[{"pluginId":"reviewer@local"}]}),
        ] {
            let catalog = super::normalize_catalog(raw).unwrap();
            assert_eq!(catalog["installed"][0]["id"], "reviewer@local");
            assert_eq!(catalog["available"], json!([]));
        }
        for raw in [
            json!(42),
            json!([0]),
            json!({"installed":null}),
            json!({"installed":[],"available":false}),
        ] {
            assert!(super::normalize_catalog(raw).is_err());
        }
    }

    #[test]
    fn plugin_ids_are_safe() {
        assert!(super::valid_id("figma@example-marketplace"));
        assert!(!super::valid_id("--help"));
        assert!(!super::valid_id("x; rm -rf ~"));
    }
}
