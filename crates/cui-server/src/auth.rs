//! Authentication. There is no trust based on source IP (Tailscale Serve proxies from
//! 127.0.0.1): every request needs a device session cookie.
//!
//! Ways to get one:
//! - Device code: an unauthenticated page shows a short code; an already signed-in device or
//!   `exui approve <code>` (control socket) approves it. Works inside installed web apps,
//!   which have their own cookie storage.
//! - One-time login URL from `exui open` (control socket only).
//!
//! Tokens are 256-bit random values; only their SHA-256 is stored.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use cui_engine::store::OptionalExtension;
use cui_engine::store::{Db, now_ms};
use rand::Rng;
use serde::Serialize;
use sha2::{Digest, Sha256};
use ts_rs::TS;

use crate::error::ApiError;
use crate::security::{is_loopback_host, request_host};
use crate::state::AppState;

pub const SESSION_COOKIE: &str = "exui_session";
pub const CSRF_COOKIE: &str = "exui_csrf";
pub const CSRF_HEADER: &str = "x-exui-csrf";
const CODE_TTL: Duration = Duration::from_secs(5 * 60);
const LOGIN_TOKEN_TTL: Duration = Duration::from_secs(60);
const MAX_PENDING_CODES: usize = 20;
/// Devices unused for this long must sign in again.
const LOCAL_IDLE_EXPIRY_MS: i64 = 365 * 24 * 3600 * 1000;
const REMOTE_IDLE_EXPIRY_MS: i64 = 30 * 24 * 3600 * 1000;
/// Without letters/digits that look alike.
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Device {
    pub id: String,
    pub name: String,
    #[ts(type = "number")]
    pub created_at: i64,
    #[ts(type = "number")]
    pub last_seen_at: i64,
    pub user_agent: Option<String>,
    pub remote: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PendingCodeInfo {
    pub code: String,
    pub device_name: String,
    pub user_agent: Option<String>,
    pub remote: bool,
    #[ts(type = "number")]
    pub age_seconds: u64,
}

struct PendingCode {
    id: String,
    code: String,
    device_name: String,
    user_agent: Option<String>,
    remote: bool,
    created: Instant,
    /// Set when approved: the session token handed out on the next poll.
    approved_token: Option<String>,
}

/// A token bucket per endpoint (global, not per IP: Serve traffic all comes from 127.0.0.1).
struct Bucket {
    tokens: f64,
    last: Instant,
}

#[derive(Clone)]
pub struct AuthService {
    db: Db,
    codes: Arc<Mutex<Vec<PendingCode>>>,
    login_tokens: Arc<Mutex<HashMap<String, Instant>>>,
    buckets: Arc<Mutex<HashMap<&'static str, Bucket>>>,
    sockets: Arc<Mutex<Vec<Connection>>>,
}

struct Connection {
    device: String,
    remote_terminal: bool,
    lifetime: tokio::sync::watch::Sender<()>,
}

pub(crate) struct SocketAccess {
    db: Db,
    remote_terminal: bool,
    device: String,
    lifetime: tokio::sync::watch::Receiver<()>,
}

/// The same idle cutoffs apply to authentication, device listings, open
/// connections and notification delivery. Delivery never refreshes last_seen_at.
pub(crate) fn active_since(remote: bool) -> i64 {
    now_ms()
        - if remote {
            REMOTE_IDLE_EXPIRY_MS
        } else {
            LOCAL_IDLE_EXPIRY_MS
        }
}

pub(crate) fn prune_subscriptions(
    c: &cui_engine::store::rusqlite::Connection,
) -> cui_engine::store::rusqlite::Result<usize> {
    c.execute("DELETE FROM push_subscriptions WHERE device_id NOT IN (
        SELECT id FROM devices WHERE revoked_at IS NULL AND last_seen_at >= CASE WHEN remote THEN ?1 ELSE ?2 END
    )",[active_since(true),active_since(false)])
}

impl SocketAccess {
    async fn active(&self) -> bool {
        let id = self.device.clone();
        let remote_terminal = self.remote_terminal;
        self.db
            .call(move |c| {
                c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1 AND revoked_at IS NULL
              AND last_seen_at >= CASE WHEN remote THEN ?2 ELSE ?3 END
              AND (NOT ?4 OR COALESCE((SELECT value FROM kv WHERE key=?5), 'full') = 'full'))",
                    cui_engine::store::params![
                        id,
                        active_since(true),
                        active_since(false),
                        remote_terminal,
                        crate::policy::POLICY_KEY
                    ],
                    |r| r.get(0),
                )
            })
            .await
            .unwrap_or(false)
    }

    pub(crate) async fn closed(self) {
        let mut lifetime = self.lifetime.clone();
        tokio::select! {
            _ = lifetime.changed() => {},
            _ = async {
                loop {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    if !self.active().await { break; }
                }
            } => {},
        }
    }
}

