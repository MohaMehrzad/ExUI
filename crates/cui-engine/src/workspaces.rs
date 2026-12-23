//! Workspaces (folders Codex runs in), folder browsing and git status.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use ts_rs::TS;

use crate::history::Indexer;
use crate::paths::Paths;
use crate::store::{Db, now_ms};

#[derive(Debug, Clone, Serialize, TS, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Workspace {
    pub path: String,
    pub name: String,
    pub display_path: String,
    pub pinned: bool,
    pub trusted: bool,
    pub exists: bool,
    #[ts(type = "number")]
    pub session_count: i64,
    pub last_activity: Option<String>,
}

#[derive(Clone)]
pub struct Workspaces {
    db: Db,
    paths: Paths,
    /// `~/.codex/config.toml` is large and every running CLI rewrites it, but the trust flags in it
    /// change rarely: parse it again only when its size or modification time changed.
    cli_trust: Arc<Mutex<Option<CliTrust>>>,
}

struct CliTrust {
    modified: Option<SystemTime>,
    len: u64,
    trusted: Arc<BTreeMap<String, bool>>,
}

#[derive(Default)]
struct Row {
    pinned: bool,
    trusted: bool,
    hidden: bool,
    last_used_ms: Option<i64>,
}

impl Workspaces {
    pub fn new(db: Db, paths: Paths) -> Self {
        Self {
            db,
            paths,
            cli_trust: Arc::new(Mutex::new(None)),
        }
    }

