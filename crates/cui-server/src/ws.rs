//! The multiplexed event WebSocket (`/api/ws`). Commands go over REST (proper errors + CSRF);
//! this socket only streams:
//! - `hello` (build id), `live` (sidebar status of every live session), `sessions_changed`,
//! - `usage` (account quota changes, independent of any session subscription),
//! - `config_changed` (Control Center data changed: `topic`), `job` (long CLI operations),
//! - per subscribed session: `snapshot` (on subscribe/resync), then `event` frames in `seq` order.
//!   Events carry the process `epoch` (= `snapshot.startedAt`): `seq` restarts with each process.
//!
//! Client → server: `{"type":"subscribe","sessionId":..,"since":n?,"epoch":e?}`,
//! `{"type":"unsubscribe",..}`, `{"type":"ping"}`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Extension, State, WebSocketUpgrade};
use axum::response::Response;
use cui_engine::claude::{LiveSession, Subscription};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::{broadcast, mpsc};
use tokio::task::{AbortHandle, JoinSet};

use crate::auth::AuthedDevice;
use crate::state::AppState;

const PING_EVERY: Duration = Duration::from_secs(25);

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientMsg {
    #[serde(rename_all = "camelCase")]
    Subscribe {
        session_id: String,
        since: Option<u64>,
        subscription_id: Option<u64>,
        /// Epoch of `since`.
        epoch: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    Unsubscribe {
        session_id: String,
    },
    Ping,
}

pub async fn handler(
    State(s): State<AppState>,
    Extension(device): Extension<AuthedDevice>,
    ws: WebSocketUpgrade,
) -> crate::error::ApiResult<Response> {
    let access = s.auth.socket_access(&device.0.id, false).await?;
    Ok(ws
        .max_message_size(1024 * 1024)
        .on_upgrade(move |socket| async move {
            tokio::select! {
                biased;
                _ = access.closed() => {},
                _ = client(socket, s, device) => {},
            }
        }))
}

fn event_frame(
    session_id: &str,
    subscription_id: Option<u64>,
    epoch: i64,
    seq: u64,
    payload: &str,
) -> String {
    format!(
        r#"{{"type":"event","sessionId":{},"subscriptionId":{},"epoch":{epoch},"seq":{seq},"event":{payload}}}"#,
        serde_json::Value::from(session_id),
        serde_json::Value::from(subscription_id)
    )
}

async fn client(socket: WebSocket, s: AppState, device: AuthedDevice) {
    let (mut sink, mut stream) = socket.split();
    let (out_tx, mut out_rx) = mpsc::channel::<String>(2048);
    let writer = async move {
        let mut ping = tokio::time::interval(PING_EVERY);
        ping.tick().await;
        loop {
            tokio::select! {
                msg = out_rx.recv() => match msg {
                    Some(text) => if sink.send(Message::Text(text.into())).await.is_err() { break },
                    None => break,
                },
                _ = ping.tick() => if sink.send(Message::Ping(Default::default())).await.is_err() { break },
            }
        }
    };

    let mut usage_rx = s.engine.control.probes.subscribe_usage();
    let mut status_rx = s.engine.sessions.subscribe_status();
    let sessions = s.engine.sessions.clone();
    let hello = move || {
        json!({
            "type": "hello",
            "buildId": s.site.build_id,
            "device": device.0.name,
            "live": sessions.statuses(),
        })
    };
    let _ = out_tx.send(hello().to_string()).await;

    // Global feeds: live status of all sessions and index changes.
    let mut changed_rx = s.engine.sessions_changed.subscribe();
    let mut config_rx = s.engine.config_changed.subscribe();
    let mut jobs_rx = s.engine.control.jobs.subscribe();
    let global_tx = out_tx.clone();
    let global = async move {
        loop {
            tokio::select! {
                st = status_rx.recv() => match st {
                    Ok(status) => { let _ = global_tx.send(json!({"type": "live", "status": status}).to_string()).await; }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        // Drop the tail of the stale backlog and replace the entire live set.
                        status_rx = status_rx.resubscribe();
                        if global_tx.send(hello().to_string()).await.is_err() { break; }
                    }
                    Err(_) => break,
                },
                ids = changed_rx.recv() => match ids {
                    Ok(ids) => { let _ = global_tx.send(json!({"type": "sessions_changed", "ids": ids}).to_string()).await; }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        let _ = global_tx.send(json!({"type": "sessions_changed", "ids": []}).to_string()).await;
                    }
                    Err(_) => break,
                },
                topic = config_rx.recv() => match topic {
                    Ok(topic) => { let _ = global_tx.send(json!({"type": "config_changed", "topic": topic}).to_string()).await; }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        let _ = global_tx.send(json!({"type": "config_changed", "topic": "all"}).to_string()).await;
                    }
                    Err(_) => break,
                },
                changed = usage_rx.changed() => {
                    if changed.is_err() { break; }
                    let usage = usage_rx.borrow_and_update().clone();
                    let _ = global_tx.send(json!({"type": "usage", "usage": usage}).to_string()).await;
                }
                job = jobs_rx.recv() => match job {
                    Ok(job) => { let _ = global_tx.send(json!({"type": "job", "job": job}).to_string()).await; }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                },
            }
        }
    };

    // Cancelling the connection drops both socket halves and aborts every forwarder.
    let incoming = async move {
        let mut tasks = JoinSet::new();
        let mut subs: HashMap<String, AbortHandle> = HashMap::new();
        while let Some(Ok(msg)) = stream.next().await {
            while tasks.try_join_next().is_some() {}
            let text = match msg {
                Message::Text(t) => t,
                Message::Close(_) => break,
                _ => continue,
            };
            let Ok(cmd) = serde_json::from_str::<ClientMsg>(text.as_str()) else {
                continue;
            };
            match cmd {
                ClientMsg::Ping => {
                    let _ = out_tx.send(r#"{"type":"pong"}"#.to_owned()).await;
                }
                ClientMsg::Unsubscribe { session_id } => {
                    if let Some(h) = subs.remove(&session_id) {
                        h.abort();
                    }
                }
                ClientMsg::Subscribe {
                    session_id,
                    since,
                    epoch,
                    subscription_id,
                } => {
                    if let Some(h) = subs.remove(&session_id) {
                        h.abort();
                    }
                    match s.engine.sessions.get(&session_id) {
                        Some(live) => {
                            subs.insert(
                                session_id.clone(),
                                tasks.spawn(forward(
                                    live,
                                    since,
                                    epoch,
                                    subscription_id,
                                    out_tx.clone(),
                                )),
                            );
                        }
                        None => {
                            let _ = out_tx
                                .send(
                                    json!({"type": "not_live", "sessionId": session_id, "subscriptionId":subscription_id})
                                        .to_string(),
                                )
                                .await;
                        }
                    }
                }
            }
        }
    };
    tokio::select! { _ = writer => {}, _ = global => {}, _ = incoming => {} }
}

