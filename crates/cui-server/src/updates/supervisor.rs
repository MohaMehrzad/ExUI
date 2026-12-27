//! Stable launcher for both Finder and the CLI. It never modifies a signed bundle.
//! A candidate must pass control socket, web UI and health checks before writes open.
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use cui_engine::Paths;
use cui_engine::store::rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, ChildStdin, Command};
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::{sleep, timeout};

use super::{CURRENT, Handoff, RESTART, atomic, feed, version};
use crate::control::{ControlCmd, request};

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Install {
    pub active: Option<String>,
    previous: Option<String>,
    trial: Option<String>,
    pub failed: Option<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    earlier_failures: std::collections::BTreeSet<String>,
}

impl Install {
    pub fn load(root: &Path) -> Result<Self> {
        let value: Self = match fs::read(root.join("install.json")) {
            Ok(data) => serde_json::from_slice(&data)?,
            Err(e) if e.kind() == ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(e.into()),
        };
        for v in [&value.active, &value.previous, &value.trial, &value.failed]
            .into_iter()
            .flatten()
            .chain(&value.earlier_failures)
        {
            version(v)?;
        }
        Ok(value)
    }

    pub(super) fn quarantined(&self, candidate: &str) -> bool {
        self.failed.as_deref() == Some(candidate) || self.earlier_failures.contains(candidate)
    }

    fn mark_failed(&mut self, candidate: String) {
        // Retain the last failure in the original field for older launchers.
        if let Some(prior) = self.failed.replace(candidate.clone()) {
            self.earlier_failures.insert(prior);
        }
        self.earlier_failures.remove(&candidate);
    }

    fn save(&self, root: &Path) -> Result<()> {
        atomic(&root.join("install.json"), &serde_json::to_vec(self)?)
    }

    fn executable(&self, root: &Path) -> Result<PathBuf> {
        let Some(v) = self.trial.as_ref().or(self.active.as_ref()) else {
            return Ok(std::env::current_exe()?);
        };
        feed::verify(root, v)?;
        Ok(root.join("versions").join(v).join("exui"))
    }

    fn prepare(&mut self, paths: &Paths, root: &Path, next: &str) -> Result<()> {
        ensure!(
            version(next)? > version(self.active.as_deref().unwrap_or(CURRENT))?,
            "downgrade refused"
        );
        ensure!(!self.quarantined(next), "release previously failed");
        feed::verify(root, next)?;
        self.prepare_verified(paths, root, next)
    }

    fn prepare_verified(&mut self, paths: &Paths, root: &Path, next: &str) -> Result<()> {
        let snapshot = root.join("before.db");
        remove(&snapshot)?;
        let db = Connection::open(paths.app_db())?;
        db.execute(
            "VACUUM INTO ?1",
            [snapshot.to_str().context("invalid backup path")?],
        )?;
        cui_engine::paths::set_mode(&snapshot, 0o600)?;
        fs::File::open(snapshot)?.sync_all()?;
        let pending = Self {
            active: self.active.clone(),
            previous: self.previous.clone(),
            trial: Some(next.to_owned()),
            failed: self.failed.clone(),
            earlier_failures: self.earlier_failures.clone(),
        };
        pending.save(root)?;
        *self = pending;
        Ok(())
    }

    fn rollback(&mut self, paths: &Paths, root: &Path) -> Result<()> {
        if self.trial.is_some() {
            return self.restore_trial(paths, root, true);
        }
        let v = self
            .active
            .take()
            .context("the bundled server failed to start")?;
        self.mark_failed(v);
        self.active = self.previous.take();
        self.save(root)
    }

