//! ExUI engine: everything except HTTP. The server crate exposes it over HTTP/WebSocket.
//!
//! Module boundaries mirror the future crate split (agents and automations get their own crates
//! in M4): `codex` (driver), `history` (transcripts), `pty`, `store`, `workspaces`, `env`.

pub mod attempts;
pub mod claude;
pub mod control;
pub mod doctor;
pub mod env;
pub mod history;
pub mod locks;
pub mod paths;
pub mod procutil;
pub mod pty;
pub mod sleep;
pub mod store;
pub mod team;
pub mod workspaces;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use tokio::sync::broadcast;

pub use claude::SessionManager;
pub use history::Indexer;
pub use paths::Paths;
pub use pty::PtyManager;
pub use store::Db;
pub use workspaces::Workspaces;

use env::EnvSnapshot;
use locks::SessionLocks;

pub struct Engine {
    pub paths: Paths,
    pub app_db: Db,
    pub indexer: Indexer,
    pub sessions: SessionManager,
    pub ptys: PtyManager,
    pub workspaces: Workspaces,
    /// "Try N ways": parallel attempts in git worktrees.
    pub attempts: attempts::Attempts,
    pub locks: SessionLocks,
    /// Session ids whose transcripts changed (empty vec = "something changed, refetch").
    pub sessions_changed: broadcast::Sender<Vec<String>>,
    /// Control Center data that changed ("settings", "mcp", "plugins", "resources"…).
    pub config_changed: broadcast::Sender<String>,
    pub control: control::Control,
    watcher: Mutex<Option<notify::RecommendedWatcher>>,
    fixed_environment: bool,
}

/// Startup options (tests and development inject a fixed environment).
#[derive(Default)]
pub struct EngineOptions {
    /// Use this environment for child processes instead of the login shell's.
    pub env_override: Option<EnvSnapshot>,
}

impl Engine {
    pub async fn start(paths: Paths) -> Result<Arc<Self>> {
        Self::start_with(paths, EngineOptions::default()).await
    }

    pub async fn start_with(paths: Paths, options: EngineOptions) -> Result<Arc<Self>> {
        paths.ensure_dirs()?;
        let app_db = Db::open_app(&paths.app_db())?;
        let index_db = Db::open_index(&paths.index_db())?;

        // A login shell can export credentials. Keep its environment in memory only.
        app_db
            .call(|c| c.execute("DELETE FROM kv WHERE key = 'env.snapshot'", []))
            .await?;
        let fixed_environment = options.env_override.is_some();
        let env = match options.env_override {
            Some(env) => env,
            None => capture_env(&paths).await,
        };
        let env = with_config_dir(env, &paths);
        let claude_bin = env::resolve_claude(&env, &paths.home);
        tracing::info!(env = %env.source, codex = ?claude_bin, "environment ready");

        let locks = SessionLocks::default();
        let workspaces = Workspaces::new(app_db.clone(), paths.clone());
        let indexer =
            Indexer::new(index_db, paths.projects_dir()).with_extra_dir(paths.agy_sessions_dir());
        let sessions = SessionManager::new(app_db.clone(), env, claude_bin, locks.clone())
            .with_indexer(indexer.clone())
            .with_workspaces(workspaces.clone())
            .with_agy_sessions_dir(paths.agy_sessions_dir());
        match sessions.sweep_orphans().await {
            Ok(n) if n > 0 => {
                tracing::warn!(killed = n, "cleaned up processes from a previous run")
            }
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %e, "orphan sweep failed"),
        }
        sessions.spawn_idle_reaper(claude::manager::DEFAULT_IDLE_TIMEOUT);

        let (sessions_changed, _) = broadcast::channel(256);
        let control = build_control(&paths, &sessions, &app_db);
        let (config_changed, _) = broadcast::channel(256);
        let attempts = attempts::Attempts::new(
            app_db.clone(),
            &paths.data_dir,
            sessions.clone(),
            workspaces.clone(),
        );
        attempts.recover().await?;
        let engine = Arc::new(Self {
            workspaces,
            attempts,
            control,
            config_changed,
            ptys: PtyManager::new(locks.clone()),
            paths,
            app_db,
            indexer,
            sessions,
            locks,
            sessions_changed,
            watcher: Mutex::new(None),
            fixed_environment,
        });

