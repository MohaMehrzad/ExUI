//! An update may start only when no writes are admitted and all durable
//! operations are finished. Keep reads (including health probes) available.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::error::ApiError;
use crate::state::AppState;

pub(crate) const UPDATING: &str =
    "ExUI is updating. Your request wasn't started. Try again after ExUI reconnects.";
const WRITING: &str = "Waiting for a request to finish.";
// Each mutation holds one permit. Taking every permit at once is the
// non-blocking, exclusive step that prevents a new turn racing shutdown.
const ALL: u32 = 65_536;

#[derive(Clone)]
pub(crate) struct UpdateGate(Arc<Semaphore>, Arc<AtomicU64>);

impl Default for UpdateGate {
    fn default() -> Self {
        Self(Arc::new(Semaphore::new(ALL as usize)), Arc::default())
    }
}

impl UpdateGate {
    pub(crate) fn enter(&self) -> Result<OwnedSemaphorePermit, ApiError> {
        let permit =
            self.0.clone().try_acquire_owned().map_err(|_| {
                ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "updating", UPDATING)
            })?;
        self.1.fetch_add(1, Ordering::Release);
        Ok(permit)
    }

    pub(crate) fn close(&self) {
        self.0.close();
    }

    pub(crate) fn generation(&self) -> u64 {
        self.1.load(Ordering::Acquire)
    }

    pub(crate) fn reserve(&self) -> Result<UpdateGuard, &'static str> {
        self.0
            .clone()
            .try_acquire_many_owned(ALL)
            .map(UpdateGuard)
            .map_err(|_| WRITING)
    }
}

/// Drop without committing to reopen admission if the hand-off fails.
#[must_use = "hold until the update is committed or abandoned"]
pub struct UpdateGuard(OwnedSemaphorePermit);

impl UpdateGuard {
    /// Keep writes blocked even while HTTP drains on the old server.
    pub fn commit(self) {
        self.0.semaphore().close();
    }
}

impl AppState {
    fn active_work(&self) -> Option<&'static str> {
        if !self.engine.sessions.idle_for_update() {
            Some("Waiting for chats, queued messages and approvals to finish.")
        } else if self
            .engine
            .ptys
            .list()
            .iter()
            .any(|pty| pty.exit_code.is_none())
        {
            Some("Close running terminals to allow the update.")
        } else if !self.engine.control.jobs.idle_for_update() {
            Some("Waiting for background jobs to finish.")
        } else if self.engine.control.probes.login_pending() {
            Some("Waiting for MCP sign-in to finish or expire.")
        } else if self.push.has_pending() {
            Some("Waiting for pending notifications to finish.")
        } else if self.auth.sign_in_pending() {
            Some("Waiting for device sign-in to finish or expire.")
        } else {
            None
        }
    }

    /// Advisory only. Never prevent a request from starting during polling.
    pub fn update_blocker(&self) -> Option<&'static str> {
        let gate = &self.update_gate.0;
        if gate.is_closed() || gate.available_permits() != ALL as usize {
            Some(WRITING)
        } else {
            self.active_work()
        }
    }

    /// The final check happens under exclusive admission. If a request won
    /// the race it either still holds a permit or has already registered
    /// any new sessions, messages, terminals or jobs in the engine.
    pub async fn try_begin_update(&self) -> Result<UpdateGuard, &'static str> {
        let generation = self.update_gate.generation();
        if let Some(reason) = self.update_blocker() {
            return Err(reason);
        }
        // The network is never queried under an exclusive lock. Even a fast
        // write that finishes before the probe returns invalidates the result.
        if !matches!(
            tokio::time::timeout(
                Duration::from_secs(4),
                self.engine.sessions.background_idle_for_update(),
            )
            .await,
            Ok(true)
        ) {
            return Err(
                "Waiting for Codex to confirm its background threads and terminals are idle.",
            );
        }
        let guard = self.update_gate.reserve()?;
        if generation != self.update_gate.generation() {
            return Err(WRITING);
        }
        match self.active_work() {
            Some(blocker) => Err(blocker),
            None => Ok(guard),
        }
    }
}

pub(crate) async fn protect(
    State(gate): State<UpdateGate>,
    req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    // Chat sockets only subscribe. Terminal sockets can write only to an
    // existing PTY, which itself blocks updates until the process exits.
    // Polling a pairing code consumes a token despite using GET.
    if matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS)
        && !req.uri().path().starts_with("/api/auth/code/")
    {
        return Ok(next.run(req).await);
    }
    let _permit = gate.enter()?;
    Ok(next.run(req).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::body::Body;
    use axum::middleware::from_fn_with_state;
    use axum::routing::{get, post};
    use tokio::sync::Notify;
    use tokio::time::timeout;
    use tower::ServiceExt;

    #[test]
    fn concurrent_writes_win_and_failed_handoff_reopens_admission() {
        let gate = UpdateGate::default();
        let original = gate.generation();
        let first = gate.enter().unwrap();
        let second = gate.clone().enter().unwrap();
        drop(first);
        assert!(gate.reserve().is_err());
        drop(second);
        assert_ne!(gate.generation(), original);
        let updating = gate.reserve().unwrap();
        assert!(gate.enter().is_err());
        assert!(gate.reserve().is_err());
        drop(updating);
        assert!(gate.enter().is_ok());
        gate.reserve().unwrap().commit();
        assert!(gate.enter().is_err());
        assert!(gate.reserve().is_err());
    }

    #[tokio::test]
    async fn in_flight_mutation_blocks_restart_and_commit_rejects_late_writes() {
        let gate = UpdateGate::default();
        let started = Arc::new(Notify::new());
        let finish = Arc::new(Notify::new());
        let app = Router::new()
            .route("/api/health", get(|| async {}))
            .route("/api/auth/code/{id}", get(|| async {}))
            .route(
                "/send",
                post({
                    let started = started.clone();
                    let finish = finish.clone();
                    move || async move {
                        started.notify_one();
                        finish.notified().await;
                    }
                }),
            )
            .route_layer(from_fn_with_state(gate.clone(), protect));
        let call = |method, path| {
            app.clone().oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
        };
        let pending = tokio::spawn(call(Method::POST, "/send"));
        timeout(Duration::from_secs(2), started.notified())
            .await
            .unwrap();
        assert!(gate.reserve().is_err());
        finish.notify_one();
        assert_eq!(pending.await.unwrap().unwrap().status(), StatusCode::OK);
        gate.reserve().unwrap().commit();
        let response = timeout(Duration::from_secs(2), call(Method::POST, "/send"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["error"]["code"], "updating");
        assert_eq!(
            call(Method::GET, "/api/auth/code/id")
                .await
                .unwrap()
                .status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            call(Method::GET, "/api/health").await.unwrap().status(),
            StatusCode::OK
        );
    }
}