async fn forward(
    live: LiveSession,
    since: Option<u64>,
    epoch: Option<i64>,
    subscription_id: Option<u64>,
    out: mpsc::Sender<String>,
) {
    let id = live.id.clone();
    let (sub, _guard) = if subscription_id.is_some() {
        live.subscribe_view(since, epoch)
    } else {
        live.subscribe(since, epoch)
    };
    let (mut last, mut rx) = match sub {
        Subscription::Replay { backlog, rx } => {
            let mut last = since.unwrap_or(0);
            for (seq, payload) in backlog {
                if out
                    .send(event_frame(&id, subscription_id, live.epoch, seq, &payload))
                    .await
                    .is_err()
                {
                    return;
                }
                last = seq;
            }
            (last, rx)
        }
        Subscription::Resync { snapshot, rx } => {
            let last = snapshot.last_seq;
            let frame = json!({"type": "snapshot", "sessionId": id,"subscriptionId": subscription_id, "snapshot": snapshot});
            if out.send(frame.to_string()).await.is_err() {
                return;
            }
            (last, rx)
        }
    };
    loop {
        match rx.recv().await {
            Ok((seq, payload)) => {
                if seq <= last {
                    continue; // already delivered via backlog/snapshot
                }
                last = seq;
                if out
                    .send(event_frame(&id, subscription_id, live.epoch, seq, &payload))
                    .await
                    .is_err()
                {
                    return;
                }
            }
            Err(broadcast::error::RecvError::Lagged(_)) => {
                // Too slow to keep up: start over from a fresh snapshot.
                let snapshot = Arc::new(live.view_snapshot());
                last = snapshot.last_seq;
                let frame = json!({"type": "snapshot", "sessionId": id,"subscriptionId": subscription_id, "snapshot": *snapshot});
                if out.send(frame.to_string()).await.is_err() {
                    return;
                }
            }
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn frames_are_valid_json() {
        let f = super::event_frame(
            "a\"b",
            Some(42),
            1_796_626_800_000,
            7,
            r#"{"type":"state"}"#,
        );
        let v: serde_json::Value = serde_json::from_str(&f).unwrap();
        assert_eq!(v["sessionId"], "a\"b");
        assert_eq!(v["epoch"], 1_796_626_800_000i64);
        assert_eq!(v["subscriptionId"], 42);
        assert_eq!(v["seq"], 7);
        assert_eq!(v["event"]["type"], "state");
    }
}
