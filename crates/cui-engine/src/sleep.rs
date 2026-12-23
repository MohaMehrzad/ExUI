//! Keeps the Mac from idle-sleeping while any session is working or waiting on the user
//! (e.g. a permission that will be approved from the phone). Uses `caffeinate -i -w <our pid>`,
//! so the assertion also ends if ExUI dies.

use std::collections::HashSet;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

#[derive(Default)]
struct State {
    holders: HashSet<String>,
    child: Option<Child>,
}

#[derive(Default)]
pub struct SleepGuard {
    state: Mutex<State>,
}

impl SleepGuard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, key: &str, busy: bool) {
        let mut st = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if busy {
            st.holders.insert(key.to_owned());
        } else {
            st.holders.remove(key);
        }
        let want = !st.holders.is_empty();
        if want && st.child.is_none() {
            let pid = std::process::id().to_string();
            match Command::new("/usr/bin/caffeinate")
                .args(["-i", "-w", &pid])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(c) => st.child = Some(c),
                Err(e) => tracing::warn!(error = %e, "could not start caffeinate"),
            }
        } else if !want && let Some(mut c) = st.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    pub fn is_active(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .child
            .is_some()
    }

    pub fn release_all(&self) {
        let mut st = self.state.lock().unwrap_or_else(|p| p.into_inner());
        st.holders.clear();
        if let Some(mut c) = st.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for SleepGuard {
    fn drop(&mut self) {
        self.release_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_while_any_session_is_busy() {
        let g = SleepGuard::new();
        g.set("a", true);
        g.set("b", true);
        assert!(g.is_active());
        g.set("a", false);
        assert!(g.is_active());
        g.set("b", false);
        assert!(!g.is_active());
    }
}
