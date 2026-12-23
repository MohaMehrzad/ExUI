//! One driver per session: the chat driver and the terminal (PTY) never run the same session at
//! once, because two writers on one transcript corrupt its branches.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockOwner {
    Chat,
    /// The PTY id.
    Pty(String),
}

#[derive(Clone, Default)]
pub struct SessionLocks {
    inner: Arc<Mutex<HashMap<String, LockOwner>>>,
}

impl SessionLocks {
    /// Takes the lock, or returns the current owner.
    pub fn acquire(&self, session_id: &str, owner: LockOwner) -> Result<(), LockOwner> {
        let mut map = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        match map.get(session_id) {
            Some(current) => Err(current.clone()),
            None => {
                map.insert(session_id.to_owned(), owner);
                Ok(())
            }
        }
    }

    /// Releases the lock only if `owner` holds it.
    pub fn release(&self, session_id: &str, owner: &LockOwner) {
        let mut map = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if map.get(session_id) == Some(owner) {
            map.remove(session_id);
        }
    }

    pub fn owner(&self, session_id: &str) -> Option<LockOwner> {
        self.inner
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(session_id)
            .cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_between_chat_and_terminal() {
        let l = SessionLocks::default();
        l.acquire("s", LockOwner::Chat).unwrap();
        assert_eq!(
            l.acquire("s", LockOwner::Pty("p".into())),
            Err(LockOwner::Chat)
        );
        l.release("s", &LockOwner::Pty("p".into()));
        assert_eq!(
            l.owner("s"),
            Some(LockOwner::Chat),
            "a non-owner can't release"
        );
        l.release("s", &LockOwner::Chat);
        l.acquire("s", LockOwner::Pty("p".into())).unwrap();
    }
}
