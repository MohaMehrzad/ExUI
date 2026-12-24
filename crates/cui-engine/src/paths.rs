//! Filesystem locations for ExUI's own data and for the Codex CLI's data.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// sockaddr_un.sun_path is 104 bytes on macOS (including the terminating NUL).
const MAX_SOCKET_PATH: usize = 100;

#[derive(Debug, Clone)]
pub struct Paths {
    pub home: PathBuf,
    /// `~/Library/Application Support/ExUI` (override: `EXUI_DATA_DIR`).
    pub data_dir: PathBuf,
    /// `~/Library/Logs/ExUI` (override: `EXUI_LOG_DIR`).
    pub logs_dir: PathBuf,
    /// `~/.codex` (override: `CODEX_HOME`, honoured like the CLI does).
    pub claude_dir: PathBuf,
    /// `~/.codex/config.toml` (or `$CODEX_HOME/config.toml`).
    pub claude_json: PathBuf,
}

impl Paths {
    pub fn detect() -> Result<Self> {
        let home = dirs::home_dir().context("cannot determine home directory")?;
        let data_dir = std::env::var_os("EXUI_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("Library/Application Support/ExUI"));
        let logs_dir = std::env::var_os("EXUI_LOG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("Library/Logs/ExUI"));
        let claude_dir = std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".codex"));
        anyhow::ensure!(
            claude_dir.is_absolute(),
            "CODEX_HOME must be an absolute path"
        );
        let claude_dir = claude_dir.canonicalize().unwrap_or(claude_dir);
        let claude_json = claude_dir.join("config.toml");
        Ok(Self {
            home,
            data_dir,
            logs_dir,
            claude_dir,
            claude_json,
        })
    }

    /// Creates ExUI's own directories with owner-only permissions.
    pub fn ensure_dirs(&self) -> Result<()> {
        for dir in [&self.data_dir, &self.logs_dir] {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
            set_mode(dir, 0o700)?;
        }
        Ok(())
    }

    pub fn projects_dir(&self) -> PathBuf {
        self.claude_dir.join("sessions")
    }
    /// Standalone native Antigravity session transcripts (`<data_dir>/agy-sessions`).
    pub fn agy_sessions_dir(&self) -> PathBuf {
        self.data_dir.join("agy-sessions")
    }
    /// Live-session registry of the CLI (`<pid>.json`).
    pub fn cli_sessions_dir(&self) -> PathBuf {
        self.claude_dir.join("sessions")
    }
    pub fn app_db(&self) -> PathBuf {
        self.data_dir.join("app.db")
    }
    pub fn index_db(&self) -> PathBuf {
        self.data_dir.join("index.db")
    }
    /// Unix socket paths are limited to 104 bytes on macOS; long data folders (or long user
    /// names) fall back to a private per-user folder under /tmp.
    pub fn control_socket(&self) -> PathBuf {
        let default = self.data_dir.join("control.sock");
        if default.as_os_str().len() < MAX_SOCKET_PATH {
            return default;
        }
        let uid = unsafe { libc::getuid() };
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in self.data_dir.as_os_str().as_encoded_bytes() {
            h = (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3);
        }
        PathBuf::from(format!("/tmp/exui-{uid}/{:08x}.sock", h as u32))
    }

    /// Creates the socket's folder (0700, owned by us, not a symlink) when it isn't the data dir.
    pub fn ensure_socket_dir(&self) -> Result<()> {
        let sock = self.control_socket();
        let dir = sock.parent().context("socket path has no parent")?;
        if dir == self.data_dir {
            return Ok(());
        }
        match std::fs::symlink_metadata(dir) {
            Ok(meta) => {
                use std::os::unix::fs::MetadataExt;
                let uid = unsafe { libc::getuid() };
                if meta.file_type().is_symlink() || !meta.is_dir() || meta.uid() != uid {
                    anyhow::bail!("{} is not a private folder owned by you", dir.display());
                }
            }
            Err(_) => {
                std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?
            }
        }
        set_mode(dir, 0o700)
    }
    pub fn lock_file(&self) -> PathBuf {
        self.data_dir.join("server.lock")
    }

    /// Shortens a path under $HOME to `~/…` for display.
    pub fn display(&self, path: &Path) -> String {
        match path.strip_prefix(&self.home) {
            Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => path.display().to_string(),
        }
    }
}

pub fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .with_context(|| format!("chmod {:o} {}", mode, path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_data_dirs_get_a_short_socket_path() {
        let mut p = Paths::detect().unwrap();
        p.data_dir = PathBuf::from(format!("/tmp/{}", "x".repeat(120)));
        let sock = p.control_socket();
        assert!(
            sock.as_os_str().len() < MAX_SOCKET_PATH,
            "{}",
            sock.display()
        );
        assert!(sock.to_string_lossy().starts_with("/tmp/exui-"));
        p.data_dir = PathBuf::from("/tmp/short");
        assert_eq!(p.control_socket(), PathBuf::from("/tmp/short/control.sock"));
    }
}
