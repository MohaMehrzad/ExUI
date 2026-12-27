//! Codex holds a writer lock per active thread. Stale lock files are harmless.
//! Query the kernel without acquiring the lock or reading any process arguments.

use std::collections::HashSet;
use std::path::Path;

use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, TS, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExternalSession {
    pub pid: i32,
    pub session_id: String,
    pub cwd: Option<String>,
    pub status: Option<String>,
    pub name: Option<String>,
    pub kind: Option<String>,
}

#[cfg(target_os = "macos")]
fn owner(path: &Path) -> std::io::Result<Option<i32>> {
    use std::os::fd::AsRawFd;

    let file = super::codex::open(path)?;
    let mut lock = libc::flock {
        l_start: 0,
        l_len: 0,
        l_pid: 0,
        l_type: libc::F_WRLCK,
        l_whence: libc::SEEK_SET as i16,
    };
    // SAFETY: the fd stays open and lock is an initialized, writable flock.
    let result = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut lock) };
    if result < 0 {
        return Err(std::io::Error::last_os_error());
    }
    if lock.l_type == libc::F_UNLCK {
        return Ok(None);
    }
    if lock.l_pid > 0 {
        return Ok(Some(lock.l_pid));
    }
    // macOS reports -1 rather than the owner for flock(2) locks. Resolve open
    // descriptors on that inode, excluding our read-only probe.
    drop(file);
    let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())?;
    let mut owners = [0i32; 16];
    #[link(name = "proc")]
    unsafe extern "C" {
        fn proc_listpidspath(
            t: u32,
            info: u32,
            path: *const libc::c_char,
            flags: u32,
            buf: *mut libc::c_void,
            bytes: i32,
        ) -> i32;
    }
    const PROC_ALL_PIDS: u32 = 1;
    const EXCLUDE_EVTONLY: u32 = 2;
    // SAFETY: name is NUL terminated. Buffer capacity is passed in bytes, as
    // specified by libproc.h. Exclude descriptors used only by filesystem watches.
    let bytes = unsafe {
        proc_listpidspath(
            PROC_ALL_PIDS,
            0,
            name.as_ptr(),
            EXCLUDE_EVTONLY,
            owners.as_mut_ptr().cast(),
            std::mem::size_of_val(&owners) as i32,
        )
    };
    let pids = owners.iter().take(bytes.max(0) as usize / size_of::<i32>());
    // Unknown owner (e.g. sandbox restrictions): keep the session read-only.
    Ok(Some(
        pids.copied()
            .find(|&pid| pid > 0 && pid != std::process::id() as i32)
            .unwrap_or(0),
    ))
}

#[cfg(not(target_os = "macos"))]
fn owner(path: &Path) -> std::io::Result<Option<i32>> {
    let file = super::codex::open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(None),
        Err(std::fs::TryLockError::WouldBlock) => Ok(Some(0)),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

pub fn external_sessions(sessions_dir: &Path, own_pids: &HashSet<i32>) -> Vec<ExternalSession> {
    scan(sessions_dir, own_pids, false).unwrap_or_default()
}

/// Destructive operations must distinguish an idle directory from an unreadable one.
pub(crate) fn checked_writers(sessions_dir: &Path) -> std::io::Result<Vec<ExternalSession>> {
    scan(sessions_dir, &HashSet::new(), true)
}

fn scan(
    sessions_dir: &Path,
    own_pids: &HashSet<i32>,
    strict: bool,
) -> std::io::Result<Vec<ExternalSession>> {
    let home = sessions_dir
        .parent()
        .ok_or_else(|| std::io::Error::other("Missing Codex home"))?;
    let entries = match std::fs::read_dir(home.join("thread-writer-locks")) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let mut writers = Vec::new();
    for entry in entries {
        let path = match entry {
            Ok(e) => e.path(),
            Err(e) if strict => return Err(e),
            Err(_) => continue,
        };
        let Some(id) = path
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_suffix(".lock"))
        else {
            continue;
        };
        if uuid::Uuid::parse_str(id).is_err() {
            continue;
        }
        let pid = match owner(&path) {
            Ok(Some(pid)) if !own_pids.contains(&pid) => pid,
            Err(e) if strict && e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => continue,
        };
        writers.push(ExternalSession {
            pid,
            session_id: id.to_owned(),
            cwd: crate::procutil::working_directory(pid),
            status: Some("running".into()),
            name: None,
            kind: Some("codex".into()),
        });
    }
    Ok(writers)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_and_non_thread_files_do_not_mark_sessions_as_busy() {
        let home = tempfile::tempdir().unwrap();
        let sessions = home.path().join("sessions");
        let dir = home.path().join("thread-writer-locks");
        std::fs::create_dir(&dir).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let lock = std::fs::File::create(dir.join(format!("{id}.lock"))).unwrap();
        std::fs::write(dir.join("random.lock"), "").unwrap();
        assert!(external_sessions(&sessions, &HashSet::new()).is_empty());
        lock.lock().unwrap();
        let held = external_sessions(&sessions, &HashSet::new());
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].session_id, id);
        assert!(external_sessions(&sessions, &HashSet::from([held[0].pid])).is_empty());
        // Parallel tests spawn children. A fork can temporarily hold a copy of
        // the descriptor until exec. Release the lock explicitly, and confirm
        // the still-open file alone does not count as an active writer.
        lock.unlock().unwrap();
        assert!(external_sessions(&sessions, &HashSet::new()).is_empty());
        drop(lock);
        assert!(external_sessions(&sessions, &HashSet::new()).is_empty());
    }
}
