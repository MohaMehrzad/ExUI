//! Codex Control Center, configuration, extensions, account and diagnostics.

pub mod cli;
pub mod compat;
pub mod jobs;
pub mod mcp;
pub mod ops;
pub mod plugins;
pub mod probe;
pub mod resources;
pub mod settings;
pub(crate) mod usage;

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use probe::ProbeManager;
use settings::Validator;

/// Ask the installed Codex parser to check the exact candidate file. The temporary
/// home has no auth state or project trust. No app-server session or turn is started.
pub struct CliValidator {
    pub probes: ProbeManager,
}

#[async_trait]
impl Validator for CliValidator {
    async fn validate(&self, candidate: &Value) -> Result<bool, String> {
        let text =
            toml_edit::ser::to_string(candidate).map_err(|_| "Invalid TOML value".to_owned())?;
        self.validate_text(candidate, &text).await
    }
    async fn validate_text(&self, _candidate: &Value, text: &str) -> Result<bool, String> {
        let scratch = tempfile::tempdir().map_err(|e| e.to_string())?;
        settings::write_atomic(&scratch.path().join("config.toml"), text.as_bytes())
            .map_err(|e| e.to_string())?;
        let mut cmd = self
            .probes
            .cli
            .command(
                &cli::args(["app-server", "--print-startup-config"]),
                scratch.path(),
            )
            .map_err(|e| e.to_string())?;
        cmd.env("CODEX_HOME", scratch.path())
            .stdin(std::process::Stdio::null());
        let out = tokio::time::timeout(std::time::Duration::from_secs(15), cmd.output())
            .await
            .map_err(|_| "Codex configuration check timed out.".to_owned())?
            .map_err(|e| e.to_string())?;
        let report: Value = serde_json::from_slice(&out.stdout)
            .map_err(|_| "Codex could not validate this file.".to_owned())?;
        if out.status.success() && report["appServerVersion"].is_string() {
            return Ok(true);
        }
        let line = report["error"]["data"]["line"].as_u64();
        let at = line.map(|l| format!(" on line {l}")).unwrap_or_default();
        let field = line
            .and_then(|l| text.lines().nth(l.saturating_sub(1) as usize))
            .and_then(|s| s.split_once('='))
            .map(|(k, _)| k.trim())
            .filter(|k| k.len() < 60 && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            .map(|k| format!(" for {k}"))
            .unwrap_or_default();
        Err(format!(
            "Invalid setting{field}{at}. Check the value and its type."
        ))
    }
}

/// Shared handles for the API layer.
#[derive(Clone)]
pub struct Control {
    pub probes: ProbeManager,
    pub cli: cli::CliRunner,
    pub jobs: jobs::JobManager,
    pub settings: settings::SettingsStore,
    pub resources: resources::ResourceFiles,
    pub mcp: mcp::McpService,
    pub plugins: plugins::PluginService,
    pub ops: ops::Ops,
    pub validator: Arc<CliValidator>,
    pub compat: compat::CompatChecker,
}