        // Initial index (can take a few seconds on a large history), then live watching.
        let e = engine.clone();
        tokio::spawn(async move {
            let started = std::time::Instant::now();
            match e.indexer.scan().await {
                Ok(stats) => tracing::info!(
                    ?stats,
                    ms = started.elapsed().as_millis() as u64,
                    "session index ready"
                ),
                Err(err) => tracing::error!(error = %err, "initial index failed"),
            }
            let _ = e.sessions_changed.send(Vec::new());
            match history::watcher::spawn(e.indexer.clone(), e.sessions_changed.clone()) {
                Ok(w) => *e.watcher.lock().unwrap_or_else(|p| p.into_inner()) = Some(w),
                Err(err) => {
                    tracing::error!(error = %err, "transcript watcher failed; relying on periodic scans")
                }
            }
        });
        // Directory registration may fail, or the event channel may stop.
        // Periodic reconciliation must outlive either failure.
        let weak = Arc::downgrade(&engine);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(history::watcher::RECONCILE_EVERY);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            tick.tick().await;
            loop {
                tick.tick().await;
                let Some(e) = weak.upgrade() else {
                    break;
                };
                match e.indexer.scan().await {
                    Ok(stats) if stats.parsed > 0 || stats.removed > 0 => {
                        let _ = e.sessions_changed.send(Vec::new());
                    }
                    Ok(_) => {}
                    Err(err) => tracing::warn!(error=%err,"index reconcile failed"),
                }
            }
        });
        let ptys = engine.ptys.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(300));
            loop {
                tick.tick().await;
                ptys.prune();
            }
        });
        Ok(engine)
    }

    /// Re-reads the login shell environment (Settings → "Reload environment").
    pub async fn reload_env(&self) -> EnvSnapshot {
        if self.fixed_environment {
            return self.sessions.environment();
        }
        let fresh = with_config_dir(capture_env(&self.paths).await, &self.paths);
        let bin = env::resolve_claude(&fresh, &self.paths.home);
        self.sessions.set_environment(fresh.clone(), bin);
        fresh
    }

    /// Sessions running in processes ExUI didn't start (its chat and terminal processes are excluded).
    pub fn external_sessions(&self) -> Vec<history::ExternalSession> {
        // A shell PTY can start arbitrary additional threads. Only exclude exact
        // registered IDs, never every writer belonging to the same process tree.
        history::live::external_sessions(&self.paths.cli_sessions_dir(), &Default::default())
            .into_iter()
            .filter(|e| {
                self.ptys.for_session(&e.session_id).is_none()
                    && self.sessions.get(&e.session_id).is_none()
            })
            .collect()
    }

    pub async fn doctor(&self, port_ok: bool) -> doctor::DoctorReport {
        let env = self.sessions.environment();
        doctor::report(
            &self.paths,
            self.sessions.claude_bin(),
            &env,
            port_ok,
            Some(&self.control.compat),
        )
        .await
    }

    /// Graceful shutdown: let running turns finish (up to `grace`), then stop everything.
    pub async fn shutdown(&self, grace: Duration) {
        self.sessions.shutdown(grace).await;
        self.control.probes.shutdown().await;
        self.ptys.close_all().await;
    }

    /// Tells every client that some Control Center data changed.
    pub fn notify_config(&self, topic: &str) {
        let _ = self.config_changed.send(topic.to_owned());
    }
}

/// A login shell can set a different CODEX_HOME from the one used by the index.
fn with_config_dir(mut env: EnvSnapshot, paths: &Paths) -> EnvSnapshot {
    env.vars.insert(
        "CODEX_HOME".into(),
        paths.claude_dir.to_string_lossy().into_owned(),
    );
    env
}

fn build_control(paths: &Paths, sessions: &SessionManager, app_db: &Db) -> control::Control {
    use control::*;
    let probes = probe::ProbeManager::new(sessions.clone(), paths.data_dir.join("probe"));
    let cli = cli::CliRunner::new(sessions.clone());
    let jobs = jobs::JobManager::new(cli.clone());
    let settings = settings::SettingsStore::new(paths.clone());
    Control {
        resources: resources::ResourceFiles::new(paths.clone(), settings.clone()),
        mcp: mcp::McpService::new(
            probes.clone(),
            cli.clone(),
            sessions.clone(),
            settings.clone(),
        ),
        plugins: plugins::PluginService::new(
            cli.clone(),
            jobs.clone(),
            sessions.clone(),
            probes.clone(),
            paths.home.clone(),
            settings.clone(),
        ),
        ops: ops::Ops::new(cli.clone(), jobs.clone(), paths.home.clone()),
        validator: std::sync::Arc::new(CliValidator {
            probes: probes.clone(),
        }),
        compat: compat::CompatChecker::new(probes.clone(), app_db.clone()),
        probes,
        cli,
        jobs,
        settings,
    }
}

async fn capture_env(paths: &Paths) -> EnvSnapshot {
    match env::capture_login_env(&paths.home).await {
        Ok(snapshot) => snapshot,
        Err(e) => {
            tracing::warn!(error = %e, "login shell environment capture failed; using fallback");
            env::fallback_env(&paths.home)
        }
    }
}
