//! Account quota is shared across tabs and chats. Keep only the fields the UI needs in memory.
//! A full read is authoritative, but a session can supply a newer, sparse update while it runs.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::sync::watch;

use super::probe::ProbeError;
use crate::store::now_ms;

const READ_CACHE: Duration = Duration::from_secs(5);
const WINDOWS: [&str; 2] = ["primary", "secondary"];

#[derive(Default)]
struct State {
    generation: u64,
    account_id: Option<String>,
    last_read: Option<Instant>,
    snapshot: Value,
}

impl State {
    fn stamp(&self) -> i64 {
        now_ms().max(self.snapshot["observedAt"].as_i64().unwrap_or(0) + 1)
    }

    fn recent(&self) -> bool {
        let now = now_ms() / 1000;
        self.last_read.is_some_and(|at| at.elapsed() < READ_CACHE)
            && !WINDOWS.iter().any(|key| {
                let window = &self.snapshot["rate_limits"][*key];
                window["resets_at"].as_i64().is_some_and(|reset| {
                    reset <= now && reset > window["observedAt"].as_i64().unwrap_or(0) / 1000
                })
            })
    }
}

pub(crate) struct UsageFeed {
    state: Mutex<State>,
    // Only competing pollers wait for the CLI. Stream updates never take this lock.
    polling: tokio::sync::Mutex<()>,
    updates: watch::Sender<Value>,
}

impl Default for UsageFeed {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            polling: tokio::sync::Mutex::default(),
            updates: watch::channel(Value::Null).0,
        }
    }
}

impl UsageFeed {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn subscribe(&self) -> watch::Receiver<Value> {
        self.updates.subscribe()
    }

    pub fn stream(self: &Arc<Self>) -> UsageStream {
        UsageStream {
            feed: self.clone(),
            generation: self.state().generation,
        }
    }

    pub fn clear(&self) {
        self.reset(&mut self.state());
    }

    fn reset(&self, state: &mut State) {
        state.generation += 1;
        state.account_id = None;
        state.last_read = None;
        state.snapshot = unavailable(state.stamp());
        self.updates.send_replace(state.snapshot.clone());
    }

    pub async fn read(&self, fetch: impl Future<Output = Result<Value, ProbeError>>) -> Value {
        let _poll = self.polling.lock().await;
        let (generation, previous_stamp) = {
            let state = self.state();
            if state.recent() {
                return state.snapshot.clone();
            }
            (state.generation, state.snapshot["observedAt"].as_i64())
        };

        let result = fetch.await;
        let mut state = self.state();
        if generation != state.generation {
            // The account changed while the probe was running.
            return state.snapshot.clone();
        }
        state.last_read = Some(Instant::now());
        let stamp = state.stamp();
        let Ok(data) = result else {
            // A failed read may mean logout. Never serve the previous account's measurements.
            state.snapshot = unavailable(stamp);
            return state.snapshot.clone();
        };

        let account_id = data["accountId"].as_str().map(str::to_owned);
        if state.account_id.is_some() && state.account_id != account_id {
            // Other tabs must discard the previous account even before their next poll.
            self.reset(&mut state);
            state.last_read = Some(Instant::now());
        }
        state.account_id = account_id;

        let codex = &data["rateLimitsByLimitId"]["codex"];
        let limits = if codex.is_object() {
            codex
        } else {
            &data["rateLimits"]
        };
        let mut snapshot = normalize(limits, state.stamp());
        for key in WINDOWS {
            let previous = &state.snapshot["rate_limits"][key];
            if previous["observedAt"].as_i64() > previous_stamp && snapshot["refreshFailed"] != true
            {
                let mut latest = previous.clone();
                fill_metadata(&mut latest, &snapshot["rate_limits"][key]);
                snapshot["rate_limits"][key] = latest;
                snapshot["rate_limits_available"] = json!(true);
            }
        }
        state.snapshot = snapshot;
        state.snapshot.clone()
    }
}

/// Bound at process launch, so a turn from an old account can't repopulate a cleared cache.
pub(crate) struct UsageStream {
    feed: Arc<UsageFeed>,
    generation: u64,
}

impl UsageStream {
    pub fn account_changed(&self) {
        let mut state = self.feed.state();
        if state.generation == self.generation {
            self.feed.reset(&mut state);
        }
    }

    pub fn update(&self, limits: &Value) {
        let mut state = self.feed.state();
        if state.generation != self.generation || state.snapshot["refreshFailed"] == true {
            return;
        }
        let mut next = normalize(limits, state.stamp());
        if next["rate_limits_available"] != true {
            return;
        }
        if next["subscription_type"].is_null() {
            next["subscription_type"] = state.snapshot["subscription_type"].clone();
        }
        for key in WINDOWS {
            let previous = &state.snapshot["rate_limits"][key];
            let current = &mut next["rate_limits"][key];
            if current.is_null() {
                *current = previous.clone();
            } else {
                fill_metadata(current, previous);
            }
        }
        state.snapshot = next;
        self.feed.updates.send_replace(state.snapshot.clone());
    }
}

// Rolling notifications can omit timing fields. Carry them only within a compatible window.
fn fill_metadata(current: &mut Value, previous: &Value) {
    let fields = ["resets_at", "windowDurationMins"];
    if previous["resets_at"]
        .as_i64()
        .is_some_and(|reset| reset <= now_ms() / 1000)
        || fields.iter().any(|&key| {
            !current[key].is_null() && !previous[key].is_null() && current[key] != previous[key]
        })
    {
        return;
    }
    for key in fields {
        if current[key].is_null() {
            current[key] = previous[key].clone();
        }
    }
}

