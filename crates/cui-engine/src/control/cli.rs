//! Runs `codex <subcommand>` (mcp, plugin, agents, auth, auto-mode…) with the user's
//! environment and parses `--json` output. Mutations of the same target are serialised.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;

use crate::claude::SessionManager;

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct CliOutput {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CliOutput {
    pub fn ok(&self) -> bool {
        self.code == Some(0)
    }

    /// The most useful error text: stderr, else stdout.
    pub fn message(&self) -> String {
        let s = if self.stderr.trim().is_empty() {
            &self.stdout
        } else {
            &self.stderr
        };
        strip_ansi(s.trim()).chars().take(2000).collect()
    }
}

pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for n in chars.by_ref() {
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Last JSON value in a command's output (some commands print progress lines first).
pub fn last_json(stdout: &str) -> Option<Value> {
    if let Ok(v) = serde_json::from_str::<Value>(stdout.trim()) {
        return Some(v);
    }
    stdout
        .lines()
        .rev()
        .map(str::trim)
        .filter(|l| l.starts_with('{') || l.starts_with('['))
        .find_map(|l| serde_json::from_str::<Value>(l).ok())
}

#[derive(Clone)]
pub struct CliRunner {
    sessions: SessionManager,
    locks: Arc<std::sync::Mutex<HashMap<String, Arc<Mutex<()>>>>>,
}

impl CliRunner {
    pub fn new(sessions: SessionManager) -> Self {
        Self {
            sessions,
            locks: Arc::new(std::sync::Mutex::new(HashMap::new())),
        }
    }

    /// A lock per mutation target (e.g. "config.toml", "plugins", a settings path).
    pub fn lock_for(&self, target: &str) -> Arc<Mutex<()>> {
        self.locks
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entry(target.to_owned())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    pub fn command(&self, args: &[String], cwd: &Path) -> Result<tokio::process::Command> {
        let bin = self
            .sessions
            .claude_bin()
            .context("The Codex CLI was not found.")?;
        let mut cmd = tokio::process::Command::new(bin);
        cmd.args(args)
            .current_dir(cwd)
            .env_clear()
            .envs(self.sessions.environment().child_env())
            // Non-interactive: never wait on a TTY prompt.
            .env("CI", "1")
            .kill_on_drop(true);
        Ok(cmd)
    }

    pub async fn run(
        &self,
        args: &[String],
        cwd: &Path,
        stdin: Option<String>,
        timeout: Duration,
    ) -> Result<CliOutput> {
        let mut cmd = self.command(args, cwd)?;
        cmd.stdin(if stdin.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
        let mut child = cmd.spawn().context("failed to run codex")?;
        if let (Some(input), Some(mut pipe)) = (stdin, child.stdin.take()) {
            pipe.write_all(input.as_bytes()).await?;
            drop(pipe);
        }
        let out = tokio::time::timeout(timeout, child.wait_with_output())
            .await
            .map_err(|_| {
                anyhow!(
                    "`codex {}` timed out",
                    args.first().map(String::as_str).unwrap_or("")
                )
            })??;
        Ok(CliOutput {
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }

    /// Runs and requires success.
    pub async fn run_ok(
        &self,
        args: &[String],
        cwd: &Path,
        stdin: Option<String>,
    ) -> Result<CliOutput> {
        let out = self.run(args, cwd, stdin, DEFAULT_TIMEOUT).await?;
        if !out.ok() {
            bail!("{}", out.message());
        }
        Ok(out)
    }

    pub async fn json<T: DeserializeOwned>(&self, args: &[String], cwd: &Path) -> Result<T> {
        let out = self.run_ok(args, cwd, None).await?;
        let v = last_json(&out.stdout)
            .ok_or_else(|| anyhow!("`codex {}` returned no JSON", args.join(" ")))?;
        Ok(serde_json::from_value(v)?)
    }
}

pub fn args<const N: usize>(a: [&str; N]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_json_after_progress_lines() {
        let out = "Updating marketplace…\n✔ done\n{\"ok\":true,\"name\":\"x\"}\n";
        assert_eq!(last_json(out).unwrap()["name"], "x");
        assert_eq!(last_json("[{\"id\":1}]").unwrap()[0]["id"], 1);
        assert!(last_json("no json here").is_none());
    }

    #[test]
    fn strips_ansi() {
        assert_eq!(strip_ansi("\u{1b}[31mError\u{1b}[0m: bad"), "Error: bad");
    }
}
