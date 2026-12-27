//! One bounded callback process per device and effective registration. Tabs
//! share the provider link but each can release only its own reservation.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio::sync::OnceCell;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Connection, ProbeError, ProbeManager, TIMEOUT};

pub(super) const MAX_LOGINS: usize = 4;
const MAX_TABS: usize = 16;
const CALLBACK_TIMEOUT: Duration = Duration::from_secs(600);
// A response lost in transit must not count as an active browser for ten minutes.
const RECEIPT_TIMEOUT: Duration = Duration::from_secs(12);

pub struct LoginAccess {
    pub device: String,
    pub remote: bool,
    pub closed: BoxFuture<'static, ()>,
    pub require_receipt: bool,
}

impl LoginAccess {
    pub(super) fn local() -> Self {
        Self {
            device: String::new(),
            remote: false,
            closed: Box::pin(std::future::pending()),
            require_receipt: false,
        }
    }
}

#[derive(PartialEq, Eq, Hash, Clone)]
struct Target {
    cwd: PathBuf,
    home: Option<PathBuf>,
    name: String,
    device: String,
    remote: bool,
    registration: String,
}

#[derive(Default)]
struct Flow {
    reply: OnceCell<Result<Value, ProbeError>>,
    stop: CancellationToken,
}

#[derive(Default)]
struct Pending {
    flow: Arc<Flow>,
    // False until a browser confirms receipt of the handle.
    handles: HashMap<Uuid, bool>,
}

#[derive(Clone, Default)]
pub(super) struct Logins(Arc<Mutex<HashMap<Target, Pending>>>);

/// Drop a reservation on timeout, error, or an HTTP disconnect during startup.
struct Reservation {
    pool: Logins,
    handle: Uuid,
    delivered: bool,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if !self.delivered {
            self.pool.release(self.handle, None);
        }
    }
}

impl Logins {
    fn reserve(
        &self,
        target: &Target,
        require_receipt: bool,
    ) -> Result<(Reservation, Arc<Flow>), ProbeError> {
        let mut pending = self.0.lock().unwrap_or_else(|p| p.into_inner());
        pending.retain(|key, p| {
            if key.name == target.name
                && key.cwd == target.cwd
                && key.home == target.home
                && key.registration != target.registration
            {
                p.flow.stop.cancel();
                return false;
            }
            true
        });
        if pending.len() >= MAX_LOGINS && !pending.contains_key(target) {
            return Err(ProbeError::Cli(
                "Finish or close another MCP sign-in first.".into(),
            ));
        }
        let entry = pending.entry(target.clone()).or_default();
        if entry.handles.len() >= MAX_TABS {
            return Err(ProbeError::Cli(
                "Close another sign-in tab for this server first.".into(),
            ));
        }
        let handle = Uuid::new_v4();
        entry.handles.insert(handle, !require_receipt);
        Ok((
            Reservation {
                pool: self.clone(),
                handle,
                delivered: false,
            },
            entry.flow.clone(),
        ))
    }

    fn release(&self, handle: Uuid, owner: Option<(&str, &str)>) {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|key, entry| {
                if owner.is_none_or(|(device, name)| key.device == device && key.name == name)
                    && entry.handles.remove(&handle).is_some()
                    && entry.handles.is_empty()
                {
                    entry.flow.stop.cancel();
                    return false;
                }
                true
            });
    }

    fn await_receipt(&self, handle: Uuid, flow: Arc<Flow>) {
        let pool = self.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = flow.stop.cancelled() => return,
                _ = tokio::time::sleep(RECEIPT_TIMEOUT) => {}
            }
            pool.0
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .retain(|_, entry| {
                    if entry.handles.get(&handle) == Some(&false) {
                        entry.handles.remove(&handle);
                        if entry.handles.is_empty() {
                            entry.flow.stop.cancel();
                            return false;
                        }
                    }
                    true
                });
        });
    }

    fn finished(&self, target: &Target, flow: &Arc<Flow>) {
        let mut pending = self.0.lock().unwrap_or_else(|p| p.into_inner());
        // An immediate retry may already own the same target.
        if pending
            .get(target)
            .is_some_and(|p| Arc::ptr_eq(&p.flow, flow))
        {
            pending.remove(target);
        }
    }
}

impl ProbeManager {
    pub fn login_pending(&self) -> bool {
        self.login_slots.available_permits() < MAX_LOGINS
            || !self
                .logins
                .0
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .is_empty()
    }

    pub fn close_login(&self, device: &str, name: &str, handle: &str) -> Result<(), ProbeError> {
        let id = Uuid::parse_str(handle)
            .map_err(|_| ProbeError::Cli("Invalid MCP sign-in handle.".into()))?;
        self.logins.release(id, Some((device, name)));
        Ok(())
    }

