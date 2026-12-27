//! Who may do what.
//!
//! Every API request passes `enforce`, a route layer that knows the matched route and applies
//! its rule from `RULES`:
//! - The Mac itself may do everything.
//! - Remote devices (a phone over Tailscale) may do everything except Mac-only actions, unless
//!   the remote policy is View only: then only what `view_only_allows` lists.
//! - A route missing from `RULES` counts as `Configure` (denied in View only). A test checks
//!   that every route in `router()` is listed, so new routes can't slip through.
//!
//! Routes whose capability depends on the body (answering, session control) are `PerRequest`:
//! their handlers call `Caller::require`.
//!
//! A device that signed in remotely stays remote whatever `Host` it sends later, so an approved
//! phone can't promote itself by sending `Host: localhost` through the tunnel.

use axum::extract::{MatchedPath, Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::Value;
use ts_rs::TS;

use crate::auth::{AuthedDevice, Device, is_remote};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// `kv` key of the remote policy: "full" (the default) or "view".
pub const POLICY_KEY: &str = "remote.policy";

/// What a request can do, from harmless to powerful.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Capability {
    /// Look at sessions, transcripts, settings and status.
    Read,
    /// Make Codex do less: interrupt or stop it, cancel a queued message, decline a request,
    /// switch a session to a more careful mode.
    Stop,
    /// Send messages, start or fork sessions in trusted folders, rename, pin and archive them.
    Chat,
    /// Allow what Codex asks for: permissions, answers to its questions, plans.
    Approve,
    /// Make a session less careful (Accept edits, Auto) or switch its model.
    SessionMode,
    /// Trust a folder, which lets its hooks, MCP servers and settings run.
    TrustFolder,
    /// Move sessions to the Trash, undo Codex's file changes.
    Discard,
    /// Settings, hooks, MCP servers, plugins, agents/skills/memory files, account, maintenance.
    Configure,
    /// Open, type into or close a terminal: a full shell on the Mac.
    Terminal,
    /// Approve or remove signed-in devices.
    Devices,
}

impl Capability {
    pub const ALL: [Capability; 10] = [
        Capability::Read,
        Capability::Stop,
        Capability::Chat,
        Capability::Approve,
        Capability::SessionMode,
        Capability::TrustFolder,
        Capability::Discard,
        Capability::Configure,
        Capability::Terminal,
        Capability::Devices,
    ];
}

/// What a View-only remote device may do. The Mac itself, and remote devices with Full
/// control, may do everything except Mac-only actions.
pub fn view_only_allows(cap: Capability) -> bool {
    match cap {
        Capability::Read => true,
        // Your choice (2026-12-08): a View-only phone watches and can make Codex do less
        // (stop, interrupt, deny, cancel a queued message, a more careful mode), never more.
        Capability::Stop => true,
        Capability::Chat
        | Capability::Approve
        | Capability::SessionMode
        | Capability::TrustFolder
        | Capability::Discard => false,
        // A shell, the Mac's setup and its list of devices are never part of "View only".
        Capability::Configure | Capability::Terminal | Capability::Devices => false,
    }
}

/// Permission modes that make Codex ask less than the default.
const LOOSER_MODES: &[&str] = &["acceptEdits", "auto", "bypassPermissions"];

pub fn loosens(mode: &str) -> bool {
    LOOSER_MODES.contains(&mode)
}

/// Switching to a looser mode needs `SessionMode`; a more careful one only `Stop`.
pub fn mode_capability(mode: &str) -> Capability {
    if mode == "default" || loosens(mode) {
        Capability::SessionMode
    } else {
        Capability::Stop
    }
}

/// Answering a pending request: declining only stops something, allowing approves it.
pub fn answer_capability(behavior: &str) -> Capability {
    if behavior == "deny" {
        Capability::Stop
    } else {
        Capability::Approve
    }
}

/// Session control requests (`POST /api/sessions/{id}/control`).
pub fn control_capability(subtype: &str, body: &Value) -> Capability {
    match subtype {
        "get_context_usage" | "get_session_cost" | "mcp_status" | "background_tasks" => {
            Capability::Read
        }
        "interrupt" | "cancel_async_message" | "stop_task" => Capability::Stop,
        "rename_session" => Capability::Chat,
        "set_permission_mode" => {
            mode_capability(body.get("mode").and_then(Value::as_str).unwrap_or_default())
        }
        "set_model" | "set_effort" | "set_max_thinking_tokens" => Capability::SessionMode,
        "rewind_files" if body.get("dry_run") == Some(&Value::Bool(true)) => Capability::Read,
        "rewind_files" => Capability::Discard,
        // mcp_toggle persists per project; reconnecting and reloading act on the setup.
        _ => Capability::Configure,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemotePolicy {
    Full,
    ViewOnly,
}

impl RemotePolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            RemotePolicy::Full => "full",
            RemotePolicy::ViewOnly => "view",
        }
    }
}

