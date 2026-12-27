//! ExUI HTTP + WebSocket server.

pub mod api {
    pub mod attempts;
    pub mod auth;
    pub mod control;
    pub mod extend;
    pub mod push;
    pub mod sessions;
    pub mod system;
    pub mod team_memory;
}
pub mod assets;
pub mod auth;
pub mod control;
pub mod devproxy;
pub mod error;
pub mod idle;
pub mod policy;
pub mod push;
pub mod security;
pub mod state;
pub mod updates;
pub mod ws;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::middleware::from_fn_with_state;
use axum::routing::{delete, get, post};
use cui_engine::Engine;

use crate::state::{AppState, Shutdown};

pub const DEFAULT_PORT: u16 = 7700;
/// Images are sent base64 inside JSON.
const MAX_BODY: usize = 80 * 1024 * 1024;
/// How long a shutdown waits for running turns to finish. With the worst-case stop after it
/// (`STOP_WORST_CASE`, 10 s) it stays under launchd's 30 s `ExitTimeOut`, which would otherwise
/// kill the server in the middle of stopping Codex.
pub const SHUTDOWN_GRACE: Duration = Duration::from_secs(18);
/// Open requests (a folder picker waiting for you, a slow probe) get this long once a shutdown
/// starts; Codex sessions are stopped at the same time, not after.
const HTTP_DRAIN_MAX: Duration = Duration::from_secs(5);
/// How often the Tailscale hostname is re-detected.
const TAILSCALE_RECHECK: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub port: u16,
    pub bind: IpAddr,
    /// Extra hostnames to accept (e.g. the Tailscale `*.ts.net` name).
    pub extra_hosts: Vec<String>,
    /// Development: proxy non-API requests to this `next dev` origin.
    pub dev_proxy: Option<String>,
    /// The executable was started under the signed release launcher.
    pub managed_worker: bool,
    pub trial: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            extra_hosts: Vec::new(),
            dev_proxy: None,
            managed_worker: false,
            trial: false,
        }
    }
}

