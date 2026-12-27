//! Check the app-server response shapes against the installed CLI version.
//! No prompts, plugin installs or MCP discovery are performed.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::probe::ProbeManager;

use crate::store::{Db, now_ms};

const KV_PREFIX: &str = "cli.compat.";
/// Whole check, including starting the probe.
const CHECK_TIMEOUT: Duration = Duration::from_secs(45);
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CompatReport {
    pub version: String,
    pub compatible: bool,
    /// Plain-language names of the features whose replies changed.
    pub problems: Vec<String>,
    pub checked_at: i64,
}

fn problems(replies: &BTreeMap<&str, Value>) -> Vec<String> {
    let mut errors = Vec::new();
    for (name, key) in [
        ("Settings", "config"),
        ("Hooks", "data"),
        ("Model list", "data"),
        ("Account", "requiresOpenaiAuth"),
    ] {
        let ok = replies.get(name).is_some_and(|reply| match key {
            "config" => reply[key].is_object(),
            "data" => reply[key].is_array(),
            _ => reply[key].is_boolean(),
        });
        if !ok {
            errors.push(name.to_owned());
        }
    }
    errors
}
#[derive(Default)]
struct State {
    /// Last CLI version seen; a change means existing probes run an old binary.
    last_version: Option<String>,
}

#[derive(Clone)]
pub struct CompatChecker {
    probes: ProbeManager,
    db: Db,
    state: Arc<Mutex<State>>,
}

impl CompatChecker {
    pub fn new(probes: ProbeManager, db: Db) -> Self {
        Self {
            probes,
            db,
            state: Arc::new(Mutex::new(State::default())),
        }
    }

    pub async fn cached(&self, version: &str) -> Option<CompatReport> {
        let raw = self
            .db
            .kv_get(&format!("{KV_PREFIX}{version}"))
            .await
            .ok()??;
        // Older releases cached RPC rejections as incompatible. Reuse only
        // confirmed passes, so Re-check always retries a warning.
        serde_json::from_str::<CompatReport>(&raw)
            .ok()
            .filter(|r| r.version == version && r.compatible && r.problems.is_empty())
    }

    /// The verdict for `version`: cached, or checked now (one check at a time).
    /// Err = the check couldn't run (not cached, so it's retried next time).
    pub async fn verdict(&self, version: &str) -> Result<CompatReport, String> {
        let mut state = self.state.lock().await;
        if state.last_version.as_deref() != Some(version) {
            if state.last_version.is_some() {
                // Codex updated while we were running: drop probes still on the old binary.
                self.probes.invalidate(None).await;
            }
            state.last_version = Some(version.to_owned());
        }
        if let Some(report) = self.cached(version).await {
            return Ok(report);
        }
        let report = tokio::time::timeout(CHECK_TIMEOUT, self.run(version))
            .await
            .map_err(|_| "the check took too long".to_owned())??;
        if report.compatible
            && let Ok(raw) = serde_json::to_string(&report)
            && let Err(e) = self.db.kv_set(&format!("{KV_PREFIX}{version}"), &raw).await
        {
            tracing::warn!(error = %e, "couldn't store the compatibility verdict");
        }
        if !report.compatible {
            tracing::warn!(version, problems = ?report.problems, "Codex version changed replies ExUI relies on");
        }
        Ok(report)
    }

    async fn run(&self, version: &str) -> Result<CompatReport, String> {
        let mut replies = BTreeMap::new();
        for (name, method, params) in [
            ("Settings", "config/read", json!({"includeLayers":true})),
            ("Hooks", "hooks/list", json!({})),
            ("Model list", "model/list", json!({"limit":100})),
            ("Account", "account/read", json!({"refreshToken":false})),
        ] {
            match self
                .probes
                .rpc(self.probes.neutral_cwd(), method, params, None)
                .await
            {
                Ok(v) => {
                    replies.insert(name, v);
                }
                Err(
                    super::probe::ProbeError::Unsupported(rejected)
                    | super::probe::ProbeError::InvalidShape(rejected),
                ) if rejected == method => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        let problems = problems(&replies);
        Ok(CompatReport {
            version: version.to_owned(),
            compatible: problems.is_empty(),
            problems,
            checked_at: now_ms(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_shapes_are_checked() {
        let mut replies = BTreeMap::from([
            ("Settings", json!({"config":{}})),
            ("Hooks", json!({"data":[]})),
            ("Model list", json!({"data":[]})),
            ("Account", json!({"requiresOpenaiAuth":true})),
        ]);
        assert!(problems(&replies).is_empty());
        replies.insert("Hooks", json!({"hooks":[]}));
        replies.remove("Settings");
        assert_eq!(problems(&replies), ["Settings", "Hooks"]);
    }
}
