//! Web Push: a notification on your phone or Mac when Codex needs you or finishes a long turn,
//! even while ExUI isn't open. Opt-in per device (the device subscribes from Appearance).
//!
//! - Subscriptions follow RFC 8030; the server authenticates with VAPID (RFC 8292, ES256) using a
//!   key pair generated once and kept in app.db.
//! - Payloads are encrypted for the device (RFC 8291, `aes128gcm`): the push service (Apple,
//!   Google, Mozilla, Microsoft) relays them but can't read them.
//! - Only well-known push services are accepted as endpoints, so a signed-in device can't make
//!   the Mac send requests to arbitrary hosts.
//! - Notifications wait `NOTIFY_DELAY` first: answered at the Mac in time, the phone stays quiet.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use cui_engine::claude::{LiveStatus, RunState};
use cui_engine::store::{Db, now_ms};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use ring::{aead, agreement, hkdf};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// `kv` key of the VAPID private key (PKCS#8, base64).
const VAPID_KEY: &str = "push.vapid.pkcs8";
/// RFC 8292 asks for a contact; a generic one (no personal details leave the Mac).
const VAPID_SUBJECT: &str = "mailto:exui@localhost";
/// How long a VAPID token is valid (the RFC allows up to 24 h).
const VAPID_TTL: Duration = Duration::from_secs(12 * 3600);
/// How long a push service keeps a message for a device that's offline.
const MESSAGE_TTL: Duration = Duration::from_secs(4 * 3600);
/// The one record of a message (RFC 8188): payload + delimiter + tag must fit.
const RECORD_SIZE: u32 = 4096;
/// Payloads stay well under what every push service accepts.
const MAX_PAYLOAD: usize = 3000;
const SEND_TIMEOUT: Duration = Duration::from_secs(15);
/// Wait this long before notifying: answered (or back to work) at the Mac by then, no push.
pub const NOTIFY_DELAY: Duration = Duration::from_secs(20);
/// "Codex finished" only for turns at least this long (short replies you were watching anyway).
pub const FINISHED_MIN_TURN: Duration = Duration::from_secs(60);

/// Push services this server will send to (exact hosts, or a suffix starting with '.').
const PUSH_HOSTS: &[&str] = &[
    "web.push.apple.com",
    ".push.apple.com",
    "fcm.googleapis.com",
    "updates.push.services.mozilla.com",
    ".push.services.mozilla.com",
    ".notify.windows.com",
];

#[derive(Debug, Clone, Deserialize)]
pub struct SubscriptionKeys {
    pub p256dh: String,
    pub auth: String,
}

/// What `PushSubscription.toJSON()` gives the browser.
#[derive(Debug, Clone, Deserialize)]
pub struct Subscription {
    pub endpoint: String,
    pub keys: SubscriptionKeys,
}

/// What the service worker shows (`web/public/sw.js`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub title: String,
    pub body: String,
    pub session_id: Option<String>,
    /// Replaces an earlier notification with the same tag (one per session).
    pub tag: Option<String>,
    /// Sessions waiting for you now (the app icon's badge).
    pub waiting: Option<usize>,
    #[serde(skip)]
    pub urgent: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct Recipient {
    device: String,
    endpoint: String,
    p256dh: Vec<u8>,
    auth: Vec<u8>,
    created_at: i64,
}

struct Pending(Arc<AtomicUsize>);

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

pub struct Push {
    pending: Arc<AtomicUsize>,
    db: Db,
    key: EcdsaKeyPair,
    /// The VAPID public key, base64url (the browser's `applicationServerKey`).
    public_key: String,
    rng: SystemRandom,
    client: reqwest::Client,
}

