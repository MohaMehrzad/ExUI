//! Long-running CLI operations (plugin install/update, marketplace updates, `codex update`,
//! and diagnostics) with cancellation and a bounded progress log.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::StreamExt;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::{broadcast, oneshot};
use tokio_util::codec::{FramedRead, LinesCodec};
use ts_rs::TS;

use super::cli::{CliRunner, last_json, strip_ansi};
use crate::store::now_ms;

const MAX_LOG_LINES: usize = 400;
const MAX_LOG_LINE_BYTES: usize = 2048;
const MAX_RESULT_BYTES: usize = 4 * 1024 * 1024;
const KEEP_FINISHED: usize = 30;

#[derive(Debug, Clone, Copy, Serialize, TS, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum JobStatus {
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct JobInfo {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub status: JobStatus,
    pub log: Vec<String>,
    #[ts(type = "unknown")]
    pub result: Option<Value>,
    pub error: Option<String>,
    #[ts(type = "number")]
    pub started_at: i64,
    #[ts(type = "number | null")]
    pub finished_at: Option<i64>,
}

struct JobState {
    info: Mutex<JobInfo>,
    cancel: Mutex<Option<oneshot::Sender<()>>>,
}

pub type OnDone = Box<dyn FnOnce(JobInfo) + Send + 'static>;

#[derive(Clone)]
pub struct JobManager {
    cli: CliRunner,
    jobs: Arc<Mutex<HashMap<String, Arc<JobState>>>>,
    order: Arc<Mutex<VecDeque<String>>>,
    tx: broadcast::Sender<JobInfo>,
}