    /// Folders from three sources: added here, used by indexed sessions, known to the CLI.
    pub async fn list(&self, indexer: &Indexer) -> Result<Vec<Workspace>> {
        let rows: Vec<(String, Row)> = self
            .db
            .call(|c| {
                let mut st = c.prepare(
                    "SELECT path, pinned, trusted, hidden, last_used_at FROM workspaces",
                )?;
                st.query_map([], |r| {
                    Ok((
                        r.get(0)?,
                        Row {
                            pinned: r.get(1)?,
                            trusted: r.get(2)?,
                            hidden: r.get(3)?,
                            last_used_ms: r.get(4)?,
                        },
                    ))
                })?
                .collect()
            })
            .await?;
        let mut map: BTreeMap<String, (Row, i64, Option<String>)> = BTreeMap::new();
        for (path, row) in rows {
            map.insert(path, (row, 0, None));
        }
        for (cwd, count, last) in indexer.folders().await? {
            let entry = map.entry(cwd).or_default();
            entry.1 = count;
            entry.2 = last;
        }
        let cli_trust = self.cli_trusted_projects();
        for path in cli_trust.keys() {
            map.entry(path.clone()).or_default();
        }
        let mut out: Vec<(Workspace, Option<i64>)> = map
            .into_iter()
            .filter(|(_, (row, _, _))| !row.hidden)
            .map(|(path, (row, count, last))| {
                let p = PathBuf::from(&path);
                let ws = Workspace {
                    name: p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.clone()),
                    display_path: self.paths.display(&p),
                    pinned: row.pinned,
                    trusted: row.trusted || cli_trust.get(&path).copied().unwrap_or(false),
                    exists: p.is_dir(),
                    session_count: count,
                    last_activity: last,
                    path,
                };
                (ws, row.last_used_ms)
            })
            .filter(|(ws, _)| ws.exists || ws.session_count > 0 || ws.pinned)
            .collect();
        // Pinned first, then most recent activity.
        out.sort_by(|(a, au), (b, bu)| {
            b.pinned.cmp(&a.pinned).then_with(|| {
                let ak = a
                    .last_activity
                    .clone()
                    .unwrap_or_default()
                    .max(ms_to_iso(*au));
                let bk = b
                    .last_activity
                    .clone()
                    .unwrap_or_default()
                    .max(ms_to_iso(*bu));
                bk.cmp(&ak)
            })
        });
        Ok(out.into_iter().map(|(w, _)| w).collect())
    }

    /// `projects.<path>.trust_level` from `~/.codex/config.toml` (other fields are ignored).
    fn cli_trusted_projects(&self) -> Arc<BTreeMap<String, bool>> {
        let meta = std::fs::metadata(&self.paths.claude_json).ok();
        let (modified, len) = (
            meta.as_ref().and_then(|m| m.modified().ok()),
            meta.as_ref().map_or(0, |m| m.len()),
        );
        let mut cache = self.cli_trust.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(c) = cache.as_ref()
            && c.modified == modified
            && c.len == len
        {
            return c.trusted.clone();
        }
        let trusted = Arc::new(Self::parse_cli_trust(&self.paths.claude_json));
        *cache = Some(CliTrust {
            modified,
            len,
            trusted: trusted.clone(),
        });
        trusted
    }

    fn parse_cli_trust(path: &Path) -> BTreeMap<String, bool> {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return BTreeMap::new();
        };
        let Ok(doc) = raw.parse::<toml_edit::DocumentMut>() else {
            return BTreeMap::new();
        };
        let Some(projects) = doc.get("projects").and_then(|p| p.as_table_like()) else {
            return BTreeMap::new();
        };
        projects
            .iter()
            .map(|(k, p)| {
                (
                    k.to_owned(),
                    p.get("trust_level").and_then(|t| t.as_str()) == Some("trusted"),
                )
            })
            .collect()
    }

    pub async fn add(&self, path: &Path) -> Result<String> {
        let canonical = std::fs::canonicalize(path)
            .with_context(|| format!("{} doesn't exist", path.display()))?;
        if !canonical.is_dir() {
            bail!("{} is not a folder", canonical.display());
        }
        let p = canonical.display().to_string();
        let key = p.clone();
        self.db
            .call(move |c| {
                c.execute(
                    "INSERT INTO workspaces(path, added_at, last_used_at) VALUES (?1, ?2, ?2)
                     ON CONFLICT(path) DO UPDATE SET hidden = 0, last_used_at = excluded.last_used_at",
                    params![key, now_ms()],
                )
            })
            .await?;
        Ok(p)
    }

    pub async fn update(
        &self,
        path: &str,
        pinned: Option<bool>,
        trusted: Option<bool>,
        hidden: Option<bool>,
    ) -> Result<()> {
        let path = path.to_owned();
        self.db
            .call(move |c| {
                c.execute(
                    "INSERT INTO workspaces(path, added_at) VALUES (?1, ?2) ON CONFLICT(path) DO NOTHING",
                    params![path, now_ms()],
                )?;
                if let Some(v) = pinned {
                    c.execute("UPDATE workspaces SET pinned = ?2 WHERE path = ?1", params![path, v])?;
                }
                if let Some(v) = trusted {
                    c.execute("UPDATE workspaces SET trusted = ?2 WHERE path = ?1", params![path, v])?;
                }
                if let Some(v) = hidden {
                    c.execute("UPDATE workspaces SET hidden = ?2 WHERE path = ?1", params![path, v])?;
                }
                Ok(())
            })
            .await
    }

    pub async fn touch(&self, path: &str) -> Result<()> {
        let path = path.to_owned();
        self.db
            .call(move |c| {
                c.execute(
                    "INSERT INTO workspaces(path, added_at, last_used_at) VALUES (?1, ?2, ?2)
                     ON CONFLICT(path) DO UPDATE SET last_used_at = excluded.last_used_at, hidden = 0",
                    params![path, now_ms()],
                )
            })
            .await
            .map(|_| ())
    }

    /// Trusted here, or trusted in the CLI's own trust dialog.
    pub async fn is_trusted(&self, path: &str) -> Result<bool> {
        let key = path.to_owned();
        let ours: Option<bool> = self
            .db
            .call(move |c| {
                c.query_row(
                    "SELECT trusted FROM workspaces WHERE path = ?1",
                    [key],
                    |r| r.get(0),
                )
                .optional()
            })
            .await?;
        Ok(ours.unwrap_or(false)
            || self
                .cli_trusted_projects()
                .get(path)
                .copied()
                .unwrap_or(false))
    }
}

fn ms_to_iso(ms: Option<i64>) -> String {
    // Only used for ordering against ISO timestamps; seconds precision is enough.
    match ms {
        Some(ms) => {
            let secs = ms / 1000;
            let days = secs.div_euclid(86_400);
            let rem = secs.rem_euclid(86_400);
            let (y, m, d) = civil_from_days(days);
            format!(
                "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
                rem / 3600,
                (rem % 3600) / 60,
                rem % 60
            )
        }
        None => String::new(),
    }
}