/// The remote policy. If it can't be read, remote devices get View only (fail closed).
pub async fn remote_policy(s: &AppState) -> RemotePolicy {
    match s.engine.app_db.kv_get(POLICY_KEY).await {
        Ok(Some(v)) if v == "view" => RemotePolicy::ViewOnly,
        Ok(_) => RemotePolicy::Full,
        Err(e) => {
            tracing::error!(error = %e, "couldn't read the remote policy; using View only");
            RemotePolicy::ViewOnly
        }
    }
}

/// The signed-in device making a request, and what it may do. Inserted by `enforce`.
#[derive(Clone, Debug)]
pub struct Caller {
    pub device: Device,
    /// Not on the Mac itself: reached through a non-loopback host, or signed in that way.
    pub remote: bool,
    /// Remote, and the remote policy is View only.
    pub view_only: bool,
}

impl Caller {
    pub fn allows(&self, cap: Capability) -> bool {
        !self.view_only || view_only_allows(cap)
    }

    pub fn require(&self, cap: Capability) -> ApiResult<()> {
        if self.allows(cap) {
            Ok(())
        } else {
            Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "view_only",
                "Remote devices are set to View only. Change this on your Mac in Control Center → Devices.",
            ))
        }
    }

    pub fn require_mac(&self, message: &str) -> ApiResult<()> {
        if self.remote {
            Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "mac_only",
                message.to_owned(),
            ))
        } else {
            Ok(())
        }
    }

    pub fn capabilities(&self) -> Vec<Capability> {
        Capability::ALL
            .into_iter()
            .filter(|c| self.allows(*c))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// No sign-in needed (`auth::is_public_api`).
    Public,
    /// Any signed-in device (signing yourself out).
    SignedIn,
    Needs(Capability),
    /// Depends on the body: the handler calls `Caller::require`.
    PerRequest,
    /// Only from the Mac itself, whatever the policy.
    MacOnly,
}

use Capability::{Chat, Configure, Devices, Discard, Read, Stop, Terminal};