pub fn random_token(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::rng().fill(&mut buf[..]);
    URL_SAFE_NO_PAD.encode(buf)
}

pub fn hash_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn normalize_code(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn new_code() -> String {
    let mut rng = rand::rng();
    let chars: String = (0..6)
        .map(|_| CODE_ALPHABET[rng.random_range(0..CODE_ALPHABET.len())] as char)
        .collect();
    format!("{}-{}", &chars[..3], &chars[3..])
}

impl AuthService {
    pub fn new(db: Db) -> Self {
        Self {
            db,
            codes: Arc::new(Mutex::new(Vec::new())),
            login_tokens: Arc::new(Mutex::new(HashMap::new())),
            buckets: Arc::new(Mutex::new(HashMap::new())),
            sockets: Arc::default(),
        }
    }

    /// Register before rechecking access so a concurrent revocation cannot fall
    /// between HTTP authentication and the WebSocket upgrade.
    pub(crate) async fn socket_access(
        &self,
        id: &str,
        remote_terminal: bool,
    ) -> Result<SocketAccess, ApiError> {
        let (tx, rx) = tokio::sync::watch::channel(());
        {
            let mut sockets = self.sockets.lock().unwrap_or_else(|p| p.into_inner());
            sockets.retain(|s| !s.lifetime.is_closed());
            sockets.push(Connection {
                device: id.into(),
                remote_terminal,
                lifetime: tx,
            });
        }
        let access = SocketAccess {
            remote_terminal,
            db: self.db.clone(),
            device: id.into(),
            lifetime: rx,
        };
        if !access.active().await {
            return Err(ApiError::unauthorized());
        }
        Ok(access)
    }

    pub(crate) async fn set_remote_policy(
        &self,
        policy: String,
        notify: impl FnOnce() + Send + 'static,
    ) -> anyhow::Result<()> {
        let auth = self.clone();
        self.db.call(move |c| {
            c.execute(
                "INSERT INTO kv(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                [crate::policy::POLICY_KEY, &policy])?;
            // The HTTP caller can vanish while the blocking task runs. Keep
            // cancellation and the change broadcast with the committed write.
            if policy == "view" { auth.close_remote_terminals(); }
            notify();
            Ok(())
        }).await
    }

    fn close_remote_terminals(&self) {
        self.sockets
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|s| !s.remote_terminal && !s.lifetime.is_closed());
    }

    /// Allows `per_minute` calls per minute to `key` (with that many as burst).
    pub fn rate_limit(&self, key: &'static str, per_minute: f64) -> Result<(), ApiError> {
        let mut buckets = self.buckets.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        let b = buckets.entry(key).or_insert(Bucket {
            tokens: per_minute,
            last: now,
        });
        b.tokens = (b.tokens + now.duration_since(b.last).as_secs_f64() * per_minute / 60.0)
            .min(per_minute);
        b.last = now;
        if b.tokens < 1.0 {
            return Err(ApiError::too_many());
        }
        b.tokens -= 1.0;
        Ok(())
    }

    fn prune_codes(codes: &mut Vec<PendingCode>) {
        codes.retain(|c| c.created.elapsed() < CODE_TTL);
    }

    /// Starts a device-code sign-in. Returns (poll id, code shown to the user).
    pub fn start_code(
        &self,
        device_name: String,
        user_agent: Option<String>,
        remote: bool,
    ) -> Result<(String, String), ApiError> {
        self.rate_limit("auth.code", 10.0)?;
        let mut codes = self.codes.lock().unwrap_or_else(|p| p.into_inner());
        Self::prune_codes(&mut codes);
        if codes.len() >= MAX_PENDING_CODES {
            return Err(ApiError::too_many());
        }
        let id = random_token(16);
        let code = new_code();
        codes.push(PendingCode {
            id: id.clone(),
            code: code.clone(),
            device_name,
            user_agent,
            remote,
            created: Instant::now(),
            approved_token: None,
        });
        Ok((id, code))
    }

    /// Both device codes (including approved but not yet collected) and login
    /// links live in memory. A restart would strand their recipients.
    pub(crate) fn sign_in_pending(&self) -> bool {
        self.codes
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .any(|c| c.created.elapsed() < CODE_TTL)
            || self
                .login_tokens
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .values()
                .any(|issued| issued.elapsed() < LOGIN_TOKEN_TTL)
    }

    pub fn pending_codes(&self) -> Vec<PendingCodeInfo> {
        let mut codes = self.codes.lock().unwrap_or_else(|p| p.into_inner());
        Self::prune_codes(&mut codes);
        codes
            .iter()
            .filter(|c| c.approved_token.is_none())
            .map(|c| PendingCodeInfo {
                code: c.code.clone(),
                device_name: c.device_name.clone(),
                user_agent: c.user_agent.clone(),
                remote: c.remote,
                age_seconds: c.created.elapsed().as_secs(),
            })
            .collect()
    }

    /// Approves a code: creates the device; the token is delivered on the device's next poll.
    pub async fn approve_code(
        &self,
        code: &str,
        approver: Option<String>,
    ) -> Result<String, ApiError> {
        self.rate_limit("auth.approve", 30.0)?;
        let wanted = normalize_code(code);
        let (name, ua, remote) = {
            let mut codes = self.codes.lock().unwrap_or_else(|p| p.into_inner());
            Self::prune_codes(&mut codes);
            let pending = codes
                .iter()
                .find(|c| normalize_code(&c.code) == wanted && c.approved_token.is_none())
                .ok_or_else(|| ApiError::not_found("That code is wrong or expired."))?;
            (
                pending.device_name.clone(),
                pending.user_agent.clone(),
                pending.remote,
            )
        };
        let token = self.create_device(&name, ua, remote).await?;
        {
            let mut codes = self.codes.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(p) = codes.iter_mut().find(|c| normalize_code(&c.code) == wanted) {
                p.approved_token = Some(token);
            }
        }
        let _ = self
            .db
            .audit(approver, "device.approve", Some(name.clone()))
            .await;
        Ok(name)
    }

    /// Polls a device code. `Ok(Some(token))` once approved (single use).
    pub fn poll_code(&self, id: &str) -> Result<Option<String>, ApiError> {
        let mut codes = self.codes.lock().unwrap_or_else(|p| p.into_inner());
        Self::prune_codes(&mut codes);
        let idx = codes
            .iter()
            .position(|c| c.id == id)
            .ok_or_else(|| ApiError::not_found("This code expired. Start again."))?;
        if codes[idx].approved_token.is_some() {
            let c = codes.remove(idx);
            return Ok(c.approved_token);
        }
        Ok(None)
    }

    /// A code may be approved while another tab signs in. Never replace
    /// a valid login in this browser and strand its push subscription.
    pub(crate) async fn finish_code(
        &self,
        token: String,
        current: Option<&str>,
        remote: bool,
    ) -> Result<String, ApiError> {
        let Some(current) = current else {
            return Ok(token);
        };
        if current != token
            && self
                .device_for_token(current)
                .await
                .is_some_and(|d| d.remote == remote)
        {
            if let Some(unused) = self.device_for_token(&token).await {
                self.revoke(&unused.id).await?;
            }
            return Ok(current.to_owned());
        }
        Ok(token)
    }

    /// One-time login token for `exui open` (issued over the control socket only).
    pub fn issue_login_token(&self) -> String {
        let token = random_token(32);
        let mut tokens = self.login_tokens.lock().unwrap_or_else(|p| p.into_inner());
        tokens.retain(|_, t| t.elapsed() < LOGIN_TOKEN_TTL);
        tokens.insert(hash_token(&token), Instant::now());
        token
    }

    pub async fn exchange_login_token(
        &self,
        token: &str,
        name: &str,
        ua: Option<String>,
        remote: bool,
        browser_session: Option<&str>,
    ) -> Result<String, ApiError> {
        self.rate_limit("auth.exchange", 20.0)?;
        let valid = {
            let mut tokens = self.login_tokens.lock().unwrap_or_else(|p| p.into_inner());
            tokens.retain(|_, t| t.elapsed() < LOGIN_TOKEN_TTL);
            tokens.remove(&hash_token(token)).is_some()
        };
        if !valid {
            return Err(ApiError::forbidden(
                "This sign-in link expired. Run `exui open` again.",
            ));
        }
        // A fresh Finder link is single use even for an already signed-in
        // browser. Keep its identity, subscriptions and outstanding sockets.
        let session = match browser_session {
            Some(existing)
                if self
                    .device_for_token(existing)
                    .await
                    .is_some_and(|d| d.remote == remote) =>
            {
                existing.to_owned()
            }
            _ => self.create_device(name, ua, remote).await?,
        };
        let _ = self
            .db
            .audit(None, "device.login_link", Some(name.to_owned()))
            .await;
        Ok(session)
    }

    async fn create_device(
        &self,
        name: &str,
        ua: Option<String>,
        remote: bool,
    ) -> Result<String, ApiError> {
        let token = random_token(32);
        let (id, hash, name) = (
            uuid::Uuid::new_v4().to_string(),
            hash_token(&token),
            name.chars().take(80).collect::<String>(),
        );
        self.db
            .call(move |c| {
                c.execute(
                    "INSERT INTO devices(id, name, token_hash, created_at, last_seen_at, user_agent, remote) VALUES (?1,?2,?3,?4,?4,?5,?6)",
                    cui_engine::store::params![id, name, hash, now_ms(), ua, remote],
                )
            })
            .await?;
        Ok(token)
    }

    /// Resolves a session token to a live device (and refreshes last-seen at most once a minute).
    pub async fn device_for_token(&self, token: &str) -> Option<Device> {
        let hash = hash_token(token);
        let device: Option<Device> = self
            .db
            .call(move |c| {
                c.query_row(
                    "SELECT id, name, created_at, last_seen_at, user_agent, remote FROM devices WHERE token_hash = ?1 AND revoked_at IS NULL",
                    [hash],
                    |r| {
                        Ok(Device {
                            id: r.get(0)?,
                            name: r.get(1)?,
                            created_at: r.get(2)?,
                            last_seen_at: r.get(3)?,
                            user_agent: r.get(4)?,
                            remote: r.get(5)?,
                        })
                    },
                )
                .optional()
            })
            .await
            .ok()
            .flatten();
        let device = device?;
        let now = now_ms();
        if device.last_seen_at < active_since(device.remote) {
            return None;
        }
        if now - device.last_seen_at > 60_000 {
            let id = device.id.clone();
            let _ = self
                .db
                .call(move |c| {
                    c.execute(
                        "UPDATE devices SET last_seen_at = ?2 WHERE id = ?1",
                        cui_engine::store::params![id, now],
                    )
                })
                .await;
        }
        Some(device)
    }

    pub async fn list_devices(&self) -> anyhow::Result<Vec<Device>> {
        self.db
            .call(|c| {
                prune_subscriptions(c)?;
                let mut st = c.prepare(
                    "SELECT id, name, created_at, last_seen_at, user_agent, remote FROM devices WHERE revoked_at IS NULL
                      AND last_seen_at >= CASE WHEN remote THEN ?1 ELSE ?2 END ORDER BY last_seen_at DESC",
                )?;
                st.query_map([active_since(true),active_since(false)], |r| {
                    Ok(Device {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        created_at: r.get(2)?,
                        last_seen_at: r.get(3)?,
                        user_agent: r.get(4)?,
                        remote: r.get(5)?,
                    })
                })?
                .collect()
            })
            .await
    }

    pub async fn revoke(&self, device_id: &str) -> anyhow::Result<bool> {
        let id = device_id.to_owned();
        let sockets = self.sockets.clone();
        let n = self
            .db
            .call(move |c| {
                let tx = c.transaction()?;
                let n = tx.execute(
                    "UPDATE devices SET revoked_at = ?2 WHERE id = ?1 AND revoked_at IS NULL",
                    cui_engine::store::params![id, now_ms()],
                )?;
                tx.execute("DELETE FROM push_subscriptions WHERE device_id = ?1", [&id])?;
                tx.commit()?;
                sockets
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .retain(|s| s.device != id && !s.lifetime.is_closed());
                Ok(n)
            })
            .await?;
        Ok(n > 0)
    }
}

pub fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|pair| {
            let (k, v) = pair.trim().split_once('=')?;
            (k == name).then_some(v)
        })
}