/// Days since 1970-01-01 → (year, month, day). (Howard Hinnant's algorithm.)
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DirEntryInfo {
    pub name: String,
    pub path: String,
    pub is_git: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DirListing {
    pub path: String,
    pub display_path: String,
    pub parent: Option<String>,
    pub home: String,
    pub entries: Vec<DirEntryInfo>,
}

/// Lists sub-folders only (never file names or contents).
pub fn list_dirs(paths: &Paths, path: Option<&Path>, show_hidden: bool) -> Result<DirListing> {
    let target = match path {
        Some(p) if p.as_os_str().is_empty() => paths.home.clone(),
        Some(p) if p.starts_with("~") => paths.home.join(p.strip_prefix("~").unwrap_or(p)),
        Some(p) => p.to_owned(),
        None => paths.home.clone(),
    };
    let dir = std::fs::canonicalize(&target)
        .with_context(|| format!("{} doesn't exist", target.display()))?;
    if !dir.is_dir() {
        bail!("{} is not a folder", dir.display());
    }
    let mut entries = Vec::new();
    for e in std::fs::read_dir(&dir)
        .with_context(|| format!("can't read {}", dir.display()))?
        .flatten()
    {
        let name = e.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let p = e.path();
        // Follow symlinks to folders, skip everything else.
        if !std::fs::metadata(&p).map(|m| m.is_dir()).unwrap_or(false) {
            continue;
        }
        entries.push(DirEntryInfo {
            is_git: p.join(".git").exists(),
            path: p.display().to_string(),
            name,
        });
    }
    entries.sort_by_key(|e| e.name.to_lowercase());
    Ok(DirListing {
        display_path: paths.display(&dir),
        parent: dir.parent().map(|p| p.display().to_string()),
        path: dir.display().to_string(),
        home: paths.home.display().to_string(),
        entries,
    })
}

/// Shows the macOS folder picker (only meaningful for a browser on this Mac).
pub async fn choose_folder() -> Result<Option<String>> {
    let script = r#"POSIX path of (choose folder with prompt "Choose a folder for Codex")"#;
    let out = tokio::time::timeout(
        Duration::from_secs(600),
        tokio::process::Command::new("/usr/bin/osascript")
            .args(["-e", script])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .context("folder picker timed out")??;
    if !out.status.success() {
        return Ok(None); // cancelled
    }
    let path = String::from_utf8_lossy(&out.stdout)
        .trim()
        .trim_end_matches('/')
        .to_owned();
    Ok((!path.is_empty()).then_some(if path.is_empty() { "/".into() } else { path }))
}

#[derive(Debug, Clone, Serialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GitStatus {
    pub is_repo: bool,
    pub branch: Option<String>,
    pub changed: u32,
}

pub async fn git_status(path: &Path) -> GitStatus {
    async fn git(path: &Path, args: &[&str]) -> Option<String> {
        let out = tokio::time::timeout(
            Duration::from_secs(3),
            tokio::process::Command::new("git")
                .arg("-C")
                .arg(path)
                // A repository's own config can name a program for `git status` to run
                // (core.fsmonitor); this runs on any folder, trusted or not.
                .args(["-c", "core.fsmonitor=false"])
                .args(args)
                .kill_on_drop(true)
                .output(),
        )
        .await
        .ok()?
        .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }
    let Some(branch) = git(path, &["rev-parse", "--abbrev-ref", "HEAD"]).await else {
        return GitStatus::default();
    };
    let changed = git(path, &["status", "--porcelain=v1"])
        .await
        .map(|s| s.lines().count() as u32)
        .unwrap_or(0);
    GitStatus {
        is_repo: true,
        branch: Some(branch.trim().to_owned()),
        changed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_from_ms() {
        assert_eq!(ms_to_iso(Some(0)), "1970-01-01T00:00:00Z");
        assert_eq!(ms_to_iso(Some(1_796_626_800_000)), "2026-12-07T07:00:00Z");
    }

    #[test]
    fn lists_only_directories() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("b")).unwrap();
        std::fs::create_dir(dir.path().join("A")).unwrap();
        std::fs::create_dir(dir.path().join(".hidden")).unwrap();
        std::fs::write(dir.path().join("file.txt"), "x").unwrap();
        let paths = Paths::detect().unwrap();
        let l = list_dirs(&paths, Some(dir.path()), false).unwrap();
        let names: Vec<_> = l.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["A", "b"]);
    }
}