impl JobManager {
    pub fn new(cli: CliRunner) -> Self {
        let (tx, _) = broadcast::channel(256);
        Self {
            cli,
            jobs: Arc::new(Mutex::new(HashMap::new())),
            order: Arc::new(Mutex::new(VecDeque::new())),
            tx,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<JobInfo> {
        self.tx.subscribe()
    }

    /// Includes jobs waiting for another operation's lock. Avoid cloning
    /// their progress logs and results on each update poll.
    pub fn idle_for_update(&self) -> bool {
        self.jobs.lock().is_ok_and(|jobs| {
            jobs.values().all(|j| {
                j.info
                    .lock()
                    .is_ok_and(|info| info.status != JobStatus::Running)
            })
        })
    }

    pub fn list(&self) -> Vec<JobInfo> {
        let jobs = self.jobs.lock().unwrap_or_else(|p| p.into_inner());
        let order = self.order.lock().unwrap_or_else(|p| p.into_inner());
        order
            .iter()
            .rev()
            .filter_map(|id| jobs.get(id))
            .map(|j| j.info.lock().unwrap_or_else(|p| p.into_inner()).clone())
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<JobInfo> {
        self.jobs
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(id)
            .map(|j| j.info.lock().unwrap_or_else(|p| p.into_inner()).clone())
    }

    pub fn cancel(&self, id: &str) -> bool {
        let job = self
            .jobs
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(id)
            .cloned();
        match job.and_then(|j| j.cancel.lock().unwrap_or_else(|p| p.into_inner()).take()) {
            Some(tx) => tx.send(()).is_ok(),
            None => false,
        }
    }

    fn publish(&self, state: &JobState) {
        let info = state.info.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let _ = self.tx.send(info);
    }

    /// Runs `codex <args>` as a job. `lock` serialises jobs that touch the same target.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_cli(
        &self,
        kind: &str,
        title: &str,
        args: Vec<String>,
        cwd: PathBuf,
        lock: Option<String>,
        timeout: Duration,
        on_done: Option<OnDone>,
    ) -> JobInfo {
        let id = uuid::Uuid::new_v4().to_string();
        let (cancel_tx, cancel_rx) = oneshot::channel();
        let state = Arc::new(JobState {
            info: Mutex::new(JobInfo {
                id: id.clone(),
                kind: kind.into(),
                title: title.into(),
                status: JobStatus::Running,
                log: Vec::new(),
                result: None,
                error: None,
                started_at: now_ms(),
                finished_at: None,
            }),
            cancel: Mutex::new(Some(cancel_tx)),
        });
        {
            let mut jobs = self.jobs.lock().unwrap_or_else(|p| p.into_inner());
            let mut order = self.order.lock().unwrap_or_else(|p| p.into_inner());
            jobs.insert(id.clone(), state.clone());
            order.push_back(id.clone());
            while order.len() > KEEP_FINISHED {
                let oldest = order.front().cloned();
                let done = oldest.as_ref().and_then(|o| jobs.get(o)).is_some_and(|j| {
                    j.info.lock().unwrap_or_else(|p| p.into_inner()).status != JobStatus::Running
                });
                if !done {
                    break;
                }
                if let Some(o) = order.pop_front() {
                    jobs.remove(&o);
                }
            }
        }
        let info = state.info.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let _ = self.tx.send(info.clone());
        let this = self.clone();
        tokio::spawn(async move {
            let guard = lock.map(|k| this.cli.lock_for(&k));
            // A cancelled job must never start its subprocess after another job
            // releases the same target lock. Cancellation wins a simultaneous wake.
            let outcome = tokio::select! {
                biased;
                _ = cancel_rx => Err(JobEnd::Cancelled),
                outcome = async {
                    let _held = match &guard {
                        Some(g) => Some(g.lock().await),
                        None => None,
                    };
                    this.run(&state, &args, &cwd, timeout).await
                } => outcome,
            };
            let final_info = {
                let mut info = state.info.lock().unwrap_or_else(|p| p.into_inner());
                info.finished_at = Some(now_ms());
                match outcome {
                    Ok(result) => {
                        info.status = JobStatus::Succeeded;
                        info.result = result;
                    }
                    Err(JobEnd::Cancelled) => info.status = JobStatus::Cancelled,
                    Err(JobEnd::Failed(e)) => {
                        info.status = JobStatus::Failed;
                        info.error = Some(e);
                    }
                }
                info.clone()
            };
            this.publish(&state);
            if let Some(cb) = on_done {
                cb(final_info);
            }
        });
        info
    }

    async fn run(
        &self,
        state: &Arc<JobState>,
        args: &[String],
        cwd: &std::path::Path,
        timeout: Duration,
    ) -> Result<Option<Value>, JobEnd> {
        let mut cmd = self
            .cli
            .command(args, cwd)
            .map_err(|e| JobEnd::Failed(e.to_string()))?;
        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = cmd
            .spawn()
            .map_err(|e| JobEnd::Failed(format!("failed to start: {e}")))?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let collected = Arc::new(Mutex::new(String::new()));
        let pump = |pipe: Option<Box<dyn tokio::io::AsyncRead + Unpin + Send>>, keep: bool| {
            let state = state.clone();
            let this = self.clone();
            let collected = collected.clone();
            async move {
                let Some(pipe) = pipe else {
                    return Ok::<_, std::io::Error>(());
                };
                let mut lines =
                    FramedRead::new(pipe, LinesCodec::new_with_max_length(MAX_RESULT_BYTES));
                while let Some(line) = lines.next().await {
                    let mut clean = strip_ansi(&line.map_err(std::io::Error::other)?);
                    if keep {
                        let mut c = collected.lock().unwrap_or_else(|p| p.into_inner());
                        if c.len() + clean.len() + 1 > MAX_RESULT_BYTES {
                            c.clear();
                        }
                        c.push_str(&clean);
                        c.push('\n');
                    }
                    if clean.trim().is_empty() {
                        continue;
                    }
                    if clean.len() > MAX_LOG_LINE_BYTES {
                        clean.truncate(clean.floor_char_boundary(MAX_LOG_LINE_BYTES));
                        clean.push('…');
                        clean.shrink_to_fit();
                    }
                    {
                        let mut info = state.info.lock().unwrap_or_else(|p| p.into_inner());
                        info.log.push(clean);
                        let overflow = info.log.len().saturating_sub(MAX_LOG_LINES);
                        info.log.drain(..overflow);
                    }
                    this.publish(&state);
                }
                Ok(())
            }
        };
        let out_task = pump(
            stdout.map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
            true,
        );
        let err_task = pump(
            stderr.map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
            false,
        );
        let wait = async {
            tokio::try_join!(out_task, err_task)?;
            child.wait().await
        };
        let status = tokio::time::timeout(timeout, wait)
            .await
            .map_err(|_| JobEnd::Failed(format!("Timed out after {} s.", timeout.as_secs())))?
            .map_err(|e| JobEnd::Failed(e.to_string()))?;
        let stdout = collected.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let result = last_json(&stdout);
        if status.success() {
            Ok(result)
        } else {
            let log_tail = state
                .info
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .log
                .iter()
                .rev()
                .take(6)
                .rev()
                .cloned()
                .collect::<Vec<_>>()
                .join("\n");
            let msg = result
                .as_ref()
                .and_then(|r| r.get("error").and_then(Value::as_str).map(str::to_owned))
                .unwrap_or(log_tail);
            Err(JobEnd::Failed(if msg.is_empty() {
                "The command failed.".into()
            } else {
                msg
            }))
        }
    }
}

enum JobEnd {
    Cancelled,
    Failed(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SessionManager, env::EnvSnapshot, locks::SessionLocks, store::Db};

    #[tokio::test]
    async fn queued_cancellation_never_starts_the_command() {
        let temp = tempfile::tempdir().unwrap();
        let env = EnvSnapshot {
            vars: Default::default(),
            source: "test".into(),
            captured_at_ms: 0,
        };
        let cli = CliRunner::new(SessionManager::new(
            Db::open_memory("").unwrap(),
            env,
            Some("/usr/bin/touch".into()),
            SessionLocks::default(),
        ));
        let target = cli.lock_for("example");
        let held = target.lock().await;
        let jobs = JobManager::new(cli);
        let mut updates = jobs.subscribe();
        let job = jobs.spawn_cli(
            "test",
            "test",
            vec!["file".into()],
            temp.path().to_owned(),
            Some("example".into()),
            Duration::from_secs(5),
            None,
        );
        tokio::task::yield_now().await;
        assert!(!jobs.idle_for_update());
        assert!(jobs.cancel(&job.id));
        tokio::time::timeout(Duration::from_secs(2), async {
            while updates.recv().await.unwrap().status == JobStatus::Running {}
        })
        .await
        .unwrap();
        assert_eq!(jobs.get(&job.id).unwrap().status, JobStatus::Cancelled);
        assert!(jobs.idle_for_update());
        drop(held);
        assert!(!temp.path().join("file").exists());
    }
}
