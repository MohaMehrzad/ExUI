//! Environment for spawned CLIs.
//!
//! launchd and Finder start processes with a stripped PATH, so the user's login-shell environment
//! is captured once (`env -i … $SHELL -l -i -c 'env -0'`, detached from any TTY) and cached.
//! Session-scoped variables of a parent Codex session are always removed: they are set when
//! ExUI itself is started from inside Codex and would confuse the child CLI.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

const CAPTURE_MARKER: &[u8] = b"\0__EXUI_ENV__\0";
pub const CAPTURE_TIMEOUT: Duration = Duration::from_secs(10);

const SESSION_SCOPED_EXACT: &[&str] = &[
    "CLAUDECODE",
    "CODEX_THREAD_ID",
    "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
    "CODEX_SANDBOX",
    "CODEX_SANDBOX_NETWORK_DISABLED",
    "CLAUDE_PID",
    "CLAUDE_EFFORT",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_SESSION_ATTENDED",
];
const SESSION_SCOPED_PREFIXES: &[&str] = &["CLAUDE_CODE_MESSAGING_", "CLAUDE_CODE_CHILD_"];
/// Variables that only make sense for ExUI's own process.
const OWN_PREFIXES: &[&str] = &["EXUI_", "CUI_"];

pub fn is_session_scoped(key: &str) -> bool {
    SESSION_SCOPED_EXACT.contains(&key)
        || SESSION_SCOPED_PREFIXES.iter().any(|p| key.starts_with(p))
        || OWN_PREFIXES.iter().any(|p| key.starts_with(p))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EnvSnapshot {
    pub vars: BTreeMap<String, String>,
    /// "login-shell" when captured, "fallback" when capture failed.
    pub source: String,
    pub captured_at_ms: i64,
}

impl EnvSnapshot {
    /// Environment for a child CLI: snapshot minus session-scoped variables.
    pub fn child_env(&self) -> BTreeMap<String, String> {
        self.vars
            .iter()
            .filter(|(k, _)| !is_session_scoped(k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    pub fn path_var(&self) -> &str {
        self.vars.get("PATH").map(String::as_str).unwrap_or("")
    }

    /// Finds an executable on this environment's PATH.
    pub fn which(&self, name: &str) -> Option<PathBuf> {
        which_in(name, self.path_var())
    }
}

pub fn which_in(name: &str, path_var: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    path_var
        .split(':')
        .filter(|d| !d.is_empty())
        .map(|d| Path::new(d).join(name))
        .find(|p| {
            std::fs::metadata(p)
                .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
        })
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// Runs the login shell detached from any terminal and parses its environment.
pub async fn capture_login_env(home: &Path) -> Result<EnvSnapshot> {
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|s| s.starts_with('/'))
        .unwrap_or_else(|| "/bin/zsh".into());
    let user = std::env::var("USER").unwrap_or_default();
    let script = "printf '\\0__EXUI_ENV__\\0'; /usr/bin/env -0";
    let mut cmd = tokio::process::Command::new("/usr/bin/env");
    cmd.arg("-i")
        .arg(format!("HOME={}", home.display()))
        .arg(format!("USER={user}"))
        .arg(format!("LOGNAME={user}"))
        .arg(format!("SHELL={shell}"))
        .arg("TERM=dumb")
        .arg(&shell)
        .args(["-l", "-i", "-c", script])
        .current_dir(home)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    // SAFETY: setsid() is async-signal-safe; it detaches the shell from our controlling TTY so an
    // interactive shell can't block on terminal job control (SIGTTOU/SIGTTIN).
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let output = tokio::time::timeout(CAPTURE_TIMEOUT, cmd.output())
        .await
        .context("login shell did not finish within 10s")?
        .context("failed to run login shell")?;
    let mut vars = parse_env_output(&output.stdout)?;
    // Binary selection belongs to the process that started ExUI. Keep it with the
    // snapshot so injected environments never consult the caller's accounts.
    for key in ["EXUI_CODEX_BIN", "EXUI_AGY_BIN"] {
        if let Some(value) = std::env::var_os(key) {
            vars.insert(key.into(), value.into_string().unwrap_or_default());
        } else {
            vars.remove(key);
        }
    }
    if !vars.contains_key("PATH") {
        bail!("login shell environment has no PATH");
    }
    Ok(EnvSnapshot {
        vars,
        source: "login-shell".into(),
        captured_at_ms: now_ms(),
    })
}

fn parse_env_output(stdout: &[u8]) -> Result<BTreeMap<String, String>> {
    let start = stdout
        .windows(CAPTURE_MARKER.len())
        .position(|w| w == CAPTURE_MARKER)
        .context("environment marker not found in login shell output")?
        + CAPTURE_MARKER.len();
    let mut vars = BTreeMap::new();
    for entry in stdout[start..].split(|b| *b == 0) {
        if entry.is_empty() {
            continue;
        }
        let entry = String::from_utf8_lossy(entry);
        if let Some((k, v)) = entry.split_once('=')
            && !k.is_empty()
            && !k.contains(char::is_whitespace)
        {
            vars.insert(k.to_owned(), v.to_owned());
        }
    }
    // The capture shell's own bookkeeping.
    for k in ["_", "SHLVL", "OLDPWD", "PWD"] {
        vars.remove(k);
    }
    Ok(vars)
}

/// Used when capture fails: our own environment plus the usual tool directories.
pub fn fallback_env(home: &Path) -> EnvSnapshot {
    let mut vars: BTreeMap<String, String> = std::env::vars().collect();
    let mut path: Vec<String> = vars
        .get("PATH")
        .map(|p| p.split(':').map(str::to_owned).collect())
        .unwrap_or_default();
    let mut extra = vec![
        home.join(".local/bin").display().to_string(),
        "/opt/homebrew/bin".into(),
        "/opt/homebrew/sbin".into(),
        "/usr/local/bin".into(),
        "/usr/bin".into(),
        "/bin".into(),
        "/usr/sbin".into(),
        "/sbin".into(),
    ];
    // nvm installs node (and npm-installed CLIs) under a versioned directory.
    if let Ok(entries) = std::fs::read_dir(home.join(".nvm/versions/node")) {
        let mut versions: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        versions.sort();
        if let Some(latest) = versions.last() {
            extra.push(latest.join("bin").display().to_string());
        }
    }
    for dir in extra {
        if !path.contains(&dir) {
            path.push(dir);
        }
    }
    vars.insert("PATH".into(), path.join(":"));
    EnvSnapshot {
        vars,
        source: "fallback".into(),
        captured_at_ms: now_ms(),
    }
}

/// Locates the `codex` binary: `EXUI_CODEX_BIN`, then PATH, then the native installer location.
pub fn resolve_claude(env: &EnvSnapshot, home: &Path) -> Option<PathBuf> {
    if let Some(explicit) = env.vars.get("EXUI_CODEX_BIN") {
        return (!explicit.is_empty()).then(|| PathBuf::from(explicit));
    }
    env.which("codex").or_else(|| {
        let native = home.join(".local/bin/codex");
        native.exists().then_some(native)
    })
}

/// Doctor and the team runtime must use the same CLI. An explicit empty or
/// unusable path disables discovery, including the installer fallback.
pub fn resolve_agy(env: &EnvSnapshot) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let executable = |path: &PathBuf| {
        path.is_absolute()
            && path
                .metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if let Some(path) = env.vars.get("EXUI_AGY_BIN") {
        return Some(PathBuf::from(path)).filter(executable);
    }
    env.which("agy").filter(executable).or_else(|| {
        Some(Path::new(env.vars.get("HOME")?).join(".local/bin/agy")).filter(executable)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_overrides_are_isolated_and_do_not_leak_to_children() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agy");
        std::os::unix::fs::symlink("/bin/sh", &path).unwrap();
        let mut env = EnvSnapshot {
            vars: BTreeMap::from([("PATH".into(), dir.path().display().to_string())]),
            source: "test".into(),
            captured_at_ms: 0,
        };
        assert_eq!(resolve_agy(&env), Some(path));
        for disabled in ["", "/no-such-test-binary"] {
            env.vars.insert("EXUI_AGY_BIN".into(), disabled.into());
            assert_eq!(resolve_agy(&env), None);
        }
        env.vars.insert("EXUI_AGY_BIN".into(), "/bin/sh".into());
        env.vars.insert("EXUI_CODEX_BIN".into(), "/bin/zsh".into());
        assert_eq!(resolve_agy(&env), Some("/bin/sh".into()));
        assert_eq!(resolve_claude(&env, dir.path()), Some("/bin/zsh".into()));
        assert!(!env.child_env().keys().any(|k| k.starts_with("EXUI_")));
    }

    #[test]
    fn strips_parent_session_variables() {
        for k in [
            "CLAUDECODE",
            "CLAUDE_CODE_SESSION_ID",
            "CLAUDE_CODE_MESSAGING_TOKEN",
            "CLAUDE_CODE_CHILD_NOTES_DIR",
            "EXUI_DATA_DIR",
        ] {
            assert!(is_session_scoped(k), "{k} must be stripped");
        }
        for k in [
            "CLAUDE_CODE_USE_BEDROCK",
            "CODEX_HOME",
            "ANTHROPIC_API_KEY",
            "PATH",
        ] {
            assert!(!is_session_scoped(k), "{k} must be kept");
        }
    }

    #[test]
    fn parses_output_after_marker_only() {
        let mut out = b"Welcome to oh-my-zsh\nFOO=bar\n".to_vec();
        out.extend_from_slice(CAPTURE_MARKER);
        out.extend_from_slice(b"PATH=/usr/bin:/bin\0HOME=/Users/x\0MULTI=a\nb\0_=/usr/bin/env\0");
        let vars = parse_env_output(&out).unwrap();
        assert_eq!(vars.get("PATH").unwrap(), "/usr/bin:/bin");
        assert_eq!(vars.get("MULTI").unwrap(), "a\nb");
        assert!(!vars.contains_key("FOO"));
        assert!(!vars.contains_key("_"));
    }

    #[tokio::test]
    async fn captures_real_login_shell() {
        let home = dirs::home_dir().unwrap();
        let snap = capture_login_env(&home)
            .await
            .expect("login shell capture works on this machine");
        assert!(snap.path_var().contains("/usr/bin"));
        assert!(!snap.child_env().contains_key("CLAUDECODE"));
    }
}
