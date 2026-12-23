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
        {
            version(v)?;
        }
        Ok(value)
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
        ensure!(
            self.failed.as_deref() != Some(next),
            "release previously failed"
        );
        feed::verify(root, next)?;
        let snapshot = root.join("before.db");
        remove(&snapshot)?;
        let db = Connection::open(paths.app_db())?;
        db.execute(
            "VACUUM INTO ?1",
            [snapshot.to_str().context("invalid backup path")?],
        )?;
        cui_engine::paths::set_mode(&snapshot, 0o600)?;
        fs::File::open(snapshot)?.sync_all()?;
        self.trial = Some(next.to_owned());
        self.save(root)
    }

    fn rollback(&mut self, paths: &Paths, root: &Path) -> Result<()> {
        if let Some(v) = self.trial.take() {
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
            self.failed = Some(v);
        } else if let Some(v) = self.active.take() {
            self.failed = Some(v);
            self.active = self.previous.take();
        } else {
            bail!("the bundled server failed to start");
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
                failed: None,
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
) -> Result<(Child, ChildStdin)> {
    let mut command = Command::new(install.executable(root)?);
    command.args(["serve", "--managed-worker", "--port", &port.to_string()]);
    for host in hosts {
        command.arg("--host").arg(host);
    }
    let managed = install.trial.as_ref().or(install.active.as_ref()).cloned();
    if managed.is_some() {
        command.arg("--trial");
    }
    let mut child = command.stdin(Stdio::piped()).kill_on_drop(true).spawn()?;
    let mut pipe = child.stdin.take().context("missing launcher channel")?;
    let start = async {
        if let Some(expected) = managed.as_deref() {
            timeout(
                Duration::from_secs(40),
                healthy(paths, &mut child, expected, port),
            )
            .await??;
        }
        install.commit(root, &mut pipe).await?;
        Ok::<_, anyhow::Error>(())
    }
    .await;
    if let Err(e) = start {
        let _ = child.kill().await;
        child.wait().await?;
        return Err(e);
    }
    Ok((child, pipe))
}

pub async fn supervise(paths: &Paths, mut port: u16, hosts: &[String]) -> Result<()> {
    let root = paths.data_dir.join("updates");
    let mut install = Install::load(&root)?;
    if install.trial.is_some() {
        install.rollback(paths, &root)?;
    }
    // A newer bundled build supersedes an older managed release.
    if let Some(active) = &install.active
        && version(active)? <= version(CURRENT)?
    {
        install = Install::default();
        install.save(&root)?;
    }
    if port != 0 && install.active.is_some() {
        // A busy port is an environment problem. Do not quarantine a good release.
        std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))
            .context("ExUI port unavailable")?;
    }
    let mut term = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    loop {
        let (mut child, pipe) = match launch(paths, &root, &mut install, port, hosts).await {
            Ok(pair) => pair,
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
            result = child.wait() => Some(result?),
            _ = term.recv() => None,
            _ = interrupt.recv() => None,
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
        if let Err(error) = install.prepare(paths, &root, &handoff.version) {
            eprintln!("ExUI kept the prior version: {error}");
            install.trial = None;
            install.failed = Some(handoff.version);
            install.save(&root)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