    /// An explicit shutdown never changes release eligibility. A failed or
    /// abandoned trial also restores the DB, but must not be retried.
    fn restore_trial(&mut self, paths: &Paths, root: &Path, failed: bool) -> Result<()> {
        let v = self.trial.take().context("Missing pending update")?;
        // Also handles a power loss between launching and acknowledging a trial.
        // The snapshot stays intact until the rollback marker is durable.
        let restored = root.join("restored.db");
        remove(&restored)?;
        fs::copy(root.join("before.db"), &restored)?;
        fs::File::open(&restored)?.sync_all()?;
        for file in ["app.db-wal", "app.db-shm", "app.db-journal"] {
            remove(&paths.data_dir.join(file))?;
        }
        fs::rename(restored, paths.app_db())?;
        if failed {
            self.mark_failed(v);
        }
        self.save(root)?;
        remove(&root.join("before.db"))?;
        Ok(())
    }

    async fn commit(&mut self, root: &Path, pipe: &mut ChildStdin) -> Result<()> {
        if let Some(next) = self.trial.clone() {
            let installed = Self {
                active: Some(next),
                previous: self.active.clone(),
                trial: None,
                failed: self.failed.clone(),
                earlier_failures: self.earlier_failures.clone(),
            };
            installed.save(root)?;
            // Keep the in-memory trial + snapshot until the release gate opens.
            // A failed write leaves rollback able to restore both the DB and app.
            if let Err(error) = pipe.write_all(&[1]).await {
                self.save(root)?;
                return Err(error.into());
            }
            *self = installed;
            let _ = remove(&root.join("before.db"));
        } else {
            pipe.write_all(&[1]).await?;
        }
        Ok(())
    }
}

fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

async fn healthy(paths: &Paths, child: &mut Child, expected: &str, port: u16) -> Result<()> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let mut passed = 0;
    loop {
        sleep(Duration::from_millis(250)).await;
        ensure!(child.try_wait()?.is_none(), "candidate exited");
        let Ok(status) = request(&paths.control_socket(), &ControlCmd::Status).await else {
            continue;
        };
        ensure!(
            status["version"] == expected && status["pid"].as_u64() == child.id().map(u64::from),
            "wrong server"
        );
        let actual = status["port"].as_u64().context("missing port")?;
        ensure!(port == 0 || u64::from(port) == actual, "wrong port");
        let origin = format!("http://127.0.0.1:{actual}");
        let health = client
            .get(format!("{origin}/api/health"))
            .send()
            .await?
            .error_for_status()?
            .json::<serde_json::Value>()
            .await?;
        ensure!(
            health["ok"] == true
                && health["version"] == expected
                && health["buildId"].as_str().is_some_and(|id| id.len() == 12),
            "unhealthy server"
        );
        let home = client
            .get(&origin)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        ensure!(home.contains("/_next/static/"), "missing UI");
        passed += 1;
        if passed == 3 {
            return Ok(());
        }
        sleep(Duration::from_millis(500)).await;
    }
}

async fn launch(
    paths: &Paths,
    root: &Path,
    install: &mut Install,
    port: u16,
    hosts: &[String],
    defer_check: bool,
    stop: &mut (impl Future<Output = ()> + Unpin),
) -> Result<Option<(Child, ChildStdin)>> {
    let mut command = Command::new(install.executable(root)?);
    command.args(["serve", "--managed-worker", "--port", &port.to_string()]);
    command.env_remove(super::DEFER_CHECK);
    if defer_check {
        command.env(super::DEFER_CHECK, "1");
    }
    for host in hosts {
        command.arg("--host").arg(host);
    }
    let managed = install.trial.as_ref().or(install.active.as_ref()).cloned();
    if managed.is_some() {
        command.arg("--trial");
    }
    let mut child = command.stdin(Stdio::piped()).kill_on_drop(true).spawn()?;
    let mut pipe = child.stdin.take().context("missing launcher channel")?;
    // Foreground Ctrl-C is delivered to the entire process group. Observe
    // it while probing, before interpreting the worker's exit as a failure.
    let checked = if let Some(expected) = managed.as_deref() {
        tokio::select! {
            biased;
            _ = &mut *stop => None,
            result = timeout(Duration::from_secs(40), healthy(paths,&mut child,expected,port)) =>
                Some(result.context("Startup probes timed out").and_then(|r|r)),
        }
    } else {
        Some(Ok(()))
    };
    let Some(checked) = checked else {
        drop(pipe);
        match timeout(Duration::from_secs(10), child.wait()).await {
            Ok(status) => {
                status?;
            }
            Err(_) => child.kill().await?,
        }
        return Ok(None);
    };
    // Never cancel a commit between writing install.json and opening the gate.
    let start = match checked {
        Ok(()) => install.commit(root, &mut pipe).await,
        Err(e) => Err(e),
    };
    if let Err(e) = start {
        let _ = child.start_kill();
        child.wait().await?;
        // The worker may have received the signal just before the launcher.
        return tokio::select! {
            biased;
            _ = stop => Ok(None),
            _ = tokio::task::yield_now() => Err(e),
        };
    }
    Ok(Some((child, pipe)))
}

