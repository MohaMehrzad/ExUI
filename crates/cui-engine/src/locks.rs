//! One driver per session: the chat driver and the terminal (PTY) never run the same session at
//! once, because two writers on one transcript corrupt its branches.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockOwner {
    Chat,
    Maintenance,
    /// The PTY id.
    Pty(String),
}

type MetadataLocks = HashMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>;

#[derive(Clone, Default)]
pub struct SessionLocks {
    inner: Arc<Mutex<HashMap<String, LockOwner>>>,
    folders: Arc<Mutex<HashMap<uuid::Uuid, FolderUse>>>,
    metadata: Arc<Mutex<MetadataLocks>>,
}

/// A launch is not yet visible in the live session or terminal registry.
/// Hold this reservation until publication, and through the end of cleanup.
struct FolderUse {
    roots: Vec<PathBuf>,
    removing: bool,
}

pub(crate) struct FolderGuard {
    locks: SessionLocks,
    id: uuid::Uuid,
}

impl Drop for FolderGuard {
    fn drop(&mut self) {
        self.locks
            .folders
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.id);
    }
}

pub struct MaintenanceGuard {
    locks: SessionLocks,
    session_id: String,
}

impl Drop for MaintenanceGuard {
    fn drop(&mut self) {
        self.locks
            .release(&self.session_id, &LockOwner::Maintenance);
    }
}

impl SessionLocks {
    /// Serialize pin, archive and delete decisions for one session without
    /// blocking a user who is pinning a later item in an archive batch.
    pub async fn metadata(&self, session_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let mutex = {
            let mut active = self.metadata.lock().unwrap_or_else(|p| p.into_inner());
            active.retain(|_, item| item.strong_count() > 0);
            let slot = active.entry(session_id.to_owned()).or_default();
            slot.upgrade().unwrap_or_else(|| {
                let mutex = Arc::new(tokio::sync::Mutex::new(()));
                *slot = Arc::downgrade(&mutex);
                mutex
            })
        };
        mutex.lock_owned().await
    }

    /// Exclude even launches that have not yet reached the live registry.
    pub fn maintenance(&self, session_id: &str) -> Result<MaintenanceGuard, LockOwner> {
        self.acquire(session_id, LockOwner::Maintenance)?;
        Ok(MaintenanceGuard {
            locks: self.clone(),
            session_id: session_id.to_owned(),
        })
    }

    pub(crate) fn launching(&self, cwd: &Path) -> anyhow::Result<FolderGuard> {
        self.reserve_folders(vec![cwd.canonicalize()?], false)
    }

    pub(crate) fn removing(&self, roots: Vec<PathBuf>) -> anyhow::Result<FolderGuard> {
        self.reserve_folders(roots, true)
    }

    fn reserve_folders(&self, roots: Vec<PathBuf>, removing: bool) -> anyhow::Result<FolderGuard> {
        let mut active = self.folders.lock().unwrap_or_else(|p| p.into_inner());
        for entry in active.values() {
            if roots.iter().any(|a| {
                entry
                    .roots
                    .iter()
                    .any(|b| (removing && b.starts_with(a)) || (entry.removing && a.starts_with(b)))
            }) {
                anyhow::bail!(
                    "A chat or terminal is starting, or the attempt is being cleaned up. Try again after it finishes."
                );
            }
        }
        if !removing && !roots[0].is_dir() {
            anyhow::bail!("The launch folder no longer exists.");
        }
        let id = uuid::Uuid::new_v4();
        active.insert(id, FolderUse { roots, removing });
        Ok(FolderGuard {
            locks: self.clone(),
            id,
        })
    }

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
    fn cleanup_and_unpublished_launch_are_mutually_exclusive() {
        let locks = SessionLocks::default();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let child = root.join("attempt/subdir");
        std::fs::create_dir_all(&child).unwrap();
        let launch = locks.launching(&child).unwrap();
        assert!(locks.removing(vec![root.join("attempt")]).is_err());
        drop(launch);
        let guard = locks.removing(vec![root.join("attempt")]).unwrap();
        assert!(locks.launching(&child).is_err());
        assert!(locks.launching(&root).is_ok());
        drop(guard);
        assert!(locks.launching(&child).is_ok());
    }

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
