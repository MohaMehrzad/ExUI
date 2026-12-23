use super::{Providers, Transport};
use crate::control::cli::strip_ansi;
use anyhow::{Result, ensure};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use ts_rs::TS;

#[derive(Clone, Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GoogleModel {
    pub value: String,
    pub display_name: String,
}

#[derive(Clone, Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct QuotaWindow {
    pub name: String,
    pub remaining: u8,
    pub reset: Option<String>,
}

#[derive(Clone, Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AntigravityCatalog {
    /// Missing CLI and a temporarily failing model lookup are distinct.
    pub installed: bool,
    pub models: Vec<GoogleModel>,
    // Keep the original Gemini field separate from Antigravity's partner quota.
    pub limits: Vec<QuotaWindow>,
    pub claude_limits: Vec<QuotaWindow>,
    pub error: Option<String>,
}

// Native orchestrators can launch hidden workers. ExUI schedules only direct routes.
pub(super) fn direct_google(id: &str) -> bool {
    Transport::for_model(id) == Some(Transport::Antigravity)
        && !id.starts_with("gemini-pro-orchestrator")
        && !id
            .split(['-', '_', '.'])
            .any(|part| part.eq_ignore_ascii_case("orchestrator"))
}

pub(super) fn validate_google_models<I>(rows: I) -> Result<Vec<GoogleModel>>
where
    I: IntoIterator<Item = (String, String)>,
{
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    for (id, label) in rows {
        let label = label.trim();
        if !direct_google(&id)
            || label.is_empty()
            || label.len() > 140
            || label.contains(char::is_control)
            || !seen.insert(id.clone())
        {
            continue;
        }
        models.push(GoogleModel {
            value: id,
            display_name: label.to_owned(),
        });
        ensure!(
            models.len() <= 100,
            "Antigravity sent an unexpected model catalog."
        );
    }
    ensure!(
        !models.is_empty(),
        "No supported Antigravity models were reported. Run agy login on the Mac and refresh."
    );
    Ok(models)
}

fn google_models(raw: &str) -> Result<Vec<GoogleModel>> {
    let rows = strip_ansi(raw)
        .lines()
        .filter_map(|line| {
            let (id, label) = line.trim().split_once(char::is_whitespace)?;
            Some((id.to_owned(), label.to_owned()))
        })
        .collect::<Vec<_>>();
    validate_google_models(rows)
}

// Picker preview only. Never use a saved model list for dispatch, quota or
// authorization. Store only validated IDs and public display names.
impl AntigravityCatalog {
    pub fn preview(dir: &Path) -> Result<Self> {
        let file = dir.join("antigravity-models.tsv");
        let metadata = std::fs::symlink_metadata(&file)?;
        ensure!(
            metadata.is_file() && metadata.len() <= 256 * 1024,
            "Invalid model preview."
        );
        Ok(Self {
            installed: true,
            models: google_models(&std::fs::read_to_string(file)?)?,
            limits: vec![],
            claude_limits: vec![],
            error: None,
        })
    }

    pub fn save_preview(&self, dir: &Path) -> Result<()> {
        if self.error.is_some() || self.models.is_empty() {
            return Ok(());
        }
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        for model in &self.models {
            writeln!(file, "{}\t{}", model.value, model.display_name)?;
        }
        file.persist(dir.join("antigravity-models.tsv"))?;
        Ok(())
    }
}

fn windows(response: &str, groups: &[&str]) -> Vec<QuotaWindow> {
    response
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let group = parts.next()?.trim();
            if !groups.iter().any(|name| group.eq_ignore_ascii_case(name)) {
                return None;
            }
            let name = parts.next()?.trim().strip_suffix(" Limit Remaining")?;
            if name.is_empty()
                || name.len() > 35
                || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ')
            {
                return None;
            }
            let remaining = parts.next()?.trim().strip_suffix('%')?.parse::<u8>().ok()?;
            if remaining > 100 {
                return None;
            }
            let reset = parts
                .next()
                .filter(|s| {
                    s.len() <= 35
                        && s.contains('T')
                        && s.bytes()
                            .all(|c| c.is_ascii_digit() || b"T-:.Z+".contains(&c))
                })
                .map(str::to_owned);
            Some(QuotaWindow {
                name: name.into(),
                remaining,
                reset,
            })
        })
        .take(8)
        .collect()
}

fn quota(raw: &str) -> (Vec<QuotaWindow>, Vec<QuotaWindow>) {
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return Default::default();
    };
    if v["status"] != "SUCCESS" {
        return Default::default();
    }
    let response = v["response"].as_str().unwrap_or_default();
    (
        windows(response, &["Gemini Models"]),
        windows(response, &["Claude and GPT models", "Claude models"]),
    )
}

