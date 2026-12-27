//! Codex resources are restricted by kind, extension and canonical directory.
//! Only user and known project resources may be edited.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::settings::{SettingsStore, hash_content, write_atomic};
use crate::paths::Paths;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum ResourceKind {
    Agent,
    Hooks,
    Skill,
    Command,
    OutputStyle,
    Memory,
    Rule,
    AutoMemory,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ResourceSource {
    User,
    Project,
    Local,
    Plugin,
    Synced,
    Managed,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ResourceItem {
    pub kind: ResourceKind,
    pub name: String,
    pub description: Option<String>,
    pub path: String,
    pub source: ResourceSource,
    /// Plugin id (`name@marketplace`) for plugin-provided items.
    pub plugin: Option<String>,
    pub read_only: bool,
    pub exists: bool,
    #[ts(type = "number | null")]
    pub modified_ms: Option<i64>,
    /// A few listing fields from the frontmatter (model, tools, color, paths…).
    pub meta: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ResourceContent {
    pub path: String,
    pub exists: bool,
    pub read_only: bool,
    pub hash: String,
    pub content: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ResourceError {
    #[error("This file changed since you opened it.")]
    Conflict(Box<ResourceContent>),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    BadRequest(String),
    #[error("Not found.")]
    NotFound,
    #[error(transparent)]
    Io(#[from] anyhow::Error),
}

const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const LISTING_KEYS: &[&str] = &[
    "model",
    "tools",
    "color",
    "effort",
    "paths",
    "argument-hint",
    "allowed-tools",
    "type",
];

#[derive(Clone)]
pub struct ResourceFiles {
    paths: Paths,
    history: SettingsStore,
    writer: std::sync::Arc<std::sync::Mutex<()>>,
}

struct Root {
    dir: PathBuf,
    source: ResourceSource,
    plugin: Option<String>,
}

impl ResourceFiles {
    pub fn new(paths: Paths, history: SettingsStore) -> Self {
        Self {
            paths,
            history,
            writer: Default::default(),
        }
    }

    fn user(&self, sub: &str) -> PathBuf {
        self.paths.claude_dir.join(sub)
    }

    fn roots(&self, kind: ResourceKind, project: Option<&Path>) -> Vec<Root> {
        use ResourceKind::*;
        let sub = match kind {
            Agent => "agents",
            Skill => "skills",
            Rule => "rules",
            AutoMemory => "memories",
            _ => return vec![],
        };
        let mut roots = vec![];
        if kind == AutoMemory {
            return vec![Root {
                dir: self.user(sub),
                source: ResourceSource::Managed,
                plugin: None,
            }];
        }
        if let Some(project) = project {
            let dir = project
                .join(if kind == Skill { ".agents" } else { ".codex" })
                .join(sub);
            roots.push(Root {
                dir,
                source: ResourceSource::Project,
                plugin: None,
            });
        }
        roots.push(Root {
            dir: self.user(sub),
            source: ResourceSource::User,
            plugin: None,
        });
        if kind == Skill {
            if self.paths.claude_dir == self.paths.home.join(".codex") {
                roots.push(Root {
                    dir: self.paths.home.join(".agents/skills"),
                    source: ResourceSource::User,
                    plugin: None,
                });
            }
            roots.push(Root {
                dir: self.user("skills/.system"),
                source: ResourceSource::Managed,
                plugin: None,
            });
        }
        if matches!(kind, Skill | Agent) {
            for market in directories(&self.user("plugins/cache")) {
                for plugin in directories(&market) {
                    for version in directories(&plugin) {
                        let name = format!(
                            "{}@{}",
                            plugin.file_name().unwrap_or_default().to_string_lossy(),
                            market.file_name().unwrap_or_default().to_string_lossy()
                        );
                        roots.push(Root {
                            dir: version.join(sub),
                            source: ResourceSource::Plugin,
                            plugin: Some(name),
                        });
                    }
                }
            }
        }
        roots
    }

    pub fn list(&self, kind: ResourceKind, project: Option<&Path>) -> Vec<ResourceItem> {
        if matches!(kind, ResourceKind::Memory | ResourceKind::Hooks) {
            return self.fixed_files(kind, project);
        }
        let mut out = Vec::new();
        for root in self.roots(kind, project) {
            if !safe_path(&root.dir) {
                continue;
            }
            let mut files = Vec::new();
            find_files(&root.dir, kind, 0, &mut files);
            for file in files {
                let fm = if kind == ResourceKind::Agent {
                    std::fs::read_to_string(&file)
                        .ok()
                        .and_then(|s| super::settings::parse_toml(&s).ok())
                        .and_then(|v| {
                            v.as_object().map(|map| {
                                map.iter()
                                    .filter_map(|(k, v)| {
                                        Some((k.to_owned(), v.as_str()?.to_owned()))
                                    })
                                    .collect()
                            })
                        })
                        .unwrap_or_default()
                } else {
                    read_frontmatter(&file)
                };
                let name = fm
                    .get("name")
                    .cloned()
                    .unwrap_or_else(|| default_name(kind, &root.dir, &file));
                out.push(ResourceItem {
                    kind,
                    description: fm.get("description").cloned(),
                    meta: LISTING_KEYS
                        .iter()
                        .filter_map(|k| fm.get(*k).map(|v| (k.to_string(), v.clone())))
                        .collect(),
                    name,
                    path: file.display().to_string(),
                    read_only: matches!(
                        root.source,
                        ResourceSource::Plugin | ResourceSource::Synced | ResourceSource::Managed
                    ),
                    source: root.source,
                    plugin: root.plugin.clone(),
                    exists: true,
                    modified_ms: modified_ms(&file),
                });
            }
        }
        out
    }

    fn fixed_files(&self, kind: ResourceKind, project: Option<&Path>) -> Vec<ResourceItem> {
        use ResourceSource::*;
        let mut spots = vec![];
        if kind == ResourceKind::Hooks {
            spots.push(("Your hooks", self.user("hooks.json"), User));
            if let Some(p) = project {
                spots.push(("Project hooks", p.join(".codex/hooks.json"), Project));
            }
            spots.push((
                "System hooks",
                PathBuf::from("/etc/codex/hooks.json"),
                Managed,
            ));
        } else {
            spots.push(("Your instructions", self.user("AGENTS.md"), User));
            spots.push(("User override", self.user("AGENTS.override.md"), User));
            if let Some(p) = project {
                spots.push(("Project instructions", p.join("AGENTS.md"), Project));
                spots.push(("Project override", p.join("AGENTS.override.md"), Project));
            }
        }
        spots
            .into_iter()
            .filter(|(_, p, s)| *s != Managed || p.is_file())
            .map(|(name, path, source)| ResourceItem {
                kind,
                name: name.into(),
                description: None,
                path: path.to_string_lossy().into_owned(),
                source,
                plugin: None,
                read_only: source == Managed || !safe_path(&path),
                exists: path.is_file(),
                modified_ms: modified_ms(&path),
                meta: Default::default(),
            })
            .collect()
    }

    fn check_writable(&self, path: &Path, projects: &[PathBuf]) -> Result<PathBuf, ResourceError> {
        if !safe_path(path) {
            return Err(ResourceError::Forbidden(
                "The location is outside the editable folders or contains a link.".into(),
            ));
        }
        let allowed = |dir: &Path| {
            let Ok(rel) = path.strip_prefix(dir) else {
                return false;
            };
            let Ok(()) = valid_resource_name(rel) else {
                return false;
            };
            true
        };
        let skill = |dir: &Path| path.strip_prefix(dir).is_ok_and(valid_skill);
        if allowed(&self.paths.claude_dir)
            || (self.paths.claude_dir == self.paths.home.join(".codex")
                && skill(&self.paths.home.join(".agents/skills")))
            || projects.iter().any(|p| {
                path == p.join("AGENTS.md")
                    || path == p.join("AGENTS.override.md")
                    || allowed(&p.join(".codex"))
                    || skill(&p.join(".agents/skills"))
            })
        {
            Ok(path.to_owned())
        } else {
            Err(ResourceError::Forbidden(
                "Only Codex resource files can be edited here.".into(),
            ))
        }
    }

    fn check_readable(&self, path: &Path, projects: &[PathBuf]) -> Result<bool, ResourceError> {
        if self.check_writable(path, projects).is_ok() {
            return Ok(false);
        }
        let system_hook =
            path == Path::new("/etc/codex/hooks.json") && path.is_file() && !path.is_symlink();
        if system_hook
            || (safe_path(path)
                && (path.strip_prefix(self.user("memories")).is_ok_and(|rel| {
                    rel.components().count() == 1 && rel.extension().is_some_and(|x| x == "md")
                }) || path
                    .strip_prefix(self.user("skills/.system"))
                    .is_ok_and(valid_skill)
                    || path
                        .strip_prefix(self.user("plugins/cache"))
                        .is_ok_and(|rel| {
                            let mut parts = rel.components();
                            let _ = parts.nth(2);
                            valid_resource_name(parts.as_path()).is_ok()
                        })))
        {
            Ok(true)
        } else {
            Err(ResourceError::Forbidden(
                "That file cannot be opened here.".into(),
            ))
        }
    }

    pub fn read(
        &self,
        path: &Path,
        projects: &[PathBuf],
    ) -> Result<ResourceContent, ResourceError> {
        let read_only = self.check_readable(path, projects)?;
        match std::fs::metadata(path) {
            Ok(m) if m.len() > MAX_FILE_BYTES => Err(ResourceError::BadRequest(
                "This file is too large to edit here.".into(),
            )),
            Ok(_) => {
                let bytes = std::fs::read(path).map_err(anyhow::Error::from)?;
                Ok(ResourceContent {
                    path: path.display().to_string(),
                    exists: true,
                    read_only,
                    hash: hash_content(&bytes),
                    content: String::from_utf8_lossy(&bytes).into_owned(),
                })
            }
            Err(e) if !read_only && e.kind() == std::io::ErrorKind::NotFound => {
                Ok(ResourceContent {
                    path: path.display().to_string(),
                    exists: false,
                    read_only,
                    hash: String::new(),
                    content: String::new(),
                })
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(ResourceError::NotFound),
            Err(e) => Err(anyhow::Error::from(e).into()),
        }
    }

    /// Validate native rules and hooks outside the active Codex home. The command passed to
    /// execpolicy is a policy lookup only, never executed.
    pub async fn validate_candidate(
        &self,
        path: &Path,
        content: &str,
        projects: &[PathBuf],
        probes: &super::probe::ProbeManager,
    ) -> Result<(), ResourceError> {
        self.check_writable(path, projects)?;
        if content.len() as u64 > MAX_FILE_BYTES {
            return Err(ResourceError::BadRequest("This file is too large.".into()));
        }
        let hooks = path.ends_with("hooks.json");
        if !hooks && path.extension().is_none_or(|s| s != "rules") {
            return Ok(());
        }
        let tmp = tempfile::tempdir().map_err(anyhow::Error::from)?;
        let home = tmp.path();
        if hooks {
            validate_hook_document(content)?;
            write_atomic(&home.join("hooks.json"), content.as_bytes())?;
            let response = probes
                .rpc(
                    home,
                    "hooks/list",
                    serde_json::json!({"cwds":[home]}),
                    Some(home),
                )
                .await
                .map_err(|e| ResourceError::BadRequest(e.to_string()))?;
            // Codex also reports deserialization errors under warnings.
            if !["errors", "warnings"].iter().all(|field| {
                response["data"][0][*field]
                    .as_array()
                    .is_some_and(|items| items.is_empty())
            }) {
                return Err(ResourceError::BadRequest("Codex could not load the hook definitions. Check their event names and handlers.".into()));
            }
        } else {
            write_atomic(&home.join("check.rules"), content.as_bytes())?;
            let mut cmd = probes.cli.command(
                &super::cli::args([
                    "execpolicy",
                    "check",
                    "--rules",
                    "check.rules",
                    "--",
                    "git",
                    "status",
                ]),
                home,
            )?;
            cmd.env("CODEX_HOME", home)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            let status = tokio::time::timeout(std::time::Duration::from_secs(10), cmd.status())
                .await
                .map_err(|_| ResourceError::BadRequest("Rule validation timed out.".into()))?
                .map_err(anyhow::Error::from)?;
            if !status.success() {
                return Err(ResourceError::BadRequest(
                    "Codex rejected this rule. Check the Starlark syntax and decision.".into(),
                ));
            }
        }
        Ok(())
    }

    /// Saves `content` if the file still has `base_hash` ("" = must not exist yet).
    pub fn write(
        &self,
        path: &Path,
        base_hash: &str,
        content: &str,
        projects: &[PathBuf],
    ) -> Result<ResourceContent, ResourceError> {
        let _guard = self.writer.lock().unwrap_or_else(|p| p.into_inner());
        self.check_writable(path, projects)?;
        if content.len() as u64 > MAX_FILE_BYTES {
            return Err(ResourceError::BadRequest("This file is too large.".into()));
        }
        let current = self.read(path, projects)?;
        if current.hash != base_hash {
            return Err(ResourceError::Conflict(Box::new(current)));
        }
        if path.extension().is_some_and(|x| x == "toml") {
            let agent = super::settings::parse_toml(content).map_err(ResourceError::BadRequest)?;
            for key in ["name", "description", "developer_instructions"] {
                if agent[key].as_str().is_none_or(|s| s.trim().is_empty()) {
                    return Err(ResourceError::BadRequest(format!(
                        "Add a nonempty {key} string."
                    )));
                }
            }
        }
        if path.ends_with("hooks.json") {
            validate_hook_document(content)?;
        }
        if current.exists {
            self.history.remember(path, &current.content)?;
        }
        write_atomic(path, content.as_bytes())?;
        self.read(path, projects)
    }

    /// A permission-rule Undo from ExUI leaves exactly this inactive
    /// placeholder. Capture its hash for the final compare-and-swap, so a
    /// subsequent edit (including any extra comments) is never replaced.
    pub fn creation_base(
        &self,
        path: &Path,
        kind: ResourceKind,
        projects: &[PathBuf],
    ) -> Result<Option<String>, ResourceError> {
        let file = self.read(path, projects)?;
        Ok(
            (!file.exists
                || (kind == ResourceKind::Rule && file.content == "# No active rules.\n"))
                .then_some(file.hash),
        )
    }

    /// Path for a new item: agents/<slug>.toml, skills/<slug>/SKILL.md, …
    pub fn new_path(
        &self,
        kind: ResourceKind,
        source: ResourceSource,
        project: Option<&Path>,
        name: &str,
    ) -> Result<PathBuf, ResourceError> {
        let slug: String = name
            .trim()
            .to_lowercase()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect::<String>()
            .trim_matches('-')
            .to_owned();
        if slug.is_empty() || slug.len() > 64 {
            return Err(ResourceError::BadRequest(
                "Use a short name with letters, numbers and dashes.".into(),
            ));
        }
        if slug == "synced" {
            return Err(ResourceError::BadRequest("That name is reserved.".into()));
        }
        let base = match (source, project) {
            (ResourceSource::User, _) => self.paths.claude_dir.clone(),
            (ResourceSource::Project, Some(p)) => p.join(if kind == ResourceKind::Skill {
                ".agents"
            } else {
                ".codex"
            }),
            _ => return Err(ResourceError::BadRequest("Choose where to save it.".into())),
        };
        Ok(match kind {
            ResourceKind::Agent => base.join("agents").join(format!("{slug}.toml")),
            ResourceKind::Skill => base.join("skills").join(&slug).join("SKILL.md"),
            ResourceKind::Rule => base.join("rules").join(format!("{slug}.rules")),
            ResourceKind::Hooks => base.join("hooks.json"),
            ResourceKind::AutoMemory
            | ResourceKind::Command
            | ResourceKind::OutputStyle
            | ResourceKind::Memory => {
                return Err(ResourceError::BadRequest(
                    "Choose an editable Codex resource.".into(),
                ));
            }
        })
    }

    /// Moves to the macOS Trash (a skill's whole folder).
    pub fn delete(
        &self,
        path: &Path,
        base_hash: &str,
        projects: &[PathBuf],
    ) -> Result<(), ResourceError> {
        let _guard = self.writer.lock().unwrap_or_else(|p| p.into_inner());
        self.check_writable(path, projects)?;
        let old = self.read(path, projects)?;
        if !old.exists {
            return Err(ResourceError::NotFound);
        }
        if old.hash != base_hash {
            return Err(ResourceError::Conflict(Box::new(old)));
        }
        self.history.remember(path, &old.content)?;
        let target = if path.file_name().is_some_and(|n| n == "SKILL.md") {
            path.parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| path.to_owned())
        } else {
            path.to_owned()
        };
        let mut ctx = trash::TrashContext::default();
        #[cfg(target_os = "macos")]
        {
            use trash::macos::{DeleteMethod, TrashContextExtMacos};
            ctx.set_delete_method(DeleteMethod::NsFileManager);
        }
        ctx.delete(&target)
            .map_err(|e| ResourceError::Io(anyhow::anyhow!("couldn't move to Trash: {e}")))?;
        Ok(())
    }

    pub fn history(&self, path: &Path) -> Vec<super::settings::HistoryEntry> {
        self.history.history(path)
    }

    pub fn history_content(&self, path: &Path, id: &str) -> Result<String, ResourceError> {
        self.history
            .history_content(path, id)
            .map_err(|e| ResourceError::BadRequest(e.to_string()))
    }
}

fn validate_hook_document(content: &str) -> Result<(), ResourceError> {
    let doc: serde_json::Value = serde_json::from_str(content).map_err(|e| {
        ResourceError::BadRequest(format!("Invalid hooks JSON at line {}", e.line()))
    })?;
    let hooks = doc["hooks"]
        .as_object()
        .ok_or_else(|| ResourceError::BadRequest("Expected a hooks object.".into()))?;
    for (event, groups) in hooks {
        // Unknown events are otherwise silently dropped by hooks/list.
        if !matches!(
            event.as_str(),
            "PreModelRequest"
                | "PostModelRequest"
                | "PreToolUse"
                | "PermissionRequest"
                | "PostToolUse"
                | "PreCompact"
                | "PostCompact"
                | "SessionStart"
                | "SessionEnd"
                | "UserPromptSubmit"
                | "SubagentStart"
                | "SubagentStop"
                | "Stop"
                | "Interrupt"
        ) {
            return Err(ResourceError::BadRequest(format!(
                "Unknown Codex hook event {event}."
            )));
        }
        if !groups.is_array() {
            return Err(ResourceError::BadRequest(
                "The hooks object must map event names to arrays.".into(),
            ));
        }
    }
    Ok(())
}

fn safe_path(path: &Path) -> bool {
    path.is_absolute()
        && !path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        && path.ancestors().all(|p| {
            if !p.is_symlink() {
                return true;
            }
            // On macOS TMPDIR is typically under /var, a system alias for /private/var.
            if !cfg!(target_os = "macos") || !matches!(p.to_str(), Some("/var" | "/tmp")) {
                return false;
            }
            let name = p.file_name().unwrap_or_default();
            std::fs::read_link(p).is_ok_and(|target| {
                target == Path::new("private").join(name)
                    || target == Path::new("/private").join(name)
            })
        })
}

fn valid_skill(path: &Path) -> bool {
    path.components().count() >= 2
        && path.ends_with("SKILL.md")
        && path
            .components()
            .all(|p| !p.as_os_str().to_string_lossy().starts_with('.'))
}

fn valid_resource_name(rel: &Path) -> Result<(), ()> {
    if matches!(
        rel.to_str(),
        Some("AGENTS.md" | "AGENTS.override.md" | "hooks.json")
    ) || (rel.components().count() == 2
        && ((rel.starts_with("agents") && rel.extension().is_some_and(|s| s == "toml"))
            || (rel.starts_with("rules") && rel.extension().is_some_and(|s| s == "rules"))))
        || rel.strip_prefix("skills").is_ok_and(valid_skill)
    {
        Ok(())
    } else {
        Err(())
    }
}

fn directories(dir: &Path) -> Vec<PathBuf> {
    if !safe_path(dir) {
        return Vec::new();
    }
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect()
}

fn find_files(dir: &Path, kind: ResourceKind, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 10 || out.len() > 5000 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let Ok(ty) = e.file_type() else { continue };
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = e.path();
        if ty.is_dir() && kind == ResourceKind::Skill {
            find_files(&path, kind, depth + 1, out)
        } else if ty.is_file() && e.metadata().is_ok_and(|m| m.len() <= MAX_FILE_BYTES) {
            let ext = path.extension().and_then(|s| s.to_str());
            if match kind {
                ResourceKind::Agent => ext == Some("toml"),
                ResourceKind::Rule => ext == Some("rules"),
                ResourceKind::AutoMemory => ext == Some("md"),
                ResourceKind::Skill => depth > 0 && path.ends_with("SKILL.md"),
                _ => false,
            } {
                out.push(path);
            }
        }
    }
    if depth == 0 {
        out.sort();
    }
}

fn modified_ms(path: &Path) -> Option<i64> {
    let m = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(m.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64)
}

fn default_name(kind: ResourceKind, root: &Path, file: &Path) -> String {
    if kind == ResourceKind::Skill {
        return file
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
    }
    // Commands in sub-folders are namespaced: frontend/x.md → frontend:x
    let rel = file.strip_prefix(root).unwrap_or(file).with_extension("");
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(":")
}

/// Top-level `key: value` pairs of the YAML frontmatter (listing only; block scalars joined).
pub fn read_frontmatter(path: &Path) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return out;
    };
    parse_frontmatter(&text, &mut out);
    out
}

pub fn parse_frontmatter(text: &str, out: &mut std::collections::HashMap<String, String>) {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return;
    }
    let body: Vec<&str> = lines.take_while(|l| l.trim() != "---").collect();
    let mut i = 0;
    while i < body.len() {
        let line = body[i];
        i += 1;
        if line.starts_with([' ', '\t', '-', '#']) || !line.contains(':') {
            continue;
        }
        let (key, rest) = line.split_once(':').unwrap_or((line, ""));
        let key = key.trim().to_owned();
        let rest = rest.trim();
        let value = if rest.starts_with('>') || rest.starts_with('|') || rest.is_empty() {
            let mut parts = Vec::new();
            while i < body.len() && (body[i].starts_with([' ', '\t']) || body[i].trim().is_empty())
            {
                let t = body[i].trim();
                if !t.is_empty() {
                    parts.push(t.trim_start_matches("- ").to_owned());
                }
                i += 1;
            }
            parts.join(if rest.starts_with('|') || rest.is_empty() {
                ", "
            } else {
                " "
            })
        } else {
            rest.trim_matches(|c| c == '"' || c == '\'').to_owned()
        };
        if !value.is_empty() {
            out.insert(key, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> (tempfile::TempDir, ResourceFiles, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let mut paths = Paths::detect().unwrap();
        paths.claude_dir = root.join("codex");
        paths.data_dir = root.join("data");
        std::fs::create_dir_all(paths.claude_dir.join("agents")).unwrap();
        std::fs::create_dir_all(root.join("project/.codex")).unwrap();
        let store = SettingsStore::new(paths.clone());
        (dir, ResourceFiles::new(paths, store), root)
    }

    #[test]
    fn supports_system_temporary_directory() {
        let dir = tempfile::tempdir().unwrap();
        assert!(safe_path(dir.path()));
        std::os::unix::fs::symlink(dir.path(), dir.path().join("loop")).unwrap();
        assert!(!safe_path(&dir.path().join("loop/AGENTS.md")));
    }

    #[test]
    fn parses_listing_frontmatter() {
        let mut m = std::collections::HashMap::new();
        parse_frontmatter(
            "---\nname: reviewer\ndescription: >\n  Reviews code\n  carefully.\ntools: Read, Grep\nallowed-tools:\n  - Bash\n  - Read\nhooks:\n  PreToolUse:\n    - matcher: x\n---\nbody",
            &mut m,
        );
        assert_eq!(m["name"], "reviewer");
        assert_eq!(m["description"], "Reviews code carefully.");
        assert_eq!(m["tools"], "Read, Grep");
        assert_eq!(m["allowed-tools"], "Bash, Read");
    }

    #[test]
    fn rule_undo_reuses_only_the_untouched_placeholder() {
        let (_d, rf, _) = files();
        let kind = ResourceKind::Rule;
        let path = rf
            .new_path(kind, ResourceSource::User, None, "git-status")
            .unwrap();
        let empty = rf.creation_base(&path, kind, &[]).unwrap().unwrap();
        let rule = rf
            .write(
                &path,
                &empty,
                "prefix_rule(pattern=[\"git\", \"status\"], decision=\"allow\")\n",
                &[],
            )
            .unwrap();
        assert!(rf.creation_base(&path, kind, &[]).unwrap().is_none());
        let undo = rf
            .write(&path, &rule.hash, "# No active rules.\n", &[])
            .unwrap();
        let base = rf.creation_base(&path, kind, &[]).unwrap().unwrap();
        assert_eq!(base, undo.hash);
        assert!(
            rf.creation_base(&path, ResourceKind::Agent, &[])
                .unwrap()
                .is_none()
        );
        let updated = rf
            .write(&path, &base, "# No active rules.\n# keep my comment\n", &[])
            .unwrap();
        assert!(rf.creation_base(&path, kind, &[]).unwrap().is_none());
        assert!(matches!(
            rf.write(&path, &base, "replacement", &[]),
            Err(ResourceError::Conflict(_))
        ));
        assert!(matches!(
            rf.delete(&path, &base, &[]),
            Err(ResourceError::Conflict(_))
        ));
        assert_eq!(rf.read(&path, &[]).unwrap().content, updated.content);
    }

    #[test]
    fn writes_only_inside_allowed_roots() {
        let (_d, rf, root) = files();
        let projects = vec![root.join("project")];
        let ok = rf
            .new_path(
                ResourceKind::Agent,
                ResourceSource::User,
                None,
                "Code Reviewer",
            )
            .unwrap();
        assert!(ok.ends_with("agents/code-reviewer.toml"));
        let saved = rf
            .write(&ok, "", "name = \"code-reviewer\"\ndescription = \"Review\"\ndeveloper_instructions = \"Hi\"", &projects)
            .unwrap();
        assert!(saved.exists);
        // Wrong base hash → conflict, nothing written.
        assert!(matches!(
            rf.write(&ok, "stale", "x", &projects),
            Err(ResourceError::Conflict(_))
        ));
        // Outside the roots, traversal, non-Markdown.
        assert!(rf.write(&root.join("evil.md"), "", "x", &projects).is_err());
        assert!(
            rf.write(&root.join("codex/agents/../../evil.md"), "", "x", &projects)
                .is_err()
        );
        assert!(
            rf.write(&root.join("codex/agents/x.sh"), "", "x", &projects)
                .is_err()
        );
        // A symlink inside a root pointing outside is refused.
        std::fs::create_dir_all(root.join("outside")).unwrap();
        std::os::unix::fs::symlink(root.join("outside"), root.join("codex/agents/link")).unwrap();
        assert!(
            rf.write(&root.join("codex/agents/link/x.toml"), "", "x", &projects)
                .is_err()
        );
        // Memory files in a known project are allowed; unknown projects are not.
        assert!(
            rf.write(&root.join("project/AGENTS.md"), "", "# rules", &projects)
                .is_ok()
        );
        assert!(
            rf.write(&root.join("other/AGENTS.md"), "", "# rules", &projects)
                .is_err()
        );
        let listed = rf.list(ResourceKind::Agent, None);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "code-reviewer");
        assert_eq!(rf.history(&ok).len(), 0);
        let cur = rf.read(&ok, &projects).unwrap();
        rf.write(
            &ok,
            &cur.hash,
            "name = \"code-reviewer\"\ndescription = \"Review\"\ndeveloper_instructions = \"Hello\"",
            &projects,
        )
        .unwrap();
        assert_eq!(rf.history(&ok).len(), 1);
    }

    #[test]
    fn fixed_files_and_scoped_rules() {
        let (_d, rf, root) = files();
        let p = root.join("project");
        let dirs = vec![p.clone()];
        let rule = rf
            .new_path(
                ResourceKind::Rule,
                ResourceSource::Project,
                Some(&p),
                "review",
            )
            .unwrap();
        assert!(rule.ends_with(".codex/rules/review.rules"));
        assert!(rf.write(&rule, "", "# Commands", &dirs).is_ok());
        let hooks = p.join(".codex/hooks.json");
        assert!(rf.write(&hooks, "", "{}", &dirs).is_err());
        assert!(rf.write(&hooks, "", r#"{"hooks":{}}"#, &dirs).is_ok());
        assert!(
            rf.write(&p.join(".codex/auth.json"), "", "{}", &dirs)
                .is_err()
        );
        assert!(
            rf.write(
                &root.join("codex/skills/.system/review/SKILL.md"),
                "",
                "x",
                &dirs
            )
            .is_err()
        );
        assert!(
            rf.write(&root.join("codex/memories/MEMORY.md"), "", "x", &dirs)
                .is_err()
        );
        assert!(
            rf.write(&p.join(".agents/skills/example/SKILL.md"), "", "x", &dirs)
                .is_ok()
        );
    }
}
