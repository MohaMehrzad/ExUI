use std::sync::Arc;

use cui_engine::Engine;
use tokio::sync::Notify;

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
    pub shutdown: Arc<Notify>,
}
