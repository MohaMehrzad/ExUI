//! Health checks shown on first run and in Settings → About.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use ts_rs::TS;

use crate::control::compat::CompatChecker;
use crate::env::EnvSnapshot;
use crate::paths::Paths;

/// Codex version used for the local app-server integration suite.
/// Other versions are checked automatically at runtime (`control::compat`).
pub const TESTED_CLI_VERSION: &str = "0.179.0";

#[derive(Debug, Clone, Serialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CliStatus {
    pub found: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    pub tested_version: String,
    pub logged_in: Option<bool>,
    pub auth_method: Option<String>,
    pub subscription: Option<String>,
    pub email: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Check {
    pub id: String,
    pub ok: bool,
    pub title: String,
    pub detail: String,
    /// What the UI offers to fix it: login | install | privacy | reload-env | tailscale
    pub fix: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DoctorReport {
    pub cli: CliStatus,
    pub env_source: String,
    pub checks: Vec<Check>,
    pub app_version: String,
}

async fn run(
    bin: &Path,
    args: &[&str],
    env: &EnvSnapshot,
    timeout: Duration,
) -> Option<(bool, String)> {
    let out = tokio::time::timeout(
        timeout,
        tokio::process::Command::new(bin)
            .args(args)
            .env_clear()
            .envs(env.child_env())
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    Some((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    ))
}

pub async fn cli_status(bin: Option<PathBuf>, env: &EnvSnapshot) -> CliStatus {
    let mut st = CliStatus {
        tested_version: TESTED_CLI_VERSION.into(),
        ..Default::default()
    };
    let Some(bin) = bin else {
        st.error = Some("The codex command was not found on your PATH.".into());
        return st;
    };
    st.path = Some(bin.display().to_string());
    match run(&bin, &["--version"], env, Duration::from_secs(10)).await {
        Some((true, out)) => {
            st.found = true;
            st.version = out
                .split_whitespace()
                .find(|s| s.starts_with(|c: char| c.is_ascii_digit()))
                .map(str::to_owned);
        }
        _ => {
            st.error = Some(format!("{} didn't run.", bin.display()));
            return st;
        }
    }
    if let Some((success, _)) = run(&bin, &["login", "status"], env, Duration::from_secs(15)).await
    {
        st.logged_in = Some(success);
        if success {
            st.auth_method = Some("Codex CLI".into());
        }
    }
    st
}

/// Does ExUI work with the installed Codex version?
async fn compat_check(version: Option<&str>, compat: Option<&CompatChecker>) -> Check {
    let check = |ok: bool, title: &str, detail: String| Check {
        id: "cli-version".into(),
        ok,
        title: title.into(),
        detail,
        fix: None,
    };
    let Some(version) = version else {
        return check(
            false,
            "Compatibility",
            "Couldn't read the Codex version.".into(),
        );
    };
    if version == TESTED_CLI_VERSION {
        return check(
            true,
            "Compatibility",
            format!("ExUI targets Codex CLI {version}."),
        );
    }
    let Some(compat) = compat else {
        return check(
            true,
            "Compatibility",
            format!("ExUI checks new versions like {version} automatically while it runs."),
        );
    };
    match compat.verdict(version).await {
        Ok(r) if r.compatible => check(
            true,
            "Compatibility",
            format!(
                "Checked {version} automatically. Settings, account, hooks and model list responses match."
            ),
        ),
        Ok(r) => check(
            false,
            "Some pages may not work",
            format!(
                "Codex {version} changed how it reports: {}. These pages need an ExUI update.",
                r.problems.join(", ")
            ),
        ),
        Err(reason) => check(
            false,
            "Compatibility not checked yet",
            format!("Couldn't check {version} ({reason}). Use Re-check to try again."),
        ),
    }
}

/// Did every chat message from Codex make sense to this ExUI?
fn protocol_check(version: Option<&str>) -> Check {
    let seen = crate::claude::drift::seen();
    let cli = version.map_or_else(|| "Codex".to_owned(), |v| format!("Codex {v}"));
    Check {
        id: "protocol".into(),
        ok: seen.is_empty(),
        title: if seen.is_empty() {
            "Chat messages".into()
        } else {
            "Some chat messages aren't shown".into()
        },
        detail: if seen.is_empty() {
            format!("Every message {cli} sent since ExUI started was understood.")
        } else {
            let kinds: Vec<String> = seen.iter().map(|(k, n)| format!("{k} ({n}×)")).collect();
            format!(
                "{cli} sent messages this ExUI doesn't know yet: {}. Chats keep working, but these parts are left out until ExUI is updated.",
                kinds.join(", ")
            )
        },
        fix: None,
    }
}

fn can_read(dir: &Path) -> bool {
    !dir.exists() || std::fs::read_dir(dir).is_ok()
}

pub async fn agy_status(paths: &Paths, env: &EnvSnapshot) -> CliStatus {
    let mut st = CliStatus {
        tested_version: "1.6.4".into(),
        ..Default::default()
    };
    let bin = std::env::var_os("EXUI_AGY_BIN")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| env.which("agy"))
        .or_else(|| {
            let native = paths.home.join(".local/bin/agy");
            native.is_file().then_some(native)
        });
    let Some(bin) = bin else {
        st.error = Some("The agy command was not found on your PATH.".into());
        return st;
    };
    st.path = Some(bin.display().to_string());
    match run(&bin, &["--version"], env, Duration::from_secs(10)).await {
        Some((true, out)) => {
            st.found = true;
            st.version = out
                .split_whitespace()
                .find(|s| s.starts_with(|c: char| c.is_ascii_digit()))
                .map(str::to_owned);
        }
        _ => {
            st.error = Some(format!("{} didn't run.", bin.display()));
            return st;
        }
    }
    if let Some((success, _)) =
        run(&bin, &["login", "--status"], env, Duration::from_secs(15)).await
    {
        st.logged_in = Some(success);
        if success {
            st.auth_method = Some("Antigravity CLI".into());
        }
    }
    st
}

/// `compat`: the running app's compatibility checker (None for the command-line `doctor`).
pub async fn report(
    paths: &Paths,
    bin: Option<PathBuf>,
    env: &EnvSnapshot,
    port_ok: bool,
    compat: Option<&CompatChecker>,
) -> DoctorReport {
    let (cli, agy) = tokio::join!(cli_status(bin, env), agy_status(paths, env));
    let any_cli = cli.found || agy.found;
    let mut checks = vec![Check {
        id: "cli".into(),
        ok: cli.found || agy.found,
        title: if cli.found {
            format!("Codex {}", cli.version.clone().unwrap_or_default())
        } else if agy.found {
            "Codex not installed (optional)".into()
        } else {
            "Codex not found".into()
        },
        detail: if cli.found {
            cli.path.clone().unwrap_or_default()
        } else if agy.found {
            "Running in native Antigravity mode. Install Codex CLI anytime to add GPT models."
                .into()
        } else {
            cli.error.clone().unwrap_or_else(|| {
                "Install Codex CLI (codex) or Google Antigravity CLI (agy).".into()
            })
        },
        fix: (!any_cli).then(|| "install".into()),
    }];
    checks.push(Check {
        id: "antigravity".into(),
        ok: agy.found || cli.found,
        title: if agy.found {
            format!("Antigravity {}", agy.version.clone().unwrap_or_default())
                .trim()
                .to_owned()
        } else {
            "Antigravity CLI not installed (optional)".into()
        },
        detail: if agy.found {
            match agy.logged_in {
                Some(true) => format!("{} · Signed in", agy.path.clone().unwrap_or_default()),
                Some(false) => "Found, but not signed in. Run `agy login` on your Mac.".into(),
                None => agy.path.clone().unwrap_or_default(),
            }
        } else {
            "Optional: install Google Antigravity CLI (agy) for native Gemini and Claude models."
                .into()
        },
        fix: None,
    });
    if agy.found && agy.logged_in == Some(false) && !cli.found {
        checks.push(Check {
            id: "auth".into(),
            ok: false,
            title: "Not signed in to Antigravity".into(),
            detail: "Run `agy login` on your Mac to sign in to Antigravity.".into(),
            fix: Some("login".into()),
        });
    }
    if cli.found {
        checks.push(compat_check(cli.version.as_deref(), compat).await);
        // Only the running server has seen chat traffic (the command-line doctor has none).
        if compat.is_some() {
            checks.push(protocol_check(cli.version.as_deref()));
        }
        let logged_in = cli.logged_in == Some(true);
        checks.push(Check {
            id: "auth".into(),
            ok: logged_in,
            title: if logged_in {
                "Signed in".into()
            } else {
                "Not signed in".into()
            },
            detail: match (&cli.auth_method, &cli.subscription) {
                (Some(m), Some(s)) => format!("{m} · {s}"),
                (Some(m), None) => m.clone(),
                _ => "Sign in to use Codex.".into(),
            },
            fix: (!logged_in).then(|| "login".into()),
        });
    }
    checks.push(Check {
        id: "env".into(),
        ok: env.source == "login-shell",
        title: "Shell environment".into(),
        detail: if env.source == "login-shell" {
            "Loaded from your login shell.".into()
        } else {
            "Couldn't read your login shell; using a default PATH.".into()
        },
        fix: (env.source != "login-shell").then(|| "reload-env".into()),
    });
    let blocked: Vec<String> = ["Documents", "Desktop", "Downloads"]
        .iter()
        .filter(|d| !can_read(&paths.home.join(d)))
        .map(|d| format!("~/{d}"))
        .collect();
    checks.push(Check {
        id: "privacy".into(),
        ok: blocked.is_empty(),
        title: "Folder access".into(),
        detail: if blocked.is_empty() {
            "Can read your folders.".into()
        } else {
            format!(
                "macOS blocks access to {}. Allow it in Privacy & Security → Files and Folders.",
                blocked.join(", ")
            )
        },
        fix: (!blocked.is_empty()).then(|| "privacy".into()),
    });
    checks.push(Check {
        id: "port".into(),
        ok: port_ok,
        title: "Server port".into(),
        detail: if port_ok {
            "Available to ExUI.".into()
        } else {
            "Another program uses the port.".into()
        },
        fix: None,
    });
    let tailscale_app = Path::new("/Applications/Tailscale.app").exists();
    checks.push(Check {
        id: "tailscale".into(),
        ok: tailscale_app,
        title: "Remote access (Tailscale)".into(),
        detail: if tailscale_app {
            "Tailscale is installed.".into()
        } else {
            "Optional: install Tailscale to use ExUI from your phone.".into()
        },
        fix: (!tailscale_app).then(|| "tailscale".into()),
    });
    DoctorReport {
        cli,
        env_source: env.source.clone(),
        checks,
        app_version: env!("CARGO_PKG_VERSION").into(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn tested_version_has_fixtures() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/codex")
            .join(super::TESTED_CLI_VERSION);
        assert!(
            dir.join("basic.jsonl").exists(),
            "record fixtures for {}",
            super::TESTED_CLI_VERSION
        );
    }
}