fn unavailable(stamp: i64) -> Value {
    json!({"rate_limits_available":false,"refreshFailed":true,"rate_limits":{},"observedAt":stamp})
}

fn normalize(limits: &Value, stamp: i64) -> Value {
    if !limits.is_object() || !(limits["limitId"].is_null() || limits["limitId"] == "codex") {
        return unavailable(stamp);
    }
    let window = |w: &Value| {
        if !w["usedPercent"]
            .as_f64()
            .is_some_and(|n| (0.0..=100.0).contains(&n))
        {
            return Value::Null;
        }
        json!({
            "utilization":w["usedPercent"],
            "resets_at":w["resetsAt"].as_u64().filter(|n| *n > 0),
            "windowDurationMins":w["windowDurationMins"].as_u64().filter(|n| *n > 0),
            "observedAt":stamp
        })
    };
    let primary = window(&limits["primary"]);
    let secondary = window(&limits["secondary"]);
    json!({
        "subscription_type":limits["planType"].as_str(),
        "rate_limits_available":primary.is_object() || secondary.is_object(),
        "rate_limits":{"primary":primary,"secondary":secondary},
        "observedAt":stamp
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(id: &str) -> Value {
        json!({
            "accountId": id,
            "rateLimits": {"limitId":"codex_other", "primary":{"usedPercent":90}},
            "rateLimitsByLimitId": {"codex":{
                "planType":"plus", "credits":{"balance":"private"},
                "primary":{"usedPercent":14,"windowDurationMins":300,"resetsAt":2000000000},
                "secondary":{"usedPercent":50,"windowDurationMins":10080,"resetsAt":2000024000}
            }}
        })
    }

    #[tokio::test]
    async fn codex_quota_uses_only_valid_windows_and_public_fields() {
        let feed = Arc::new(UsageFeed::default());
        let usage = feed.read(async { Ok(snapshot("private")) }).await;
        let limits = &usage["rate_limits"];
        assert_eq!(limits["primary"]["utilization"], 14);
        assert_eq!(limits["primary"]["resets_at"], 2000000000);
        assert_eq!(limits["secondary"]["windowDurationMins"], 10080);
        assert!(!usage.to_string().contains("private"));

        let mut changes = feed.subscribe();
        let stream = feed.stream();
        stream.update(&json!({"limitId":"codex_other","primary":{"usedPercent":100}}));
        stream.update(&json!({"primary":{"usedPercent":-1},"secondary":{"usedPercent":"0"}}));
        assert!(!changes.has_changed().unwrap());
        stream.update(&json!({"primary":{"usedPercent":18}}));
        assert_eq!(
            changes.borrow_and_update()["rate_limits"]["primary"]["resets_at"],
            2000000000
        );
        stream.update(&json!({"primary":{"usedPercent":0,"resetsAt":2000000010}}));
        let next = changes.borrow_and_update().clone();
        assert_eq!(next["rate_limits"]["primary"]["utilization"], 0);
        assert_eq!(next["rate_limits"]["secondary"], limits["secondary"]);
        assert_eq!(next["subscription_type"], "plus");
        assert!(next["observedAt"].as_i64() > usage["observedAt"].as_i64());
    }

    #[tokio::test]
    async fn codex_quota_coalesces_reads_and_protects_newer_push() {
        let feed = Arc::new(UsageFeed::default());
        let stream = feed.stream();
        let a = feed.read(async {
            tokio::task::yield_now().await;
            stream.update(&json!({"limitId":"codex","primary":{"usedPercent":16}}));
            Ok(snapshot("first"))
        });
        let b = feed.read(async { panic!("redundant probe") });
        let (first, second) = tokio::join!(a, b);
        assert_eq!(first, second);
        assert_eq!(first["rate_limits"]["primary"]["utilization"], 16);
        assert_eq!(first["rate_limits"]["secondary"]["utilization"], 50);
    }

    #[tokio::test]
    async fn codex_quota_clears_on_failure_and_rejects_an_old_account() {
        let feed = Arc::new(UsageFeed::default());
        let stream = feed.stream();
        feed.read(async { Ok(snapshot("first")) }).await;

        feed.state().last_read = None;
        let failed = feed.read(async { Err(ProbeError::Timeout) }).await;
        assert_eq!(failed["refreshFailed"], true);
        assert_eq!(failed["rate_limits"], json!({}));
        stream.update(&json!({"primary":{"usedPercent":71}}));
        assert_eq!(feed.state().snapshot, failed);

        feed.state().last_read = None;
        let other = feed.read(async { Ok(snapshot("second")) }).await;
        stream.update(&json!({"primary":{"usedPercent":72}}));
        assert_eq!(feed.state().snapshot, other);

        feed.state().last_read = None;
        let logout = feed
            .read(async {
                feed.clear();
                Ok(snapshot("second"))
            })
            .await;
        assert_eq!(logout["rate_limits_available"], false);
        assert_eq!(logout["rate_limits"], json!({}));
    }

    #[tokio::test]
    async fn codex_quota_ignores_recent_cache_at_window_boundary() {
        let feed = UsageFeed::default();
        let mut first = snapshot("first");
        let expired = now_ms() / 1000 - 1;
        first["rateLimitsByLimitId"]["codex"]["primary"]["resetsAt"] = json!(expired);
        feed.read(async { Ok(first) }).await;
        feed.state().snapshot["rate_limits"]["primary"]["observedAt"] = json!((expired - 1) * 1000);
        let fresh = feed.read(async { Ok(snapshot("first")) }).await;
        assert_eq!(fresh["rate_limits"]["primary"]["resets_at"], 2000000000);
    }
}
