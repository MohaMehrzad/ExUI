use std::sync::Arc;

use cui_engine::Engine;
use tokio::sync::watch;

/// A sticky shutdown signal. A stop issued before HTTP starts is remembered,
/// and the local control socket can distinguish draining from accepting traffic.
#[derive(Default)]
pub struct Shutdown(watch::Sender<bool>);

impl Shutdown {
    pub fn notify_waiters(&self) {
        self.0.send_replace(true);
    }

    pub fn started(&self) -> bool {
        *self.0.borrow()
    }

    pub async fn notified(&self) {
        let _ = self.0.subscribe().wait_for(|stopping| *stopping).await;
    }
}

use crate::assets::StaticSite;
use crate::auth::AuthService;
use crate::security::HostAllowlist;

#[derive(Clone)]
pub struct AppState {
    pub(crate) updates: Arc<crate::updates::Updates>,
    pub engine: Arc<Engine>,
    pub(crate) update_gate: crate::idle::UpdateGate,
    pub auth: AuthService,
    pub hosts: HostAllowlist,
    pub site: Arc<StaticSite>,
    /// Web Push to devices that turned it on.
    pub push: Arc<crate::push::Push>,
    pub port: u16,
    /// `Some(origin)` in development: non-API requests are proxied to `next dev`.
    pub dev_proxy: Option<Arc<crate::devproxy::DevProxy>>,
    /// Notified to start a graceful shutdown (e.g. `exui stop`).
    pub shutdown: Arc<Shutdown>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn shutdown_is_visible_to_late_waiters() {
        let shutdown = Shutdown::default();
        shutdown.notify_waiters();
        assert!(shutdown.started());
        tokio::time::timeout(std::time::Duration::from_secs(1), shutdown.notified())
            .await
            .unwrap();
    }
}
