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
    /// Identifies the install independently of the order of HTTP and socket replies.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub plugin_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub request_id: Option<String>,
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

pub(super) struct CliJob<'a> {
    pub kind: &'a str,
    pub title: &'a str,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub lock: Option<String>,
    pub timeout: Duration,
    pub on_done: Option<OnDone>,
    pub install: Option<(&'a str, Option<&'a str>)>,
}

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
        self.spawn(CliJob {
            kind,
            title,
            args,
            cwd,
            lock,
            timeout,
            on_done,
            install: None,
        })
    }

    pub(super) fn spawn(&self, job: CliJob<'_>) -> JobInfo {
        let CliJob {
            kind,
            title,
            args,
            cwd,
            lock,
            timeout,
            on_done,
            install,
        } = job;
        let id = uuid::Uuid::new_v4().to_string();
        let (cancel_tx, mut cancel_rx) = oneshot::channel();
        let state = Arc::new(JobState {
            info: Mutex::new(JobInfo {
                id: id.clone(),
                kind: kind.into(),
                plugin_id: install.map(|(plugin, _)| plugin.to_owned()),
                request_id: install.and_then(|(_, token)| token.map(str::to_owned)),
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
            // Compare and reserve under one lock. A lost response must not
            // enqueue the same operation twice, even from two tabs.
            if let Some((plugin, token)) = install {
                let mut running = None;
                for existing in jobs.values() {
                    let current = existing.info.lock().unwrap_or_else(|p| p.into_inner());
                    if current.plugin_id.as_deref() != Some(plugin) {
                        continue;
                    }
                    // A repeated request always resolves to its own entry,
                    // even if another tab has since started a retry.
                    if token.is_some() && current.request_id.as_deref() == token {
                        return current.clone();
                    }
                    if current.status == JobStatus::Running {
                        running = Some(current.clone());
                    }
                }
                if let Some(current) = running {
                    return current;
                }
            }
            jobs.insert(id.clone(), state.clone());
            order.push_back(id.clone());
            let mut finished = 0;
            for i in (0..order.len()).rev() {
                let old = &order[i];
                if jobs.get(old).is_some_and(|j| {
                    j.info.lock().unwrap_or_else(|p| p.into_inner()).status != JobStatus::Running
                }) {
                    finished += 1;
                    if finished > KEEP_FINISHED {
                        jobs.remove(old);
                        order.remove(i);
                    }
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
            let outcome = async {
                let _held = tokio::select! {
                    biased;
                    _ = &mut cancel_rx => return Err(JobEnd::Cancelled),
                    held = async {
                        match &guard {
                            Some(g) => Some(g.lock().await),
                            None => None,
                        }
                    } => held,
                };
                this.run(&state, &args, &cwd, timeout, cancel_rx).await
            }
            .await;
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
        mut cancel: oneshot::Receiver<()>,
    ) -> Result<Option<Value>, JobEnd> {
        let mut cmd = self
            .cli
            .command(args, cwd)
            .map_err(|e| JobEnd::Failed(e.to_string()))?;
        if cancel.try_recv().is_ok() {
            return Err(JobEnd::Cancelled);
        }
        cmd.process_group(0)
            .stdin(std::process::Stdio::null())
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
        let outcome = tokio::select! {
            biased;
            result = tokio::time::timeout(timeout, wait) => match result {
                Ok(status) => status.map_err(|e| JobEnd::Failed(e.to_string())),
                Err(_) => Err(JobEnd::Failed(format!("Timed out after {} s.", timeout.as_secs()))),
            },
            _ = cancel => Err(JobEnd::Cancelled),
        };
        // Retain the target lock until the installer and its process group
        // have been stopped. Killing just the CLI leaves child installers alive.
        if outcome.is_err()
            && let Some(pid) = child.id()
        {
            crate::procutil::signal_group(pid as i32, libc::SIGKILL);
            child
                .wait()
                .await
                .map_err(|e| JobEnd::Failed(format!("Failed to stop command: {e}")))?;
        }
        let status = outcome?;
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
    async fn running_cancellation_and_timeout_also_stop_the_worker() {
        for cancel in [true, false] {
            let temp = tempfile::tempdir().unwrap();
            let cli = CliRunner::new(SessionManager::new(
                Db::open_memory("").unwrap(),
                EnvSnapshot {
                    vars: Default::default(),
                    source: "test".into(),
                    captured_at_ms: 0,
                },
                Some("/bin/sh".into()),
                SessionLocks::default(),
            ));
            let jobs = JobManager::new(cli);
            let mut updates = jobs.subscribe();
            let job = jobs.spawn_cli(
                "test",
                "test",
                vec![
                    "-c".into(),
                    "(/bin/sleep 2 && /usr/bin/touch leaked) & echo $! > worker; echo ready; wait"
                        .into(),
                ],
                temp.path().to_owned(),
                Some("example".into()),
                if cancel {
                    Duration::from_secs(5)
                } else {
                    Duration::from_secs(1)
                },
                None,
            );
            tokio::time::timeout(Duration::from_secs(5), async {
                while updates.recv().await.unwrap().log.is_empty() {}
                let pid = std::fs::read_to_string(temp.path().join("worker"))
                    .unwrap()
                    .trim()
                    .parse()
                    .unwrap();
                assert!(crate::procutil::is_alive(pid));
                if cancel {
                    assert!(jobs.cancel(&job.id));
                    assert!(!jobs.cancel(&job.id));
                }
                while updates.recv().await.unwrap().status == JobStatus::Running {}
                assert!(jobs.idle_for_update());
                let result = jobs.get(&job.id).unwrap();
                if cancel {
                    assert_eq!(result.status, JobStatus::Cancelled);
                } else {
                    assert_eq!(result.status, JobStatus::Failed);
                    assert!(result.error.unwrap().contains("Timed out"));
                }
                while crate::procutil::is_alive(pid) {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                assert!(!temp.path().join("leaked").exists());
            })
            .await
            .unwrap();
        }
    }

    #[tokio::test]
    async fn retry_never_reassigns_the_original_request_to_a_new_operation() {
        let temp = tempfile::tempdir().unwrap();
        let cli = CliRunner::new(SessionManager::new(
            Db::open_memory("").unwrap(),
            EnvSnapshot {
                vars: Default::default(),
                source: "test".into(),
                captured_at_ms: 0,
            },
            Some("/usr/bin/touch".into()),
            SessionLocks::default(),
        ));
        let target = cli.lock_for("install");
        let held = target.lock().await;
        let jobs = JobManager::new(cli);
        let mut updates = jobs.subscribe();
        let install = |token: &str| {
            jobs.spawn(CliJob {
                kind: "plugin-install",
                title: "test",
                args: vec!["file".into()],
                cwd: temp.path().to_owned(),
                lock: Some("install".into()),
                timeout: Duration::from_secs(5),
                on_done: None,
                install: Some(("same", Some(token))),
            })
        };
        let first = install("original");
        assert!(jobs.cancel(&first.id));
        tokio::time::timeout(Duration::from_secs(2), async {
            while updates.recv().await.unwrap().status == JobStatus::Running {}
        })
        .await
        .unwrap();
        let retry = install("retry");
        assert_ne!(first.id, retry.id);
        assert_eq!(install("other tab").id, retry.id);
        let original = install("original");
        assert_eq!(original.id, first.id);
        assert_eq!(original.status, JobStatus::Cancelled);
        assert_eq!(jobs.list().len(), 2);
        assert!(!jobs.cancel(&original.id));
        assert!(jobs.cancel(&retry.id));
        tokio::time::timeout(Duration::from_secs(2), async {
            while updates.recv().await.unwrap().status == JobStatus::Running {}
        })
        .await
        .unwrap();
        drop(held);
        assert!(!temp.path().join("file").exists());
    }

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
