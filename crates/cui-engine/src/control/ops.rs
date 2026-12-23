//! Codex maintenance and account operations.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use serde::Serialize;

use ts_rs::TS;

use super::cli::{CliRunner, args};
use super::jobs::{JobInfo, JobManager};

#[derive(Clone)]
pub struct Ops {
    cli: CliRunner,
    jobs: JobManager,
    home: PathBuf,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UsageRow {
    pub key: String,
    pub cost_usd: f64,
    #[ts(type = "number")]
    pub sessions: i64,
    #[ts(type = "number")]
    pub tokens: i64,
}

impl Ops {
    pub fn new(cli: CliRunner, jobs: JobManager, home: PathBuf) -> Self {
        Self { cli, jobs, home }
    }

    pub async fn logout(&self) -> Result<()> {
        self.cli.run_ok(&args(["logout"]), &self.home, None).await?;
        Ok(())
    }

    pub fn update_cli(&self) -> JobInfo {
        self.jobs.spawn_cli(
            "cli-update",
            "Updating Codex",
            args(["update"]),
            self.home.clone(),
            Some("cli".into()),
            Duration::from_secs(10 * 60),
            None,
        )
    }

    pub fn doctor(&self) -> JobInfo {
        self.jobs.spawn_cli(
            "doctor",
            "Checking Codex",
            args(["doctor", "--summary", "--no-color"]),
            self.home.clone(),
            None,
            Duration::from_secs(120),
            None,
        )
    }
}