impl Push {
    /// Loads the VAPID key pair, creating it on first use.
    pub async fn load(db: Db) -> Result<Self> {
        let rng = SystemRandom::new();
        let pkcs8 = match db.kv_get(VAPID_KEY).await? {
            Some(b64) => STANDARD.decode(b64).context("stored VAPID key")?,
            None => {
                let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
                    .map_err(|_| anyhow!("couldn't create a VAPID key"))?;
                db.kv_set(VAPID_KEY, &STANDARD.encode(doc.as_ref())).await?;
                doc.as_ref().to_vec()
            }
        };
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &pkcs8, &rng)
            .map_err(|e| anyhow!("stored VAPID key is unusable: {e}"))?;
        let public_key = URL_SAFE_NO_PAD.encode(key.public_key().as_ref());
        let client = reqwest::Client::builder()
            .timeout(SEND_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            pending: Arc::default(),
            db,
            key,
            public_key,
            rng,
            client,
        })
    }

    fn hold_notification(&self) -> Pending {
        self.pending.fetch_add(1, Ordering::AcqRel);
        Pending(self.pending.clone())
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire) != 0
    }

    pub fn public_key(&self) -> &str {
        &self.public_key
    }

    /// Stores `device`'s subscription (one per device: a new one replaces the old).
    pub async fn subscribe(&self, device: &str, sub: Subscription) -> Result<()> {
        check_endpoint(&sub.endpoint)?;
        let p256dh = URL_SAFE_NO_PAD
            .decode(sub.keys.p256dh.trim_end_matches('='))
            .context("keys.p256dh")?;
        let auth = URL_SAFE_NO_PAD
            .decode(sub.keys.auth.trim_end_matches('='))
            .context("keys.auth")?;
        if p256dh.len() != 65 || p256dh[0] != 4 || auth.len() != 16 {
            bail!("The subscription's keys have the wrong size.");
        }
        let device = device.to_owned();
        self.db
            .call(move |c| {
                let tx = c.transaction()?;
                tx.execute("DELETE FROM push_subscriptions WHERE device_id = ?1 OR endpoint = ?2", cui_engine::store::params![device, sub.endpoint])?;
                tx.execute(
                    "INSERT INTO push_subscriptions(endpoint, device_id, p256dh, auth, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                    cui_engine::store::params![sub.endpoint, device, p256dh, auth, now_ms()],
                )?;
                tx.commit()
            })
            .await
    }

    pub async fn unsubscribe(&self, device: &str) -> Result<()> {
        let device = device.to_owned();
        self.db
            .call(move |c| {
                c.execute(
                    "DELETE FROM push_subscriptions WHERE device_id = ?1",
                    [device],
                )
                .map(|_| ())
            })
            .await
    }

    pub async fn is_subscribed(&self, device: &str) -> Result<bool> {
        Ok(!self.recipients(Some(device)).await?.is_empty())
    }

    pub async fn endpoint_hash(&self, device: &str) -> Result<Option<String>> {
        Ok(self
            .recipients(Some(device))
            .await?
            .first()
            .map(|s| crate::auth::hash_token(&s.endpoint)))
    }

    async fn recipients(&self, device: Option<&str>) -> Result<Vec<Recipient>> {
        let only = device.map(str::to_owned);
        self.db
            .call(move |c| {
                crate::auth::prune_subscriptions(c)?;
                let mut st = c.prepare(
                    "SELECT p.device_id, p.endpoint, p.p256dh, p.auth, p.created_at
                 FROM push_subscriptions p JOIN devices d ON d.id = p.device_id
                 WHERE d.revoked_at IS NULL
                   AND d.last_seen_at >= CASE WHEN d.remote THEN ?2 ELSE ?3 END
                   AND (?1 IS NULL OR p.device_id = ?1)",
                )?;
                st.query_map(
                    cui_engine::store::params![
                        only,
                        crate::auth::active_since(true),
                        crate::auth::active_since(false)
                    ],
                    |r| {
                        Ok(Recipient {
                            device: r.get(0)?,
                            endpoint: r.get(1)?,
                            p256dh: r.get(2)?,
                            auth: r.get(3)?,
                            created_at: r.get(4)?,
                        })
                    },
                )?
                .collect()
            })
            .await
    }

    /// Sends to active devices only. Recheck between sends since a relay can
    /// take seconds to answer while the next device signs out or resubscribes.
    pub async fn send_all(&self, msg: &Message, device: Option<&str>) -> usize {
        let subs = match self.recipients(device).await {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!(error = %e, "push: couldn't read subscriptions");
                return 0;
            }
        };
        let payload = match serde_json::to_vec(msg) {
            Ok(p) if p.len() <= MAX_PAYLOAD => p,
            _ => return 0,
        };
        let mut sent = 0;
        for sub in subs {
            if !self
                .recipients(Some(&sub.device))
                .await
                .is_ok_and(|rows| rows.contains(&sub))
            {
                continue;
            }
            match self
                .send(&sub.endpoint, &sub.p256dh, &sub.auth, &payload, msg)
                .await
            {
                Ok(()) => sent += 1,
                Err(SendError::Gone) => {
                    tracing::info!("push: a subscription expired; removing it");
                    let _ = self
                        .db
                        .call(move |c| {
                            c.execute(
                                "DELETE FROM push_subscriptions WHERE endpoint=?1 AND device_id=?2 AND created_at=?3 AND p256dh=?4 AND auth=?5",
                                cui_engine::store::params![sub.endpoint, sub.device, sub.created_at, sub.p256dh, sub.auth],
                            )
                            .map(|_| ())
                        })
                        .await;
                }
                Err(SendError::Other(e)) => tracing::warn!(error = %e, "push: send failed"),
            }
        }
        sent
    }

    async fn send(
        &self,
        endpoint: &str,
        p256dh: &[u8],
        auth: &[u8],
        payload: &[u8],
        msg: &Message,
    ) -> Result<(), SendError> {
        check_endpoint(endpoint).map_err(SendError::Other)?;
        let ua_public: [u8; 65] = p256dh
            .try_into()
            .map_err(|_| SendError::Other(anyhow!("bad p256dh")))?;
        let auth: [u8; 16] = auth
            .try_into()
            .map_err(|_| SendError::Other(anyhow!("bad auth secret")))?;
        let body = encrypt(payload, &ua_public, &auth, &self.rng).map_err(SendError::Other)?;
        let jwt = self.vapid_token(endpoint).map_err(SendError::Other)?;
        let mut req = self
            .client
            .post(endpoint)
            .header("TTL", MESSAGE_TTL.as_secs().to_string())
            .header("Content-Encoding", "aes128gcm")
            .header("Content-Type", "application/octet-stream")
            .header("Urgency", if msg.urgent { "high" } else { "normal" })
            .header(
                "Authorization",
                format!("vapid t={jwt}, k={}", self.public_key),
            )
            .body(body);
        if let Some(topic) = msg.session_id.as_deref().map(topic_for) {
            // A newer message for the same session replaces one still waiting for the device.
            req = req.header("Topic", topic);
        }
        let res = req.send().await.map_err(|e| SendError::Other(e.into()))?;
        match res.status().as_u16() {
            200..=299 => Ok(()),
            404 | 410 => Err(SendError::Gone),
            code => Err(SendError::Other(anyhow!("push service answered {code}"))),
        }
    }

    /// A VAPID JWT for the push service that serves `endpoint` (RFC 8292).
    fn vapid_token(&self, endpoint: &str) -> Result<String> {
        let url = reqwest::Url::parse(endpoint)?;
        let aud = url.origin().ascii_serialization();
        let exp = (now_ms() / 1000) + VAPID_TTL.as_secs() as i64;
        let header = URL_SAFE_NO_PAD.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = URL_SAFE_NO_PAD.encode(serde_json::to_vec(
            &json!({"aud": aud, "exp": exp, "sub": VAPID_SUBJECT}),
        )?);
        let signing_input = format!("{header}.{claims}");
        let sig = self
            .key
            .sign(&self.rng, signing_input.as_bytes())
            .map_err(|_| anyhow!("couldn't sign the VAPID token"))?;
        Ok(format!(
            "{signing_input}.{}",
            URL_SAFE_NO_PAD.encode(sig.as_ref())
        ))
    }
}