impl Providers {
    pub(super) async fn google_models(&self) -> Result<Vec<GoogleModel>> {
        let first = match self.probe_with_timeout(&["models"], 12).await {
            Ok(raw) => google_models(&raw),
            Err(err) => Err(err),
        };
        let err = match first {
            Ok(models) => return Ok(models),
            Err(err) => err,
        };
        if super::providers::failure_kind(&err) == super::providers::FailureKind::Unavailable {
            return Err(err);
        }
        // `agy models` can stall on backend 503s while `agy acp` returns the
        // same live catalog via session/new. Fall back before retrying once.
        match self.probe_models_via_acp().await {
            Ok(models) => {
                self.mark_acp_preferred();
                return Ok(models);
            }
            Err(acp_err)
                if super::providers::failure_kind(&acp_err)
                    == super::providers::FailureKind::Unavailable =>
            {
                return Err(acp_err);
            }
            Err(_) => {}
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        google_models(&self.probe_with_timeout(&["models"], 30).await?)
    }

    pub(super) async fn google_usage(&self) -> (Vec<QuotaWindow>, Vec<QuotaWindow>) {
        // Live `agy usage --json` often takes ~6.5 s; allow 10 s and one quick retry.
        for attempt in 0..2 {
            let reading = tokio::time::timeout(
                std::time::Duration::from_secs(10),
                self.probe(&["usage", "--json"]),
            )
            .await;
            match reading {
                Ok(Ok(raw)) => return quota(&raw),
                Ok(Err(e))
                    if super::providers::failure_kind(&e)
                        == super::providers::FailureKind::Unavailable =>
                {
                    return Default::default();
                }
                _ if attempt == 0 => {
                    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                }
                _ => break,
            }
        }
        Default::default()
    }

    pub(crate) async fn catalog(&self) -> AntigravityCatalog {
        let (models, (limits, claude_limits)) =
            tokio::join!(self.google_models(), self.google_usage());
        let (models, error) = match models {
            Ok(models) => (models, None),
            Err(e) => (vec![], Some(e.to_string())),
        };
        AntigravityCatalog {
            installed: self.has_antigravity(),
            models,
            limits,
            claude_limits,
            error,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn preview_keeps_only_direct_labels_and_survives_failed_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("antigravity-models.tsv");
        std::fs::write(
            &file,
            "gemini-4-neon-xhigh\tNeon XHigh\ngemini-pro-orchestrator\tNested\n",
        )
        .unwrap();
        let mut preview = AntigravityCatalog::preview(dir.path()).unwrap();
        assert_eq!(preview.models.len(), 1);
        preview.save_preview(dir.path()).unwrap();
        preview.error = Some("unavailable".into());
        preview.models.clear();
        preview.save_preview(dir.path()).unwrap();
        assert_eq!(
            std::fs::read_to_string(file).unwrap(),
            "gemini-4-neon-xhigh\tNeon XHigh\n"
        );
    }

    #[test]
    fn discovers_supported_antigravity_models_and_deduplicates() {
        let models = google_models(concat!(
            "Fetching available models...\ngemini-4-neon-xhigh\tGemini Neon (XHigh)\n",
            "claude-opus\tMissing version\ngemini-4-neon-xhigh  duplicate\n",
            "gemini-pro-orchestrator-neon\tOrchestrator (Neon)\ngemini-test;echo\tBad\n",
            "claude-opus-5-5-high\tClaude Opus 5.5 (High)\nclaude-opus-5-5-high\tduplicate\n",
            "claude-sonnet-5-5-medium\tClaude Sonnet 5.5 (Medium)\n",
            "gpt-6.3-astra\tWrong account\nclaude-test\tUnsupported\n",
        ))
        .unwrap();
        assert_eq!(models.len(), 3);
        assert!(google_models("gemini-pro-orchestrator\tOrchestrator (Carbon)").is_err());
        assert_eq!(models[0].value, super::super::NEON);
        assert_eq!(models[0].display_name, "Gemini Neon (XHigh)");
        assert_eq!(models[1].value, "claude-opus-5-5-high");
        assert_eq!(models[2].display_name, "Claude Sonnet 5.5 (Medium)");
        assert!(google_models("authentication required").is_err());
        assert!(google_models("claude-sonnet-5-5-low\tClaude Sonnet 5.5 (Low)").is_ok());
    }

    #[test]
    fn usage_separates_google_quota_groups_and_rejects_invalid_windows() {
        let data = json!({"status":"SUCCESS","response":concat!(
            "Gemini Models\tWeekly Limit Remaining\t99%\t2026-12-29T13:40:02Z\n",
            "Gemini Models\tFive Hour Limit Remaining\t101%\t\n",
            "Claude and GPT models\tWeekly Limit Remaining\t76%\t\n",
            "Claude and GPT models\tFive Hour Limit Remaining\t0%\t\n",
            "GPT models\tFive Hour Limit Remaining\t25%\t\n",
        )});
        let (q, partner) = quota(&data.to_string());
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].remaining, 99);
        assert_eq!(q[0].name, "Weekly");
        assert_eq!(partner.len(), 2);
        assert_eq!(partner[0].remaining, 76);
        assert_eq!(partner[1].remaining, 0);
        assert_eq!(partner[1].name, "Five Hour");
        let standalone =
            json!({"status":"SUCCESS","response":"Claude Models\tWeekly Limit Remaining\t34%"});
        let (gemini, claude) = quota(&standalone.to_string());
        assert!(gemini.is_empty());
        assert_eq!(claude[0].remaining, 34);
        for raw in [
            "{}",
            "invalid",
            r#"{"status":"ERROR","response":"Claude models\tWeekly Limit Remaining\t34%"}"#,
        ] {
            let (gemini, claude) = quota(raw);
            assert!(gemini.is_empty() && claude.is_empty());
        }
    }
}
