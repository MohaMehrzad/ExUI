//! Process utilities (macOS): liveness, start time, descendants, process-group signals.

use std::time::Duration;

/// Returns true if `pid` exists (even if owned by another user).
pub fn is_alive(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    // SAFETY: kill with signal 0 performs only the permission/existence check.
    let rc = unsafe { libc::kill(pid, 0) };
    rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Process start time in microseconds since the epoch, used to tell a reused pid apart.
#[cfg(target_os = "macos")]
pub fn start_time_us(pid: i32) -> Option<u64> {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
    // SAFETY: the buffer is a correctly sized, writable proc_bsdinfo.
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    (n == size).then(|| info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
}

#[cfg(not(target_os = "macos"))]
pub fn start_time_us(_pid: i32) -> Option<u64> {
    None
}

/// Kernel-reported working directory. A thread lock can exist before its first
/// rollout is on disk, or an app-server may serve several different workspaces.
#[cfg(target_os = "macos")]
pub fn working_directory(pid: i32) -> Option<String> {
    if pid <= 0 {
        return None;
    }
    let mut info = std::mem::MaybeUninit::<libc::proc_vnodepathinfo>::zeroed();
    let size = size_of::<libc::proc_vnodepathinfo>() as i32;
    // SAFETY: proc_pidinfo writes into the declared buffer and we inspect only
    // the byte array after it reports a complete structure.
    let bytes = unsafe {
        if libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        ) != size
        {
            return None;
        }
        info.assume_init().pvi_cdir.vip_path
    };
    let raw = bytes.as_flattened();
    let len = raw.iter().position(|&b| b == 0)?;
    let path = String::from_utf8(raw[..len].iter().map(|&b| b as u8).collect()).ok()?;
    path.starts_with('/').then_some(path)
}

#[cfg(not(target_os = "macos"))]
pub fn working_directory(pid: i32) -> Option<String> {
    std::fs::read_link(format!("/proc/{pid}/cwd"))
        .ok()?
        .into_os_string()
        .into_string()
        .ok()
}

/// Executable path of `pid`.
#[cfg(target_os = "macos")]
pub fn exe_path(pid: i32) -> Option<String> {
    let mut buf = vec![0u8; 4096];
    // SAFETY: buf is writable for its full length.
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return None;
    }
    buf.truncate(n as usize);
    String::from_utf8(buf).ok()
}

#[cfg(not(target_os = "macos"))]
pub fn exe_path(_pid: i32) -> Option<String> {
    None
}

/// Direct children of `pid`.
#[cfg(target_os = "macos")]
fn children(pid: i32) -> Vec<i32> {
    const MAX_CHILDREN: usize = 4096;
    let mut buf = vec![0 as libc::pid_t; MAX_CHILDREN];
    let bytes = (buf.len() * std::mem::size_of::<libc::pid_t>()) as i32;
    // SAFETY: buf is writable for `bytes` bytes.
    let n = unsafe { libc::proc_listchildpids(pid, buf.as_mut_ptr().cast(), bytes) };
    if n <= 0 {
        return Vec::new();
    }
    // The return value is a count of pids on current macOS.
    buf.truncate((n as usize).min(MAX_CHILDREN));
    buf.into_iter().filter(|p| *p > 0).collect()
}

#[cfg(not(target_os = "macos"))]
fn children(_pid: i32) -> Vec<i32> {
    Vec::new()
}

/// All descendants of `pid` (breadth first), including ones that left its process group.
pub fn descendants(pid: i32) -> Vec<i32> {
    let mut out = Vec::new();
    let mut queue = vec![pid];
    while let Some(p) = queue.pop() {
        for c in children(p) {
            if !out.contains(&c) && out.len() < 10_000 {
                out.push(c);
                queue.push(c);
            }
        }
    }
    out
}

pub fn signal_group(pgid: i32, signal: i32) {
    if pgid > 1 {
        // SAFETY: plain syscall; errors (ESRCH) are expected when the group is already gone.
        unsafe {
            libc::killpg(pgid, signal);
        }
    }
}

pub fn signal(pid: i32, signal: i32) {
    if pid > 1 {
        // SAFETY: plain syscall.
        unsafe {
            libc::kill(pid, signal);
        }
    }
}

/// SIGTERM the process group, wait, SIGKILL it, then kill surviving descendants from `known`
/// (processes that called setsid and left the group, e.g. background Bash or MCP servers).
pub async fn terminate_tree(pgid: i32, known: &[i32], grace: Duration) {
    signal_group(pgid, libc::SIGTERM);
    for p in known {
        signal(*p, libc::SIGTERM);
    }
    let deadline = tokio::time::Instant::now() + grace;
    while tokio::time::Instant::now() < deadline {
        if !is_alive(pgid) && known.iter().all(|p| !is_alive(*p)) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    signal_group(pgid, libc::SIGKILL);
    for p in known {
        if is_alive(*p) {
            signal(*p, libc::SIGKILL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_process_is_alive_with_start_time() {
        let me = std::process::id() as i32;
        assert!(is_alive(me));
        assert!(start_time_us(me).is_some());
        assert!(exe_path(me).is_some());
    }

    #[test]
    fn finds_descendants_of_a_shell() {
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", "sleep 30 & sleep 30 & wait"])
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let found = descendants(child.id() as i32);
        assert!(found.len() >= 2, "expected the two sleeps, got {found:?}");
        for p in &found {
            signal(*p, libc::SIGKILL);
        }
        child.kill().ok();
        child.wait().ok();
    }
}