    /// Snapshot at most four registrations before accessing the filesystem.
    /// A login started during a read has its own flow and must survive.
    pub(in crate::control) fn recheck_logins(&self, matches: impl Fn(&Path, &str, &str) -> bool) {
        let active: Vec<_> = self
            .logins
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|(key, _)| !key.registration.is_empty())
            .map(|(key, entry)| (key.clone(), entry.flow.clone()))
            .collect();
        for (key, flow) in active {
            if !matches(&key.cwd, &key.name, &key.registration) {
                self.logins.finished(&key, &flow);
                flow.stop.cancel();
            }
        }
    }

    pub(in crate::control) fn confirm_login(&self, device: &str, name: &str, handle: &str) -> bool {
        let Ok(id) = Uuid::parse_str(handle) else {
            return false;
        };
        self.logins
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter_mut()
            .any(|(key, p)| {
                if key.device == device
                    && key.name == name
                    && let Some(received) = p.handles.get_mut(&id)
                {
                    *received = true;
                    return true;
                }
                false
            })
    }

    pub(crate) fn invalidate_login(&self, cwd: Option<&Path>, name: &str) {
        self.logins
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|key, p| {
                if key.name == name && cwd.is_none_or(|path| path == key.cwd) {
                    p.flow.stop.cancel();
                    return false;
                }
                true
            });
    }

    pub(crate) async fn start_login(
        &self,
        cwd: &Path,
        access: LoginAccess,
        registration: String,
        params: Value,
        home: Option<&Path>,
    ) -> Result<Value, ProbeError> {
        let name = params["name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ProbeError::Cli("Missing MCP server name.".into()))?;
        let LoginAccess {
            device,
            remote,
            mut closed,
            require_receipt,
        } = access;
        let target = Target {
            cwd: cwd.to_owned(),
            home: home.map(Path::to_owned),
            name: name.to_owned(),
            device,
            remote,
            registration,
        };
        let (mut lease, flow) = self.logins.reserve(&target, require_receipt)?;
        let mut shutdown = self.shutdown.subscribe();
        let start = flow.reply.get_or_init(|| async {
            let open = async {
                let permit = self.login_slots.clone().acquire_owned().await.map_err(|_| ProbeError::Exited)?;
                let mut conn = self.connect(cwd, home).await?;
                let reply = conn.call("mcpServer/oauth/login", params).await?;
                if !valid_link(&reply["authorizationUrl"]) {
                    return Err(ProbeError::Cli("Invalid sign-in address.".into()));
                }
                Ok((permit,conn,reply))
            };
            let (permit, mut conn, reply) = tokio::select! {
                biased;
                _ = &mut closed => return Err(ProbeError::Exited),
                result = open => result?,
            };
            let login_id = reply["loginId"].as_str().map(str::to_owned);
            let pool = self.logins.clone();
            let flow = flow.clone();
            let mut ending = self.shutdown.subscribe();
            tokio::spawn(async move {
                let _permit = permit;
                tokio::select! {
                    biased;
                    _ = ending.wait_for(|stop| *stop) => {}
                    _ = closed => {}
                    _ = flow.stop.cancelled() => {}
                    _ = tokio::time::timeout(CALLBACK_TIMEOUT, wait_for_callback(&mut conn, &target.name, login_id.as_deref())) => {}
                }
                pool.finished(&target, &flow);
                flow.stop.cancel();
                conn.close().await;
            });
            Ok(reply)
        });
        let mut result = tokio::select! {
            biased;
            _ = shutdown.wait_for(|stop| *stop) => return Err(ProbeError::Exited),
            _ = flow.stop.cancelled() => return Err(ProbeError::Exited),
            reply = tokio::time::timeout(TIMEOUT, start) => reply.map_err(|_| ProbeError::Timeout)?.clone()?,
        };
        result["loginHandle"] = json!(lease.handle.to_string());
        if require_receipt {
            self.logins.await_receipt(lease.handle, flow.clone());
        }
        lease.delivered = true;
        Ok(result)
    }
}

fn valid_link(value: &Value) -> bool {
    value
        .as_str()
        .and_then(|s| url::Url::parse(s).ok())
        .is_some_and(|url| {
            url.scheme() == "https"
                || (url.scheme() == "http"
                    && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
        })
}

async fn wait_for_callback(conn: &mut Connection, name: &str, id: Option<&str>) {
    let finished = |frame: &Value| {
        frame["method"] == "mcpServer/oauthLogin/completed"
            && frame["params"]["name"] == name
            && id.is_none_or(|id| frame["params"]["loginId"] == id)
    };
    if conn
        .early_logins
        .iter()
        .any(|token| id.is_none_or(|id| token.as_deref() == Some(id)))
    {
        return;
    }
    while let Ok(frame) = conn.read().await {
        if finished(&frame) {
            return;
        }
    }
}
