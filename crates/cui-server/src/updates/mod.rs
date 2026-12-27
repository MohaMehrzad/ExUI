//! A local publisher and an optional HTTPS channel share one pinned release key.
//! Network checks never run inside an HTTP request or block normal chat traffic.
mod feed;
mod supervisor;
pub use supervisor::{recover_interrupted, supervise};

use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use anyhow::{Result, ensure};
use axum::Json;
use axum::extract::{Extension, State};
use cui_engine::Paths;
use cui_engine::store::now_ms;
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::error::{ApiError, ApiResult};
use crate::policy::Caller;
use crate::state::AppState;

const PUBLIC_KEY: &[u8; 32] = include_bytes!("release.pub");
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const DEFER_CHECK: &str = "EXUI_UPDATE_PREPARE_FAILED";
const CHECK_INTERVAL: Duration = Duration::from_secs(3600);
const POLL: Duration = Duration::from_secs(2);
const QUIET: Duration = Duration::from_secs(10);
pub const RESTART: i32 = 75;

fn version(value: &str) -> Result<[u32; 3]> {
    let mut parts = value.split('.');
    let mut result = [0; 3];
    for n in &mut result {
        let s = parts.next().unwrap_or_default();
        *n = s.parse()?;
        ensure!(n.to_string() == s, "non-canonical version");
    }
    ensure!(parts.next().is_none(), "invalid version");
    Ok(result)
}

fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension(uuid::Uuid::new_v4().to_string());
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = (|| {
        file.write_all(data)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Idle,
    Checking,
    Current,
    Waiting,
    Installing,
    Updated,
    Failed,
    RolledBack,
    Disabled,
    Unavailable,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    enabled: bool,
    current_version: &'static str,
    available_version: Option<String>,
    checked_at: Option<i64>,
    channel: &'static str,
    status: Phase,
    detail: Option<String>,
}

impl Status {
    fn set(&mut self, phase: Phase, detail: Option<&str>) {
        self.status = phase;
        self.detail = detail.map(str::to_owned);
    }
}

#[derive(Serialize, Deserialize)]
struct Handoff {
    version: String,
    port: u16,
}

pub struct Updates {
    root: PathBuf,
    url: Option<String>,
    state: Mutex<Status>,
    wake: Notify,
    restarting: std::sync::atomic::AtomicBool,
}

impl Updates {
    pub fn new(paths: &Paths, supported: bool) -> Arc<Self> {
        let root = paths.data_dir.join("updates");
        let url = std::env::var("EXUI_UPDATE_URL").ok();
        let enabled = supported && root.join("disabled").try_exists().is_ok_and(|v| !v);
        let mut state = Status {
            enabled,
            current_version: CURRENT,
            available_version: None,
            checked_at: None,
            channel: if url.is_some() { "https" } else { "local" },
            status: if enabled {
                Phase::Idle
            } else {
                Phase::Disabled
            },
            detail: None,
        };
        if !supported {
            state.set(
                Phase::Unavailable,
                Some("Open the installed ExUI app to manage updates."),
            );
        }
        Arc::new(Self {
            root,
            url,
            state: Mutex::new(state),
            wake: Notify::new(),
            restarting: false.into(),
        })
    }

    fn status(&self) -> std::sync::MutexGuard<'_, Status> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn restarting(&self) -> bool {
        self.restarting.load(std::sync::atomic::Ordering::Acquire)
    }

    fn feed_time(&self) -> Option<SystemTime> {
        if self.url.is_some() {
            return None;
        }
        fs::symlink_metadata(self.root.join("feed/latest.json"))
            .ok()?
            .modified()
            .ok()
    }

    async fn check(&self) -> Result<()> {
        let install = supervisor::Install::load(&self.root)?;
        let result = feed::check(&self.root, self.url.as_deref()).await;
        let release = match result {
            Ok(r) => r,
            Err(e)
                if self.url.is_none()
                    && e.downcast_ref::<std::io::Error>()
                        .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
            {
                self.status().set(
                    Phase::Idle,
                    Some("No local release has been published yet."),
                );
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        let v = &release.version;
        if version(v)? <= version(CURRENT)? {
            let mut state = self.status();
            if version(v)? < version(CURRENT)? {
                state.set(
                    Phase::Current,
                    Some("This release is older than your installation."),
                );
            } else if install.active.as_deref() == Some(CURRENT) {
                state.set(
                    Phase::Updated,
                    Some("Startup checks passed. You have the latest release."),
                );
            } else {
                state.set(Phase::Current, None);
            }
            return Ok(());
        }
        if install.quarantined(v) {
            self.status().set(
                Phase::RolledBack,
                Some("This release failed its startup checks. ExUI will wait for a newer release."),
            );
            return Ok(());
        }
        if self.status().enabled {
            release.stage(&self.root, self.url.as_deref()).await?;
        }
        let mut state = self.status();
        state.available_version = Some(v.clone());
        state.set(Phase::Waiting, None);
        Ok(())
    }

    async fn attempt(&self, app: &AppState, quiet: &mut Option<(Instant, u64)>) -> Result<()> {
        let waiting = |detail: &str| {
            let mut state = self.status();
            if state.enabled && state.status == Phase::Waiting {
                state.detail = Some(detail.to_owned());
            }
        };
        if let Some(reason) = app.update_blocker() {
            *quiet = None;
            waiting(reason);
            return Ok(());
        }
        let generation = app.update_gate.generation();
        if quiet.is_none_or(|(_, previous)| previous != generation) {
            *quiet = Some((Instant::now(), generation));
        }
        if quiet.is_some_and(|(since, _)| since.elapsed() < QUIET) {
            waiting("ExUI will restart after ten idle seconds.");
            return Ok(());
        }
        let guard = match app.try_begin_update().await {
            Ok(guard) => guard,
            Err(reason) => {
                *quiet = None;
                waiting(reason);
                return Ok(());
            }
        };
        let mut state = self.status();
        if !state.enabled || state.status != Phase::Waiting {
            return Ok(());
        }
        let Some(version) = state.available_version.clone() else {
            return Ok(());
        };
        let request = Handoff {
            version,
            port: app.port,
        };
        atomic(&self.root.join("next.json"), &serde_json::to_vec(&request)?)?;
        state.set(Phase::Installing, Some("Reconnecting after the update…"));
        self.restarting
            .store(true, std::sync::atomic::Ordering::Release);
        guard.commit();
        app.shutdown.notify_waiters();
        Ok(())
    }

    async fn run(&self, app: &AppState) {
        // A preflight error (e.g. out of disk space) must not cause a
        // restart loop. A manual check or a changed feed can still retry now.
        let defer = std::env::var_os(DEFER_CHECK).is_some();
        let mut next = Instant::now()
            + if defer {
                CHECK_INTERVAL
            } else {
                Duration::ZERO
            };
        if defer {
            let mut state = self.status();
            if state.enabled && state.status == Phase::Idle {
                state.set(Phase::Failed,Some("Couldn’t prepare the update. Check free space and try again. ExUI will also retry automatically."));
            }
        }
        let mut modified = self.feed_time();
        let mut quiet = None;
        loop {
            if app.shutdown.started() {
                return;
            }
            let observed = self.feed_time();
            let check = {
                let mut state = self.status();
                if state.status == Phase::Checking
                    || (state.enabled && (Instant::now() >= next || modified != observed))
                {
                    state.set(Phase::Checking, None);
                    state.available_version = None;
                    true
                } else {
                    false
                }
            };
            if check {
                quiet = None;
                modified = observed;
                let result = self.check().await;
                next = Instant::now() + CHECK_INTERVAL;
                let mut state = self.status();
                state.checked_at = Some(now_ms());
                if result.is_err() {
                    state.set(Phase::Failed, Some("Couldn’t fetch or verify this release. Your installed version is unchanged."));
                    tracing::warn!("ExUI release check or verification failed");
                }
            }
            let pending = {
                let state = self.status();
                state.enabled && state.status == Phase::Waiting
            };
            if pending && self.attempt(app, &mut quiet).await.is_err() {
                self.status().set(
                    Phase::Failed,
                    Some("Couldn’t prepare the update. Check free space and try again."),
                );
            }
            if self.restarting() {
                return;
            }
            tokio::select! {
                _ = app.shutdown.notified() => return,
                _ = self.wake.notified() => {},
                _ = tokio::time::sleep(POLL) => {},
            }
        }
    }
}

pub(crate) fn start(app: AppState, trial: bool) -> Result<()> {
    if app.updates.status().status == Phase::Unavailable {
        return Ok(());
    }
    let gate = if trial {
        Some(app.update_gate.reserve().map_err(anyhow::Error::msg)?)
    } else {
        None
    };
    // The launcher owns stdin. A trial cannot accept writes until it has passed
    // both local probes and the launcher has committed its version atomically.
    let (tx, rx) = tokio::sync::oneshot::channel();
    let shutdown = app.shutdown.clone();
    std::thread::Builder::new()
        .name("exui-launcher".into())
        .spawn(move || {
            use std::io::Read;
            let mut pipe = std::io::stdin().lock();
            let mut byte = [0];
            if pipe.read_exact(&mut byte).is_ok() && byte == [1] {
                let _ = tx.send(());
                let _ = pipe.read_exact(&mut byte);
            }
            shutdown.notify_waiters();
        })?;
    tokio::spawn(async move {
        if rx.await.is_ok() {
            drop(gate);
            app.updates.run(&app).await;
        }
    });
    Ok(())
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Action {
    Check {},
    Configure { enabled: bool },
}

pub(crate) async fn get_status(State(s): State<AppState>) -> Json<Status> {
    Json(s.updates.status().clone())
}

pub(crate) async fn change(
    State(s): State<AppState>,
    Extension(caller): Extension<Caller>,
    Json(action): Json<Action>,
) -> ApiResult<Json<Status>> {
    let updates = &s.updates;
    let (reply, event) = {
        let mut state = updates.status();
        if matches!(state.status, Phase::Installing | Phase::Unavailable) {
            return Err(ApiError::conflict(
                "update_busy",
                "ExUI cannot change update settings right now.",
            ));
        }
        if state.status == Phase::Checking {
            if matches!(action, Action::Check {}) {
                return Ok(Json(state.clone()));
            }
            return Err(ApiError::conflict(
                "update_busy",
                "An update check is in progress.",
            ));
        }
        let event = match action {
            Action::Check {} => {
                state.set(Phase::Checking, None);
                "exui.check"
            }
            Action::Configure { enabled } => {
                let flag = updates.root.join("disabled");
                let result = if enabled {
                    match fs::remove_file(&flag) {
                        Ok(()) => Ok(()),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                        Err(e) => Err(e.into()),
                    }
                } else {
                    atomic(&flag, b"")
                };
                result.map_err(|_| {
                    ApiError::conflict("update_settings", "Couldn’t save this update setting.")
                })?;
                state.enabled = enabled;
                state.available_version = None;
                state.set(
                    if enabled {
                        Phase::Checking
                    } else {
                        Phase::Disabled
                    },
                    None,
                );
                if enabled {
                    "exui.enable"
                } else {
                    "exui.disable"
                }
            }
        };
        (state.clone(), event)
    };
    updates.wake.notify_one();
    let _ = s
        .engine
        .app_db
        .audit(Some(caller.device.id), event, None)
        .await;
    Ok(Json(reply))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accepts_only_stable_numeric_versions() {
        assert!(version("0.10.0").unwrap() > version("0.9.99").unwrap());
        for bad in [
            "1.2",
            "1.2.3.4",
            "01.0.0",
            "0.2.0-rc",
            "../0.1.0",
            "+3.0.0",
            "4294967296.0.0",
        ] {
            assert!(version(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn no_remote_control_of_source_or_downgrades() {
        for bad in [
            r#"{"action":"check","url":"https://example.org"}"#,
            r#"{"action":"configure","enabled":true,"force":true}"#,
            r#"{"action":"install","version":"1.0.0"}"#,
        ] {
            assert!(serde_json::from_str::<Action>(bad).is_err());
        }
    }
}