/// (method, route as declared in `router()`, rule).
const RULES: &[(&str, &str, Rule)] = &[
    ("GET", "/api/health", Rule::Public),
    ("POST", "/api/auth/code", Rule::Public),
    ("GET", "/api/auth/code/{id}", Rule::Public),
    ("POST", "/api/auth/exchange", Rule::Public),
    ("GET", "/api/auth/codes", Rule::Needs(Read)),
    ("POST", "/api/auth/approve", Rule::Needs(Devices)),
    ("GET", "/api/auth/me", Rule::Needs(Read)),
    ("POST", "/api/auth/logout", Rule::SignedIn),
    ("GET", "/api/devices", Rule::Needs(Read)),
    ("DELETE", "/api/devices/{id}", Rule::Needs(Devices)),
    // Notifications only tell this device what it may already read; endpoints are limited to
    // known push services (push.rs), so subscribing can't aim the Mac at other hosts.
    // "Try N ways": starting is like starting sessions; keeping one writes your working tree and
    // removes the others' work, discarding removes it all.
    ("GET", "/api/attempts", Rule::Needs(Read)),
    ("POST", "/api/attempts", Rule::Needs(Chat)),
    ("GET", "/api/attempts/{id}", Rule::Needs(Read)),
    ("DELETE", "/api/attempts/{id}", Rule::Needs(Discard)),
    ("GET", "/api/attempts/{id}/{n}/diff", Rule::Needs(Read)),
    ("POST", "/api/attempts/{id}/{n}/keep", Rule::Needs(Discard)),
    ("GET", "/api/push", Rule::Needs(Read)),
    ("POST", "/api/push/subscription", Rule::Needs(Read)),
    ("DELETE", "/api/push/subscription", Rule::Needs(Read)),
    ("POST", "/api/push/test", Rule::Needs(Read)),
    ("GET", "/api/ws", Rule::Needs(Read)),
    // Sessions. Handlers add TrustFolder (trustFolder flag) and SessionMode (looser launch modes).
    ("GET", "/api/sessions", Rule::Needs(Read)),
    ("POST", "/api/sessions", Rule::Needs(Chat)),
    ("GET", "/api/sessions/{id}", Rule::Needs(Read)),
    ("PATCH", "/api/sessions/{id}", Rule::Needs(Chat)),
    ("DELETE", "/api/sessions/{id}", Rule::Needs(Discard)),
    ("GET", "/api/sessions/{id}/messages", Rule::Needs(Read)),
    ("GET", "/api/sessions/{id}/export", Rule::Needs(Read)),
    ("POST", "/api/sessions/{id}/messages", Rule::Needs(Chat)),
    (
        "GET",
        "/api/sessions/{id}/records/{uuid}",
        Rule::Needs(Read),
    ),
    ("POST", "/api/sessions/{id}/answer", Rule::PerRequest),
    ("POST", "/api/sessions/{id}/team-rating", Rule::PerRequest),
    ("POST", "/api/sessions/{id}/control", Rule::PerRequest),
    ("POST", "/api/sessions/{id}/stop", Rule::Needs(Stop)),
    ("POST", "/api/sessions/{id}/fork", Rule::Needs(Chat)),
    // Folders. PATCH adds TrustFolder when it changes trust.
    ("GET", "/api/workspaces", Rule::Needs(Read)),
    ("POST", "/api/workspaces", Rule::Needs(Chat)),
    ("PATCH", "/api/workspaces", Rule::Needs(Chat)),
    ("GET", "/api/fs/dirs", Rule::Needs(Read)),
    ("POST", "/api/fs/choose-folder", Rule::MacOnly),
    ("GET", "/api/fs/suggest", Rule::Needs(Read)),
    ("GET", "/api/git/status", Rule::Needs(Read)),
    ("GET", "/api/system/doctor", Rule::Needs(Read)),
    ("POST", "/api/system/reload-env", Rule::Needs(Configure)),
    ("GET", "/api/live", Rule::Needs(Read)),
    // Terminals are a full shell.
    ("GET", "/api/terminals", Rule::Needs(Read)),
    ("POST", "/api/terminals", Rule::Needs(Terminal)),
    ("DELETE", "/api/terminals/{id}", Rule::Needs(Terminal)),
    ("GET", "/api/terminals/{id}/ws", Rule::Needs(Terminal)),
    // Control Center.
    ("GET", "/api/control/settings", Rule::Needs(Read)),
    (
        "PATCH",
        "/api/control/settings/{scope}",
        Rule::Needs(Configure),
    ),
    (
        "PUT",
        "/api/control/settings/{scope}",
        Rule::Needs(Configure),
    ),
    (
        "GET",
        "/api/control/settings/{scope}/history",
        Rule::Needs(Configure),
    ),
    (
        "GET",
        "/api/control/settings/{scope}/version",
        Rule::Needs(Configure),
    ),
    ("GET", "/api/control/permissions", Rule::Needs(Read)),
    ("GET", "/api/control/hooks", Rule::Needs(Read)),
    ("GET", "/api/control/models", Rule::Needs(Read)),
    ("GET", "/api/control/agent-team", Rule::Needs(Read)),
    ("GET", "/api/control/team-memory", Rule::Needs(Configure)),
    ("POST", "/api/control/team-memory", Rule::Needs(Configure)),
    ("GET", "/api/control/status", Rule::Needs(Read)),
    ("GET", "/api/control/memory", Rule::Needs(Read)),
    ("GET", "/api/control/context", Rule::Needs(Read)),
    ("GET", "/api/control/skills", Rule::Needs(Read)),
    ("GET", "/api/control/output-styles", Rule::Needs(Read)),
    ("GET", "/api/control/cli-info", Rule::Needs(Read)),
    ("GET", "/api/control/usage", Rule::Needs(Read)),
    ("GET", "/api/control/usage/history", Rule::Needs(Read)),
    ("GET", "/api/control/auto-mode", Rule::Needs(Read)),
    ("GET", "/api/control/account", Rule::Needs(Read)),
    (
        "POST",
        "/api/control/account/logout",
        Rule::Needs(Configure),
    ),
    ("GET", "/api/control/background", Rule::Needs(Read)),
    (
        "GET",
        "/api/control/background/{id}/logs",
        Rule::Needs(Read),
    ),
    (
        "POST",
        "/api/control/background/{id}/{action}",
        Rule::Needs(Configure),
    ),
    ("GET", "/api/control/jobs", Rule::Needs(Read)),
    (
        "POST",
        "/api/control/jobs/{id}/cancel",
        Rule::Needs(Configure),
    ),
    ("GET", "/api/control/updates", Rule::MacOnly),
    ("POST", "/api/control/updates", Rule::MacOnly),
    ("POST", "/api/control/cli/update", Rule::Needs(Configure)),
    ("POST", "/api/control/cli/doctor", Rule::Needs(Configure)),
    ("POST", "/api/control/cli/purge", Rule::Needs(Configure)),
    ("GET", "/api/control/remote-policy", Rule::Needs(Read)),
    ("PUT", "/api/control/remote-policy", Rule::MacOnly),
    ("GET", "/api/control/audit", Rule::Needs(Read)),
    ("GET", "/api/control/mcp", Rule::Needs(Read)),
    ("POST", "/api/control/mcp", Rule::Needs(Configure)),
    ("POST", "/api/control/mcp/{name}", Rule::Needs(Configure)),
    ("PUT", "/api/control/mcp/{name}", Rule::Needs(Configure)),
    ("DELETE", "/api/control/mcp/{name}", Rule::Needs(Configure)),
    // Revealing a secret is part of editing a server, not of looking at the list.
    (
        "GET",
        "/api/control/mcp/{name}/secret",
        Rule::Needs(Configure),
    ),
    (
        "POST",
        "/api/control/mcp/{name}/{action}",
        Rule::Needs(Configure),
    ),
    ("GET", "/api/control/plugins", Rule::Needs(Read)),
    (
        "POST",
        "/api/control/plugins/install",
        Rule::Needs(Configure),
    ),
    (
        "GET",
        "/api/control/plugins/{id}/details",
        Rule::Needs(Read),
    ),
    ("GET", "/api/control/plugins/{id}/config", Rule::Needs(Read)),
    (
        "PUT",
        "/api/control/plugins/{id}/config",
        Rule::Needs(Configure),
    ),
    (
        "POST",
        "/api/control/plugins/{id}/{action}",
        Rule::Needs(Configure),
    ),
    ("GET", "/api/control/marketplaces", Rule::Needs(Read)),
    ("POST", "/api/control/marketplaces", Rule::Needs(Configure)),
    (
        "DELETE",
        "/api/control/marketplaces/{name}",
        Rule::Needs(Configure),
    ),
    (
        "POST",
        "/api/control/marketplaces/{name}/update",
        Rule::Needs(Configure),
    ),
    ("GET", "/api/control/resources", Rule::Needs(Read)),
    ("POST", "/api/control/resources", Rule::Needs(Configure)),
    ("GET", "/api/control/resources/item", Rule::Needs(Read)),
    ("PUT", "/api/control/resources/item", Rule::Needs(Configure)),
    (
        "DELETE",
        "/api/control/resources/item",
        Rule::Needs(Configure),
    ),
    (
        "GET",
        "/api/control/resources/history",
        Rule::Needs(Configure),
    ),
    (
        "GET",
        "/api/control/resources/version",
        Rule::Needs(Configure),
    ),
];