/// Cookies for a fresh device session. `Secure` whenever served over HTTPS (Tailscale Serve).
pub fn session_cookies(token: &str, secure: bool) -> [HeaderValue; 2] {
    let sec = if secure { "; Secure" } else { "" };
    let max_age = 400 * 24 * 3600;
    let session = format!(
        "{SESSION_COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={max_age}{sec}"
    );
    let csrf = format!(
        "{CSRF_COOKIE}={}; SameSite=Strict; Path=/; Max-Age={max_age}{sec}",
        random_token(16)
    );
    [
        HeaderValue::from_str(&session).expect("cookie is ascii"),
        HeaderValue::from_str(&csrf).expect("cookie is ascii"),
    ]
}

pub fn clear_cookies() -> [HeaderValue; 2] {
    [
        HeaderValue::from_static("exui_session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"),
        HeaderValue::from_static("exui_csrf=; SameSite=Strict; Path=/; Max-Age=0"),
    ]
}

/// Remote = not reached through a loopback hostname (e.g. via `*.ts.net`).
pub fn is_remote(headers: &HeaderMap) -> bool {
    request_host(headers).is_none_or(|h| !is_loopback_host(h))
}

/// Authenticated device, inserted into request extensions by `require_auth`.
#[derive(Clone, Debug)]
pub struct AuthedDevice(pub Device);