/// Caller must hold the launcher lock and exclude any running worker.
pub fn recover_interrupted(paths: &Paths) -> Result<()> {
    let root = paths.data_dir.join("updates");
    let mut install = Install::load(&root)?;
    if install.trial.is_some() {
        install.rollback(paths, &root)?;
    }
    Ok(())
}

fn load_for_launcher(paths: &Paths, root: &Path) -> Result<Install> {
    recover_interrupted(paths)?;
    let mut install = Install::load(root)?;
    if let Some(active) = &install.active
        && version(active)? <= version(CURRENT)?
    {
        // Replacing an older worker does not undo quarantine of another release.
        install.active = None;
        install.previous = None;
        install.save(root)?;
    }
    Ok(install)
}

pub async fn supervise(paths: &Paths, mut port: u16, hosts: &[String]) -> Result<()> {
    let root = paths.data_dir.join("updates");
    let mut install = load_for_launcher(paths, &root)?;
    let mut defer_check = false;
    if port != 0 && install.active.is_some() {
        // A busy port is an environment problem. Do not quarantine a good release.
        std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))
            .context("ExUI port unavailable")?;
    }
    let mut term = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut stop = std::pin::pin!(async move {
        tokio::select! {
            _ = term.recv() => (),
            _ = interrupt.recv() => (),
        }
    });
    loop {
        let (mut child, pipe) = match launch(
            paths,
            &root,
            &mut install,
            port,
            hosts,
            defer_check,
            &mut stop,
        )
        .await
        {
            Ok(Some(pair)) => pair,
            Ok(None) => {
                if install.trial.is_some() {
                    install.restore_trial(paths, &root, false)?;
                }
                return Ok(());
            }
            Err(error) => {
                if install.trial.is_none() && install.active.is_none() {
                    return Err(error);
                }
                eprintln!("ExUI startup failed, rolling back: {error}");
                install.rollback(paths, &root)?;
                continue;
            }
        };
        // Keep the pipe open across wait(). EOF also tells an orphaned worker to stop.
        let status = tokio::select! {
            biased;
            _ = &mut stop => None,
            result = child.wait() => Some(result?),
        };
        drop(pipe);
        let Some(status) = status else {
            child.wait().await?;
            return Ok(());
        };
        if status.success() {
            return Ok(());
        }
        if status.code() != Some(RESTART) {
            bail!("ExUI server stopped with {status}");
        }
        let handoff: Handoff = serde_json::from_slice(&fs::read(root.join("next.json"))?)?;
        remove(&root.join("next.json"))?;
        port = handoff.port;
        // Backup and staging errors are retryable. No candidate has run,
        // so leave both the current version and prior quarantine intact.
        defer_check = match install.prepare(paths, &root, &handoff.version) {
            Ok(()) => false,
            Err(error) => {
                eprintln!("ExUI kept the prior version: {error}");
                true
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backup_failure_is_retryable_and_launcher_preserves_failed_candidate() {
        let tmp = tempfile::tempdir().unwrap();
        let mut paths = Paths::detect().unwrap();
        paths.data_dir = tmp.path().to_owned();
        let root = tmp.path().join("updates");
        fs::create_dir_all(root.join("before.db")).unwrap();
        let candidate = "99.0.1";
        let prior = "99.0.2";
        Install {
            active: Some("0.0.1".into()),
            failed: Some(prior.into()),
            ..Default::default()
        }
        .save(&root)
        .unwrap();
        let mut install = load_for_launcher(&paths, &root).unwrap();
        assert!(install.active.is_none());
        assert_eq!(install.failed.as_deref(), Some(prior));
        Connection::open(paths.app_db())
            .unwrap()
            .execute("CREATE TABLE fixture(id)", [])
            .unwrap();
        assert!(install.prepare_verified(&paths, &root, candidate).is_err());
        assert!(install.trial.is_none());
        assert_eq!(Install::load(&root).unwrap().failed.as_deref(), Some(prior));
        fs::remove_dir(root.join("before.db")).unwrap();
        install.prepare_verified(&paths, &root, candidate).unwrap();
        assert_eq!(
            Install::load(&root).unwrap().trial.as_deref(),
            Some(candidate)
        );
        recover_interrupted(&paths).unwrap();
        let reloaded = Install::load(&root).unwrap();
        assert!(reloaded.quarantined(prior));
        assert!(reloaded.quarantined(candidate));
        assert!(!reloaded.quarantined("99.0.3"));
        assert_eq!(
            Install::load(&root).unwrap().failed.as_deref(),
            Some(candidate)
        );
    }

    #[test]
    fn intentional_stop_of_a_trial_restores_data_and_retains_prior_quarantine_only() {
        let tmp = tempfile::tempdir().unwrap();
        let mut paths = Paths::detect().unwrap();
        paths.data_dir = tmp.path().to_owned();
        let root = paths.data_dir.join("updates");
        fs::create_dir(&root).unwrap();
        let mut staged = Install {
            active: Some("1.0.1".into()),
            previous: Some("1.0.0".into()),
            failed: Some("1.0.2".into()),
            ..Default::default()
        };
        let db = Connection::open(paths.app_db()).unwrap();
        db.execute_batch("CREATE TABLE pins(id); INSERT INTO pins VALUES(1);")
            .unwrap();
        staged.prepare_verified(&paths, &root, "1.0.3").unwrap();
        db.execute_batch("DELETE FROM pins;").unwrap();
        drop(db);
        staged.restore_trial(&paths, &root, false).unwrap();
        let record = Install::load(&root).unwrap();
        assert_eq!(record.active.as_deref(), Some("1.0.1"));
        assert_eq!(record.previous.as_deref(), Some("1.0.0"));
        assert!(record.trial.is_none() && !root.join("before.db").exists());
        assert!(!record.quarantined("1.0.3") && record.quarantined("1.0.2"));
        assert_eq!(
            Connection::open(paths.app_db())
                .unwrap()
                .query_row("SELECT id FROM pins", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn power_loss_recovers_original_data_and_quarantines_trial() {
        let tmp = tempfile::tempdir().unwrap();
        let mut paths = Paths::detect().unwrap();
        paths.data_dir = tmp.path().to_owned();
        let root = tmp.path().join("updates");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("before.db"), b"saved").unwrap();
        fs::write(paths.app_db(), b"partial").unwrap();
        fs::write(tmp.path().join("app.db-wal"), b"dirty").unwrap();
        let staged = Install {
            trial: Some("1.2.3".into()),
            ..Install::default()
        };
        staged.save(&root).unwrap();
        Install::load(&root)
            .unwrap()
            .rollback(&paths, &root)
            .unwrap();
        let record = Install::load(&root).unwrap();
        assert_eq!(record.failed.as_deref(), Some("1.2.3"));
        assert!(record.active.is_none() && record.trial.is_none());
        assert_eq!(fs::read(paths.app_db()).unwrap(), b"saved");
        assert!(!tmp.path().join("app.db-wal").exists());
    }
}