enum SendError {
    /// The push service no longer knows this subscription (404/410): forget it.
    Gone,
    Other(anyhow::Error),
}

/// Only https endpoints of known push services.
fn check_endpoint(endpoint: &str) -> Result<()> {
    let url = reqwest::Url::parse(endpoint).context("The push endpoint isn't a URL.")?;
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let known = PUSH_HOSTS.iter().any(|h| {
        if let Some(suffix) = h.strip_prefix('.') {
            host.ends_with(&format!(".{suffix}"))
        } else {
            host == *h
        }
    });
    if url.scheme() != "https" || !known || url.port().is_some_and(|p| p != 443) {
        bail!("That push service isn't supported.");
    }
    Ok(())
}

/// RFC 8030 `Topic`: up to 32 base64url characters.
fn topic_for(session_id: &str) -> String {
    session_id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(32)
        .collect()
}

// ------------------------------------------------------------------ RFC 8291 (aes128gcm)

struct Len(usize);

impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

fn hkdf_expand(prk: &hkdf::Prk, info: &[&[u8]], out: &mut [u8]) -> Result<()> {
    prk.expand(info, Len(out.len()))
        .and_then(|okm| okm.fill(out))
        .map_err(|_| anyhow!("HKDF expand"))
}

/// The content encryption key and nonce for one message (RFC 8291 §3.4).
fn derive_keys(
    ecdh_secret: &[u8],
    auth_secret: &[u8; 16],
    ua_public: &[u8; 65],
    as_public: &[u8; 65],
    salt: &[u8; 16],
) -> Result<([u8; 16], [u8; 12])> {
    let prk_key = hkdf::Salt::new(hkdf::HKDF_SHA256, auth_secret).extract(ecdh_secret);
    let mut ikm = [0u8; 32];
    hkdf_expand(
        &prk_key,
        &[b"WebPush: info\0", ua_public, as_public],
        &mut ikm,
    )?;
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(&ikm);
    let mut cek = [0u8; 16];
    hkdf_expand(&prk, &[b"Content-Encoding: aes128gcm\0"], &mut cek)?;
    let mut nonce = [0u8; 12];
    hkdf_expand(&prk, &[b"Content-Encoding: nonce\0"], &mut nonce)?;
    Ok((cek, nonce))
}