/// API paths reachable without a session (`policy::RULES` marks the same routes `Public`).
pub(crate) fn is_public_api(method: &Method, path: &str) -> bool {
    matches!(
        (method, path),
        (&Method::POST, "/api/auth/code")
            | (&Method::POST, "/api/auth/exchange")
            | (&Method::GET, "/api/health")
    ) || (method == Method::GET && path.starts_with("/api/auth/code/"))
}

pub async fn require_auth(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let path = req.uri().path().to_owned();
    if !path.starts_with("/api/") || is_public_api(req.method(), &path) {
        return next.run(req).await;
    }
    let headers = req.headers();
    let Some(token) = cookie_value(headers, SESSION_COOKIE) else {
        return ApiError::unauthorized().into_response();
    };
    let Some(device) = state.auth.device_for_token(token).await else {
        return ApiError::unauthorized().into_response();
    };
    let mutating = !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    let is_ws = headers.get(header::UPGRADE).is_some();
    if mutating && !is_ws {
        let cookie = cookie_value(headers, CSRF_COOKIE);
        let header = headers.get(CSRF_HEADER).and_then(|v| v.to_str().ok());
        match (cookie, header) {
            (Some(c), Some(h)) if !c.is_empty() && c == h => {}
            _ => {
                return ApiError::forbidden("Missing or invalid CSRF token. Reload the page.")
                    .into_response();
            }
        }
    }
    req.extensions_mut().insert(AuthedDevice(device));
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn service() -> AuthService {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_app(&dir.path().join("app.db")).unwrap();
        std::mem::forget(dir);
        AuthService::new(db)
    }

    #[tokio::test]
    async fn device_code_flow_is_single_use() {
        let auth = service().await;
        let (id, code) = auth.start_code("iPhone".into(), None, true).unwrap();
        assert!(auth.sign_in_pending());
        assert_eq!(auth.poll_code(&id).unwrap(), None);
        assert!(auth.approve_code("WRONG-1", None).await.is_err());
        auth.approve_code(&code.to_lowercase().replace('-', ""), None)
            .await
            .unwrap();
        assert!(auth.sign_in_pending());
        let token = auth.poll_code(&id).unwrap().expect("approved");
        assert!(!auth.sign_in_pending());
        assert!(auth.poll_code(&id).is_err(), "token is handed out once");
        let device = auth.device_for_token(&token).await.unwrap();
        assert_eq!(device.name, "iPhone");
        assert!(device.remote);
        assert!(auth.revoke(&device.id).await.unwrap());
        assert!(
            auth.device_for_token(&token).await.is_none(),
            "revoked devices are rejected"
        );
    }

    #[tokio::test]
    async fn login_token_works_once() {
        let auth = service().await;
        let t = auth.issue_login_token();
        assert!(auth.sign_in_pending());
        let session = auth
            .exchange_login_token(&t, "Mac", None, false, None)
            .await
            .unwrap();
        assert!(auth.device_for_token(&session).await.is_some());
        assert!(!auth.sign_in_pending());
        assert!(
            auth.exchange_login_token(&t, "Mac", None, false, None)
                .await
                .is_err()
        );
        assert!(auth.device_for_token("not-a-token").await.is_none());
    }

    #[tokio::test]
    async fn repeat_code_keeps_one_active_identity() {
        let auth = service().await;
        let current = auth.create_device("Mac", None, false).await.unwrap();
        let (id, code) = auth
            .start_code("Already signed in".into(), None, false)
            .unwrap();
        auth.approve_code(&code, None).await.unwrap();
        let token = auth.poll_code(&id).unwrap().unwrap();
        assert_eq!(
            auth.finish_code(token.clone(), Some(&current), false)
                .await
                .unwrap(),
            current
        );
        assert!(auth.device_for_token(&token).await.is_none());
        assert_eq!(auth.list_devices().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn cancellation_after_database_admission_cannot_skip_socket_cleanup() {
        use futures_util::FutureExt;
        for policy_change in [true, false] {
            let auth = service().await;
            let token = auth.create_device("Mac", None, false).await.unwrap();
            let id = auth.device_for_token(&token).await.unwrap().id;
            let access = auth.socket_access(&id, policy_change).await.unwrap();
            let (held, acquired) = tokio::sync::oneshot::channel();
            let (release, wait) = std::sync::mpsc::channel();
            let db = auth.db.clone();
            let blocker = tokio::spawn(async move {
                db.call(move |_| {
                    held.send(()).unwrap();
                    wait.recv_timeout(Duration::from_secs(4)).unwrap();
                    Ok(())
                })
                .await
                .unwrap()
            });
            acquired.await.unwrap();
            // Poll through spawn_blocking, then abandon the HTTP future.
            if policy_change {
                assert!(
                    auth.set_remote_policy("view".into(), || {})
                        .now_or_never()
                        .is_none()
                );
            } else {
                assert!(auth.revoke(&id).now_or_never().is_none());
            }
            release.send(()).unwrap();
            blocker.await.unwrap();
            tokio::time::timeout(Duration::from_secs(3), access.closed())
                .await
                .unwrap();
            assert!(auth.socket_access(&id, policy_change).await.is_err());
            assert_eq!(auth.socket_access(&id, false).await.is_ok(), policy_change);
        }
    }

    #[tokio::test]
    async fn rate_limit_kicks_in() {
        let auth = service().await;
        for _ in 0..10 {
            auth.start_code("x".into(), None, false).unwrap();
        }
        assert!(auth.start_code("x".into(), None, false).is_err());
    }

    #[test]
    fn reads_cookies() {
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            HeaderValue::from_static("a=1; exui_session=abc; exui_csrf=xyz"),
        );
        assert_eq!(cookie_value(&h, SESSION_COOKIE), Some("abc"));
        assert_eq!(cookie_value(&h, CSRF_COOKIE), Some("xyz"));
        assert_eq!(cookie_value(&h, "missing"), None);
    }
}
