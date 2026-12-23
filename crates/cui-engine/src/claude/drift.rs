//! Messages from Codex that this ExUI doesn't recognise, counted per kind since the
//! server started. A newer CLI that sends them may show things the chat leaves out; Doctor says so
//! instead of the gap going unnoticed.

use std::collections::BTreeMap;
use std::sync::{LazyLock, Mutex};

static SEEN: LazyLock<Mutex<BTreeMap<String, u64>>> = LazyLock::new(|| Mutex::new(BTreeMap::new()));

/// Notes one unrecognised message (logged the first time each kind appears).
pub fn record(kind: String) {
    let mut seen = SEEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let count = seen.entry(kind.clone()).or_insert(0);
    if *count == 0 {
        tracing::warn!(%kind, "Codex sent a message ExUI doesn't recognise");
    }
    *count += 1;
}

/// Every kind seen so far, with how often.
pub fn seen() -> Vec<(String, u64)> {
    SEEN.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .map(|(k, n)| (k.clone(), *n))
        .collect()
}