/// The record header: salt, record size, key id length and the server's public key (RFC 8188).
fn header(salt: &[u8; 16], as_public: &[u8; 65]) -> Vec<u8> {
    let mut h = Vec::with_capacity(16 + 4 + 1 + 65);
    h.extend_from_slice(salt);
    h.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    h.push(65);
    h.extend_from_slice(as_public);
    h
}

/// One record: the payload, the last-record delimiter (0x02), sealed with AES-128-GCM.
fn seal(cek: &[u8; 16], nonce: [u8; 12], plaintext: &[u8]) -> Result<Vec<u8>> {
    let key = aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::AES_128_GCM, cek).map_err(|_| anyhow!("AES key"))?,
    );
    let mut record = Vec::with_capacity(plaintext.len() + 1 + aead::AES_128_GCM.tag_len());
    record.extend_from_slice(plaintext);
    record.push(0x02);
    key.seal_in_place_append_tag(
        aead::Nonce::assume_unique_for_key(nonce),
        aead::Aad::empty(),
        &mut record,
    )
    .map_err(|_| anyhow!("AES-GCM seal"))?;
    Ok(record)
}

/// Encrypts `plaintext` for the device whose subscription keys are `ua_public` / `auth_secret`.
fn encrypt(
    plaintext: &[u8],
    ua_public: &[u8; 65],
    auth_secret: &[u8; 16],
    rng: &dyn SecureRandom,
) -> Result<Vec<u8>> {
    if plaintext.len() + 1 + aead::AES_128_GCM.tag_len() > RECORD_SIZE as usize {
        bail!("push payload too large");
    }
    let mut salt = [0u8; 16];
    rng.fill(&mut salt).map_err(|_| anyhow!("random salt"))?;
    let as_private = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, rng)
        .map_err(|_| anyhow!("ECDH key"))?;
    let as_public: [u8; 65] = as_private
        .compute_public_key()
        .map_err(|_| anyhow!("ECDH public key"))?
        .as_ref()
        .try_into()
        .map_err(|_| anyhow!("ECDH public key size"))?;
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, ua_public);
    let ecdh_secret = agreement::agree_ephemeral(as_private, &peer, |s| s.to_vec())
        .map_err(|_| anyhow!("ECDH with the device key failed"))?;
    let (cek, nonce) = derive_keys(&ecdh_secret, auth_secret, ua_public, &as_public, &salt)?;
    let mut out = header(&salt, &as_public);
    out.extend(seal(&cek, nonce, plaintext)?);
    Ok(out)
}

// ------------------------------------------------------------------ when to notify

/// Watches every session's state and notifies subscribed devices:
/// - "Codex needs your input" when a session starts waiting and still waits `NOTIFY_DELAY` later;
/// - "Codex finished" when a turn of at least `FINISHED_MIN_TURN` ends and nothing new started
///   within `NOTIFY_DELAY`.
pub fn spawn_notifier(push: Arc<Push>, sessions: cui_engine::SessionManager) {
    let mut rx = sessions.subscribe_status();
    tokio::spawn(async move {
        let mut tracker = Reminders::default();
        loop {
            match rx.recv().await {
                Ok(status) => tracker.observe(&push, &sessions, status),
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    rx = rx.resubscribe();
                    let statuses = sessions.statuses();
                    tracker
                        .0
                        .retain(|id, _| statuses.iter().any(|s| &s.session_id == id));
                    for status in statuses {
                        tracker.observe(&push, &sessions, status);
                    }
                }
                Err(_) => break,
            }
        }
    });
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    NeedsYou,
    Finished,
}