pub fn router(state: AppState) -> Router {
    use api::{
        attempts as t, auth as a, control as c, extend as x, push as p, sessions as s,
        system as sys,
    };
    let api = Router::new()
        .route("/api/health", get(sys::health))
        .route("/api/auth/code", post(a::start_code))
        .route("/api/auth/code/{id}", get(a::poll_code))
        .route("/api/auth/codes", get(a::pending_codes))
        .route("/api/auth/approve", post(a::approve_code))
        .route("/api/auth/exchange", post(a::exchange))
        .route("/api/auth/me", get(a::me))
        .route("/api/auth/logout", post(a::logout))
        .route("/api/devices", get(a::devices))
        .route("/api/devices/{id}", delete(a::revoke_device))
        .route("/api/attempts", get(t::list).post(t::start))
        .route("/api/attempts/{id}", get(t::get).delete(t::discard))
        .route("/api/attempts/{id}/{n}/diff", get(t::diff))
        .route("/api/attempts/{id}/{n}/keep", post(t::keep))
        .route("/api/push", get(p::info))
        .route(
            "/api/push/subscription",
            post(p::subscribe).delete(p::unsubscribe),
        )
        .route("/api/push/test", post(p::test))
        .route("/api/ws", get(ws::handler))
        .route("/api/sessions", get(s::list).post(s::create))
        .route(
            "/api/sessions/{id}",
            get(s::detail).patch(s::patch).delete(s::delete),
        )
        .route(
            "/api/sessions/{id}/messages",
            get(s::messages).post(s::send),
        )
        .route("/api/sessions/{id}/export", get(s::export))
        .route("/api/sessions/{id}/records/{uuid}", get(s::record))
        .route("/api/sessions/{id}/answer", post(s::answer))
        .route("/api/sessions/{id}/team-rating", post(s::rate_team))
        .route("/api/sessions/{id}/control", post(s::control))
        .route("/api/sessions/{id}/stop", post(s::stop))
        .route("/api/sessions/{id}/fork", post(s::fork))
        .route(
            "/api/workspaces",
            get(sys::workspaces)
                .post(sys::add_workspace)
                .patch(sys::patch_workspace),
        )
        .route("/api/fs/dirs", get(sys::dirs))
        .route("/api/fs/choose-folder", post(sys::choose_folder))
        .route("/api/fs/suggest", get(sys::suggest_files))
        .route("/api/git/status", get(sys::git_status))
        .route("/api/system/doctor", get(sys::doctor))
        .route("/api/system/reload-env", post(sys::reload_env))
        .route("/api/live", get(sys::live))
        .route(
            "/api/terminals",
            get(sys::terminals).post(sys::open_terminal),
        )
        .route("/api/terminals/{id}", delete(sys::close_terminal))
        .route("/api/terminals/{id}/ws", get(sys::terminal_ws))
        // Control Center
        .route(
            "/api/control/updates",
            get(updates::get_status).post(updates::change),
        )
        .route("/api/control/settings", get(c::get_settings))
        .route(
            "/api/control/settings/{scope}",
            axum::routing::patch(c::patch_settings).put(c::replace_settings),
        )
        .route(
            "/api/control/settings/{scope}/history",
            get(c::settings_history),
        )
        .route(
            "/api/control/settings/{scope}/version",
            get(c::settings_version),
        )
        .route("/api/control/permissions", get(c::permissions))
        .route("/api/control/hooks", get(c::hooks))
        .route("/api/control/models", get(c::models))
        .route("/api/control/agent-team", get(c::team_catalog))
        .route(
            "/api/control/team-memory",
            get(api::team_memory::get)
                .post(api::team_memory::post)
                .layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route("/api/control/status", get(c::status))
        .route("/api/control/memory", get(c::memory))
        .route("/api/control/context", get(c::context))
        .route("/api/control/skills", get(c::cli_skills))
        .route("/api/control/output-styles", get(c::output_styles))
        .route("/api/control/cli-info", get(c::cli_info))
        .route("/api/control/usage", get(c::usage))
        .route("/api/control/usage/history", get(c::usage_history))
        .route("/api/control/auto-mode", get(c::auto_mode))
        .route("/api/control/account", get(c::account))
        .route("/api/control/account/logout", post(c::logout_account))
        .route("/api/control/background", get(c::background))
        .route("/api/control/background/{id}/logs", get(c::background_logs))
        .route(
            "/api/control/background/{id}/{action}",
            post(c::background_action),
        )
        .route("/api/control/jobs", get(c::jobs))
        .route("/api/control/jobs/{id}/cancel", post(c::cancel_job))
        .route("/api/control/cli/update", post(c::update_cli))
        .route("/api/control/cli/doctor", post(c::doctor_job))
        .route("/api/control/cli/purge", post(c::purge))
        .route(
            "/api/control/remote-policy",
            get(c::get_policy).put(c::set_policy),
        )
        .route("/api/control/audit", get(c::audit_log))
        .route("/api/control/mcp", get(x::mcp_list).post(x::mcp_add))
        // A static /test route would shadow PUT and DELETE for a server named "test".
        .route(
            "/api/control/mcp/{name}",
            axum::routing::put(x::mcp_update)
                .delete(x::mcp_remove)
                .post(x::mcp_test),
        )
        .route("/api/control/mcp/{name}/secret", get(x::mcp_secret))
        .route("/api/control/mcp/{name}/{action}", post(x::mcp_action))
        .route("/api/control/plugins", get(x::plugins))
        .route("/api/control/plugins/install", post(x::plugin_install))
        .route("/api/control/plugins/{id}/details", get(x::plugin_details))
        .route(
            "/api/control/plugins/{id}/config",
            get(x::plugin_config).put(x::plugin_set_config),
        )
        .route("/api/control/plugins/{id}/{action}", post(x::plugin_action))
        .route(
            "/api/control/marketplaces",
            get(x::marketplaces).post(x::marketplace_add),
        )
        .route(
            "/api/control/marketplaces/{name}",
            delete(x::marketplace_remove),
        )
        .route(
            "/api/control/marketplaces/{name}/update",
            post(x::marketplace_update),
        )
        .route(
            "/api/control/resources",
            get(x::resources).post(x::resource_create),
        )
        .route(
            "/api/control/resources/item",
            get(x::resource_get)
                .put(x::resource_put)
                .delete(x::resource_delete),
        )
        .route("/api/control/resources/history", get(x::resource_history))
        .route("/api/control/resources/version", get(x::resource_version))
        .route_layer(from_fn_with_state(state.update_gate.clone(), idle::protect))
        // After routing (it needs the matched route) and after `require_auth` (an outer layer).
        .route_layer(from_fn_with_state(state.clone(), policy::enforce));
    Router::new()
        .merge(api)
        .fallback(assets::serve)
        .layer(DefaultBodyLimit::max(MAX_BODY))
        // Order matters: the last layer runs first (Host/Origin checks, then authentication,
        // then routing and the access policy).
        .layer(from_fn_with_state(state.clone(), auth::require_auth))
        .layer(from_fn_with_state(state.clone(), security::guard))
        .with_state(state)
}

/// Detects this Mac's Tailscale name (`mac.tailnet.ts.net`) so Tailscale Serve requests are accepted.
pub async fn detect_tailscale_host() -> Option<String> {
    let bin = "/Applications/Tailscale.app/Contents/MacOS/Tailscale";
    if !std::path::Path::new(bin).exists() {
        return None;
    }
    let out = tokio::time::timeout(
        Duration::from_secs(3),
        tokio::process::Command::new(bin)
            .args(["status", "--json"])
            // Without a terminal (e.g. under launchd) the app binary otherwise tries to start
            // its GUI instead of acting as the CLI.
            .env("TAILSCALE_BE_CLI", "1")
            .stdin(std::process::Stdio::null())
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    let v: serde_json::Value = match serde_json::from_slice(&out.stdout) {
        Ok(v) => v,
        Err(_) => {
            tracing::debug!(
                code = ?out.status.code(),
                stderr = %String::from_utf8_lossy(&out.stderr).chars().take(300).collect::<String>(),
                stdout = %String::from_utf8_lossy(&out.stdout).chars().take(300).collect::<String>(),
                "tailscale status failed"
            );
            return None;
        }
    };
    v.pointer("/Self/DNSName")
        .and_then(|n| n.as_str())
        .map(|n| n.trim_end_matches('.').to_owned())
        .filter(|n| !n.is_empty())
}

/// A started server (used by `run` and by integration tests).
pub struct RunningServer {
    pub updates: Arc<updates::Updates>,
    pub addr: SocketAddr,
    pub shutdown: Arc<Shutdown>,
    pub handle: tokio::task::JoinHandle<Result<()>>,
}

/// Binds and starts serving. Stops on `shutdown.notify_waiters()`, `exui stop`, SIGTERM or
/// Ctrl-C; running turns get `SHUTDOWN_GRACE` to finish.
pub async fn start(engine: Arc<Engine>, cfg: ServerConfig) -> Result<RunningServer> {
    let mut hosts: Vec<String> = cfg.extra_hosts.clone();
    if let Some(ts) = detect_tailscale_host().await {
        tracing::info!(host = %ts, "accepting Tailscale hostname");
        hosts.push(ts);
    }
    let addr = SocketAddr::new(cfg.bind, cfg.port);
    let listener = tokio::net::TcpListener::bind(addr).await.with_context(|| {
        format!(
            "port {} is in use — is ExUI already running? (`exui status`)",
            cfg.port
        )
    })?;
    let addr = listener.local_addr()?;
    let site = Arc::new(assets::StaticSite::load());
    let shutdown = Arc::new(Shutdown::default());
    let push = Arc::new(push::Push::load(engine.app_db.clone()).await?);
    push::spawn_notifier(push.clone(), engine.sessions.clone());
    let updates = updates::Updates::new(&engine.paths, cfg.managed_worker);
    let state = AppState {
        updates: updates.clone(),
        push,
        update_gate: idle::UpdateGate::default(),
        auth: auth::AuthService::new(engine.app_db.clone()),
        hosts: security::HostAllowlist::new(hosts),
        site,
        port: addr.port(),
        dev_proxy: if cfg!(debug_assertions) {
            cfg.dev_proxy
                .clone()
                .map(|o| Arc::new(devproxy::DevProxy::new(o)))
        } else {
            None
        },
        shutdown: shutdown.clone(),
        engine: engine.clone(),
    };
    updates::start(state.clone(), cfg.trial)?;
    let control = control::listen(&engine.paths.control_socket(), state.clone()).await?;
    // Tailscale may be installed, renamed or turned on after ExUI started: keep the
    // allowlist current so Tailscale Serve requests are accepted without a restart.
    let hosts = state.hosts.clone();
    let host_stop = shutdown.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(TAILSCALE_RECHECK);
        tick.tick().await;
        loop {
            tokio::select! {
                _ = host_stop.notified() => break,
                _ = tick.tick() => {}
            }
            if let Some(ts) = detect_tailscale_host().await
                && !hosts.allows(&ts)
            {
                tracing::info!(host = %ts, "accepting Tailscale hostname");
                hosts.add(&ts);
            }
        }
    });
    let gate = state.update_gate.clone();
    let app = router(state);
    tracing::info!(%addr, "ExUI listening on http://localhost:{}", addr.port());
    let stop = shutdown.clone();
    let handle = tokio::spawn(async move {
        let (stopping_tx, mut stopping) = tokio::sync::watch::channel(false);
        let requested = stop.clone();
        let signal = async move {
            let mut term =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .expect("SIGTERM handler");
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = term.recv() => {},
                _ = stop.notified() => {},
            }
            stop.notify_waiters();
            gate.close();
            tracing::info!(
                "shutting down: waiting for running turns (up to {}s)",
                SHUTDOWN_GRACE.as_secs()
            );
            let _ = stopping_tx.send(true);
        };
        let serve = axum::serve(listener, app.into_make_service())
            .with_graceful_shutdown(signal)
            .into_future();
        tokio::pin!(serve);
        tokio::select! {
            // The server stopped on its own (an accept error): still stop Codex cleanly.
            result = &mut serve => {
                requested.notify_waiters();
                engine.shutdown(SHUTDOWN_GRACE).await;
                control.abort();
                let _ = std::fs::remove_file(engine.paths.control_socket());
                return result.map_err(Into::into);
            }
            _ = stopping.changed() => {}
        }
        // Stop Codex while open requests drain, and don't let a request that never ends (a
        // long poll) hold the shutdown past its budget.
        let drain = async {
            if tokio::time::timeout(HTTP_DRAIN_MAX, &mut serve)
                .await
                .is_err()
            {
                tracing::info!("shutting down: open requests didn't finish; closing them");
            }
        };
        tokio::join!(engine.shutdown(SHUTDOWN_GRACE), drain);
        control.abort();
        let _ = std::fs::remove_file(engine.paths.control_socket());
        Ok(())
    });
    Ok(RunningServer {
        updates,
        addr,
        shutdown,
        handle,
    })
}

/// Runs the server until it is asked to stop.
pub async fn run(engine: Arc<Engine>, cfg: ServerConfig) -> Result<()> {
    let server = start(engine, cfg).await?;
    server.handle.await?
}