/// Rule for routes missing from `RULES`: denied to View-only devices.
const UNLISTED: Rule = Rule::Needs(Configure);

pub fn rule_for(method: &str, route: &str) -> Option<Rule> {
    // axum answers HEAD with the GET handler.
    let method = if method == "HEAD" { "GET" } else { method };
    RULES
        .iter()
        .find(|(m, r, _)| *m == method && *r == route)
        .map(|(_, _, rule)| *rule)
}

pub async fn enforce(State(s): State<AppState>, mut req: Request, next: Next) -> Response {
    let method = req.method().clone();
    let Some(route) = req.extensions().get::<MatchedPath>().cloned() else {
        // Only possible if the layer is installed outside routing: fail closed.
        return ApiError::forbidden("This request has no access rule.").into_response();
    };
    let rule = rule_for(method.as_str(), route.as_str()).unwrap_or_else(|| {
        tracing::warn!(%method, route = route.as_str(), "route has no access rule; treating it as Configure");
        UNLISTED
    });
    if rule == Rule::Public {
        return next.run(req).await;
    }
    let Some(AuthedDevice(device)) = req.extensions().get::<AuthedDevice>().cloned() else {
        return ApiError::unauthorized().into_response();
    };
    let remote = is_remote(req.headers()) || device.remote;
    let view_only = remote && remote_policy(&s).await == RemotePolicy::ViewOnly;
    let caller = Caller {
        device,
        remote,
        view_only,
    };
    let allowed = match rule {
        Rule::Public | Rule::SignedIn | Rule::PerRequest => Ok(()),
        Rule::Needs(cap) => caller.require(cap),
        Rule::MacOnly => caller.require_mac("This can only be done on the Mac itself."),
    };
    if let Err(e) = allowed {
        tracing::info!(%method, route = route.as_str(), device = %caller.device.name, code = e.code, "request denied by the access policy");
        return e.into_response();
    }
    req.extensions_mut().insert(caller);
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::Method;
    use serde_json::json;

    /// (method, route) of every `.route(...)` in `router()`, read from the source so the list
    /// can't drift from the real router.
    fn declared_routes() -> Vec<(&'static str, String)> {
        let src = include_str!("lib.rs");
        let mut out = Vec::new();
        for chunk in src.split(".route(").skip(1) {
            // A route's method router never contains ';' — cut off whatever follows the last one.
            let chunk = chunk.split(';').next().unwrap_or(chunk);
            let route = chunk
                .split('"')
                .nth(1)
                .expect("route path literal")
                .to_owned();
            for method in ["get", "post", "put", "patch", "delete"] {
                let called = chunk.match_indices(&format!("{method}(")).any(|(i, _)| {
                    i == 0
                        || !chunk.as_bytes()[i - 1].is_ascii_alphanumeric()
                            && chunk.as_bytes()[i - 1] != b'_'
                });
                if called {
                    out.push((method_name(method), route.clone()));
                }
            }
        }
        out
    }

    fn method_name(m: &str) -> &'static str {
        match m {
            "get" => "GET",
            "post" => "POST",
            "put" => "PUT",
            "patch" => "PATCH",
            _ => "DELETE",
        }
    }

    #[test]
    fn every_route_has_an_explicit_rule() {
        let routes = declared_routes();
        assert!(routes.len() > 80, "parsed only {} routes", routes.len());
        for (method, route) in &routes {
            assert!(
                rule_for(method, route).is_some(),
                "{method} {route} has no access rule in policy::RULES"
            );
        }
        // And nothing stale: every rule matches a real route.
        for (method, route, _) in RULES {
            assert!(
                routes.iter().any(|(m, r)| m == method && r == route),
                "policy::RULES lists {method} {route}, which isn't a route"
            );
        }
    }

    #[test]
    fn public_rules_match_the_auth_layer() {
        for (method, route, rule) in RULES {
            let concrete = route.replace("{id}", "x");
            let m = Method::from_bytes(method.as_bytes()).unwrap();
            assert_eq!(
                *rule == Rule::Public,
                crate::auth::is_public_api(&m, &concrete),
                "{method} {route}"
            );
        }
    }

    #[test]
    fn view_only_watches_and_stops_and_nothing_more() {
        let allowed: Vec<Capability> = Capability::ALL
            .into_iter()
            .filter(|c| view_only_allows(*c))
            .collect();
        assert_eq!(allowed, vec![Capability::Read, Capability::Stop]);
    }

    #[test]
    fn body_dependent_capabilities() {
        assert_eq!(answer_capability("deny"), Capability::Stop);
        assert_eq!(mode_capability("default"), Capability::SessionMode);
        assert_eq!(
            control_capability("set_effort", &json!({"effort":"ultra"})),
            Capability::SessionMode
        );
        assert_eq!(answer_capability("allow"), Capability::Approve);
        assert_eq!(
            control_capability("set_permission_mode", &json!({"mode": "plan"})),
            Capability::Stop
        );
        assert_eq!(
            control_capability("set_permission_mode", &json!({"mode": "acceptEdits"})),
            Capability::SessionMode
        );
        assert_eq!(
            control_capability("rewind_files", &json!({"dry_run": true})),
            Capability::Read
        );
        assert_eq!(
            control_capability("rewind_files", &json!({})),
            Capability::Discard
        );
        assert_eq!(
            control_capability("mcp_toggle", &json!({})),
            Capability::Configure
        );
        assert_eq!(
            control_capability("something_new", &json!({})),
            Capability::Configure
        );
    }
}