#[derive(Default)]
struct Reminders(HashMap<String, Watch>);

struct Watch {
    status: LiveStatus,
    working_since: Option<Instant>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

fn same_transition(a: &LiveStatus, b: &LiveStatus) -> bool {
    a.session_id == b.session_id
        && a.epoch == b.epoch
        && a.transition == b.transition
        && a.state == b.state
        && a.first_request == b.first_request
}

impl Reminders {
    fn observe(
        &mut self,
        push: &Arc<Push>,
        sessions: &cui_engine::SessionManager,
        status: LiveStatus,
    ) {
        let id = status.session_id.clone();
        if status.kind != "chat" || status.state == RunState::Exited {
            self.0.remove(&id);
            return;
        }
        if self
            .0
            .get(&id)
            .is_some_and(|w| same_transition(&w.status, &status))
        {
            return;
        }
        // Cancels the preceding timer (also when the next request is already pending).
        let mut working_since = self
            .0
            .remove(&id)
            .filter(|w| w.status.epoch == status.epoch)
            .and_then(|w| w.working_since);
        let kind = match status.state {
            RunState::Running => {
                working_since.get_or_insert_with(Instant::now);
                None
            }
            RunState::AwaitingInput => Some(Kind::NeedsYou),
            RunState::Idle => working_since
                .take()
                .filter(|t| t.elapsed() >= FINISHED_MIN_TURN)
                .map(|_| Kind::Finished),
            _ => {
                working_since = None;
                None
            }
        };
        let task = kind.map(|kind| schedule(push.clone(), sessions.clone(), status.clone(), kind));
        self.0.insert(
            id,
            Watch {
                status,
                working_since,
                task,
            },
        );
    }
}

fn schedule(
    push: Arc<Push>,
    sessions: cui_engine::SessionManager,
    status: LiveStatus,
    kind: Kind,
) -> tokio::task::JoinHandle<()> {
    // Take the guard before spawning so update admission sees even a timer
    // that hasn't had its first poll. Cancellation also drops the guard.
    let pending = push.hold_notification();
    tokio::spawn(async move {
        let _pending = pending;
        if push
            .recipients(None)
            .await
            .is_ok_and(|recipients| recipients.is_empty())
        {
            return;
        }
        tokio::time::sleep(NOTIFY_DELAY).await;
        let statuses = sessions.statuses();
        let Some(status) = statuses.iter().find(|s| same_transition(s, &status)) else {
            return;
        };
        let waiting = statuses
            .iter()
            .filter(|s| s.state == RunState::AwaitingInput)
            .count();
        let title = status.title.clone().unwrap_or_else(|| {
            let folder = std::path::Path::new(&status.cwd)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            format!("A session in {folder}")
        });
        let msg = match kind {
            Kind::NeedsYou => Message {
                title: "Codex needs your input".into(),
                body: title,
                session_id: Some(status.session_id.clone()),
                tag: Some(status.session_id.clone()),
                waiting: Some(waiting),
                urgent: true,
            },
            Kind::Finished => Message {
                title: "Codex finished".into(),
                body: title,
                session_id: Some(status.session_id.clone()),
                tag: Some(status.session_id.clone()),
                waiting: Some(waiting),
                urgent: false,
            },
        };
        push.send_all(&msg, None).await;
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn push_with_devices() -> Arc<Push> {
        let db = Db::open_memory(&cui_engine::store::APP_MIGRATIONS.join(";\n")).unwrap();
        db.call(|c| {
            for (id,remote,days,revoked) in [
                ("remote",true,29,false), ("local",false,364,false),
                ("old-phone",true,31,false), ("old-mac",false,366,false),
                ("gone",false,0,true)
            ] {
                let then = now_ms() - days * 86_400_000_i64;
                c.execute("INSERT INTO devices(id,name,token_hash,created_at,last_seen_at,remote,revoked_at) VALUES (?1,?1,?1,?2,?2,?3,?4)",
                    cui_engine::store::params![id,then,remote,revoked.then_some(then)])?;
                c.execute("INSERT INTO push_subscriptions VALUES (?1,?1,X'00',X'01',?2)",cui_engine::store::params![id,then])?;
            }
            Ok(())
        }).await.unwrap();
        Arc::new(Push::load(db).await.unwrap())
    }

    #[tokio::test]
    async fn recipient_lookup_rechecks_device_expiry_and_revocation_without_touching_last_seen() {
        let push = push_with_devices().await;
        let mut ids: Vec<_> = push
            .recipients(None)
            .await
            .unwrap()
            .into_iter()
            .map(|s| s.device)
            .collect();
        ids.sort();
        assert_eq!(ids, ["local", "remote"]);
        assert!(push.is_subscribed("remote").await.unwrap());
        assert!(!push.is_subscribed("old-phone").await.unwrap());
        let auth = crate::auth::AuthService::new(push.db.clone());
        assert_eq!(auth.list_devices().await.unwrap().len(), 2);
        auth.revoke("local").await.unwrap();
        assert!(!push.is_subscribed("local").await.unwrap());
        push.db.call(|c| {
            let (number, last):(i64,i64) = c.query_row(
                "SELECT count(*), max(last_seen_at) FROM push_subscriptions p JOIN devices d ON d.id=p.device_id",[],
                |r| Ok((r.get(0)?,r.get(1)?)))?;
            assert_eq!(number,1);
            assert!(last <= now_ms()-29 * 86_400_000_i64);
            Ok(())
        }).await.unwrap();
    }

    #[tokio::test]
    async fn reminders_are_bound_to_one_wait_and_hold_restart_until_done_or_aborted() {
        let push = push_with_devices().await;
        let sessions = cui_engine::SessionManager::new(
            push.db.clone(),
            cui_engine::env::EnvSnapshot {
                vars: Default::default(),
                source: "test".into(),
                captured_at_ms: 0,
            },
            None,
            Default::default(),
        );
        let mut reminders = Reminders::default();
        let mut s = LiveStatus {
            session_id: "chat".into(),
            cwd: "/".into(),
            title: None,
            pending: 1,
            kind: "chat".into(),
            state: RunState::AwaitingInput,
            epoch: 1,
            transition: 11,
            first_request: Some(("a".into(), 1)),
        };
        reminders.observe(&push, &sessions, s.clone());
        let first = reminders.0["chat"].task.as_ref().unwrap().abort_handle();
        assert!(push.has_pending());
        s.title = Some("Updated".into());
        reminders.observe(&push, &sessions, s.clone());
        assert_eq!(reminders.0["chat"].task.as_ref().unwrap().id(), first.id());
        let previous = s.clone();
        s.first_request = Some(("b".into(), 2));
        s.transition += 1;
        assert!(!same_transition(&previous, &s));
        reminders.observe(&push, &sessions, s.clone());
        tokio::task::yield_now().await;
        assert!(first.is_finished());
        assert_eq!(push.pending.load(Ordering::Acquire), 1);
        s.first_request = None;
        s.state = RunState::Running;
        reminders.observe(&push, &sessions, s.clone());
        tokio::task::yield_now().await;
        assert!(!push.has_pending());
        reminders.0.get_mut("chat").unwrap().working_since =
            Some(Instant::now() - FINISHED_MIN_TURN);
        s.state = RunState::Idle;
        reminders.observe(&push, &sessions, s.clone());
        assert!(push.has_pending());
        let mut restarted = s.clone();
        restarted.epoch += 1;
        assert!(!same_transition(&s, &restarted));
        s.state = RunState::Exited;
        reminders.observe(&push, &sessions, s);
        tokio::task::yield_now().await;
        assert!(!push.has_pending());
    }

    fn b64(s: &str) -> Vec<u8> {
        URL_SAFE_NO_PAD.decode(s).unwrap()
    }

    // RFC 8291, Appendix A.
    const AS_PUBLIC: &str =
        "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8";
    const UA_PUBLIC: &str =
        "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
    const SALT: &str = "DGv6ra1nlYgDCS1FRnbzlw";
    const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";
    const ECDH: &str = "kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs";
    const PLAINTEXT: &str = "V2hlbiBJIGdyb3cgdXAsIEkgd2FudCB0byBiZSBhIHdhdGVybWVsb24";

    fn arr<const N: usize>(v: Vec<u8>) -> [u8; N] {
        v.try_into().unwrap()
    }

    #[test]
    fn derives_the_rfc_8291_key_and_nonce() {
        let (cek, nonce) = derive_keys(
            &b64(ECDH),
            &arr(b64(AUTH)),
            &arr(b64(UA_PUBLIC)),
            &arr(b64(AS_PUBLIC)),
            &arr(b64(SALT)),
        )
        .unwrap();
        assert_eq!(URL_SAFE_NO_PAD.encode(cek), "oIhVW04MRdy2XN9CiKLxTg");
        assert_eq!(URL_SAFE_NO_PAD.encode(nonce), "4h_95klXJ5E_qnoN");
    }

    #[test]
    fn seals_the_rfc_8291_record_and_header() {
        let ct = seal(
            &arr(b64("oIhVW04MRdy2XN9CiKLxTg")),
            arr(b64("4h_95klXJ5E_qnoN")),
            &b64(PLAINTEXT),
        )
        .unwrap();
        assert_eq!(
            URL_SAFE_NO_PAD.encode(ct),
            "8pfeW0KbunFT06SuDKoJH9Ql87S1QUrdirN6GcG7sFz1y1sqLgVi1VhjVkHsUoEsbI_0LpXMuGvnzQ"
        );
        let h = header(&arr(b64(SALT)), &arr(b64(AS_PUBLIC)));
        assert_eq!(
            URL_SAFE_NO_PAD.encode(h),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8"
        );
    }

    /// A device (its own key pair and auth secret) can decrypt what `encrypt` produced.
    #[test]
    fn a_device_can_decrypt_a_message() {
        let rng = SystemRandom::new();
        let device = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).unwrap();
        let ua_public: [u8; 65] = device
            .compute_public_key()
            .unwrap()
            .as_ref()
            .try_into()
            .unwrap();
        let mut auth = [0u8; 16];
        rng.fill(&mut auth).unwrap();
        let msg = br#"{"title":"Codex needs your input"}"#;
        let body = encrypt(msg, &ua_public, &auth, &rng).unwrap();

        let salt: [u8; 16] = body[..16].try_into().unwrap();
        assert_eq!(
            u32::from_be_bytes(body[16..20].try_into().unwrap()),
            RECORD_SIZE
        );
        assert_eq!(body[20], 65);
        let as_public: [u8; 65] = body[21..86].try_into().unwrap();
        let ecdh = agreement::agree_ephemeral(
            device,
            &agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, as_public),
            |s| s.to_vec(),
        )
        .unwrap();
        let (cek, nonce) = derive_keys(&ecdh, &auth, &ua_public, &as_public, &salt).unwrap();
        let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek).unwrap());
        let mut record = body[86..].to_vec();
        let plain = key
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::empty(),
                &mut record,
            )
            .unwrap();
        assert_eq!(plain.last(), Some(&0x02));
        assert_eq!(&plain[..plain.len() - 1], msg);
    }

    #[test]
    fn only_known_push_services_are_accepted() {
        for ok in [
            "https://web.push.apple.com/QGuQyavXutnMH",
            "https://fcm.googleapis.com/fcm/send/abc",
            "https://updates.push.services.mozilla.com/wpush/v2/x",
            "https://db5p.notify.windows.com/w/?token=x",
        ] {
            assert!(check_endpoint(ok).is_ok(), "{ok}");
        }
        for bad in [
            "http://web.push.apple.com/x",
            "https://web.push.apple.com.evil.example/x",
            "https://127.0.0.1/x",
            "https://localhost:7700/api/sessions",
            "https://fcm.googleapis.com:8443/x",
            "https://evilpush.apple.com.attacker.net/",
            "not a url",
        ] {
            assert!(check_endpoint(bad).is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn the_vapid_token_is_a_signed_es256_jwt_for_the_push_service() {
        let db = Db::open_memory(&cui_engine::store::APP_MIGRATIONS.join(";\n")).unwrap();
        let push = Push::load(db).await.unwrap();
        let token = push.vapid_token("https://web.push.apple.com/abc").unwrap();
        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3);
        let claims: serde_json::Value = serde_json::from_slice(&b64(parts[1])).unwrap();
        assert_eq!(claims["aud"], "https://web.push.apple.com");
        assert_eq!(claims["sub"], VAPID_SUBJECT);
        let public = ring::signature::UnparsedPublicKey::new(
            &ring::signature::ECDSA_P256_SHA256_FIXED,
            b64(push.public_key()),
        );
        public
            .verify(
                format!("{}.{}", parts[0], parts[1]).as_bytes(),
                &b64(parts[2]),
            )
            .expect("signature verifies with the advertised public key");
    }
}
