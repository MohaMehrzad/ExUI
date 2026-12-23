//! The only writer of Codex settings files.
//!
//! Every write: re-read → compare-and-swap on the caller's content hash (409 on mismatch) →
//! JSON-pointer ops (key order and unknown keys preserved) → validation by Codex itself →
//! atomic write → previous version kept in a history ring (Undo). Running CLIs watch and write
//! these files too, which is why nothing is ever written blind.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use ts_rs::TS;

use crate::paths::Paths;
use crate::store::now_ms;

pub const MANAGED_SETTINGS: &str = "/etc/codex/config.toml";
const HISTORY_KEEP: usize = 20;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Scope {
    /// `~/.codex/config.toml` — "All projects".
    User,
    /// `<project>/.codex/config.toml` — shared with the team via git.
    Project,
    /// Reserved for backwards compatibility. Codex has no local file layer.
    Local,
    /// Organization policy (read-only).
    Managed,
}

impl Scope {
    pub fn needs_project(self) -> bool {
        matches!(self, Scope::Project | Scope::Local)
    }
    /// The CLI's own name for the source (`get_settings.sources[].source`).
    pub fn source_name(self) -> &'static str {
        match self {
            Scope::User => "userSettings",
            Scope::Project => "projectSettings",
            Scope::Local => "localSettings",
            Scope::Managed => "policySettings",
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SettingsFile {
    pub scope: Scope,
    pub path: String,
    pub exists: bool,
    pub read_only: bool,
    /// sha256 of the current content (empty string when the file doesn't exist).
    pub hash: String,
    #[ts(type = "Record<string, unknown> | null")]
    pub value: Option<Value>,
    pub content: Option<String>,
    pub parse_error: Option<String>,
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(tag = "op", rename_all = "camelCase")]
#[ts(export)]
pub enum PatchOp {
    /// Set the value at `path` (creates parent objects).
    Set {
        path: String,
        #[ts(type = "unknown")]
        value: Value,
    },
    /// Remove the key at `path` (no-op when absent).
    Remove { path: String },
    /// Append to the array at `path` unless an equal element exists.
    Append {
        path: String,
        #[ts(type = "unknown")]
        value: Value,
    },
    /// Remove every element equal to `value` from the array at `path`.
    RemoveValue {
        path: String,
        #[ts(type = "unknown")]
        value: Value,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("This file changed since you opened it.")]
    Conflict(Box<SettingsFile>),
    #[error("Codex rejected these settings: {0}")]
    Invalid(String),
    #[error("{0}")]
    BadRequest(String),
    #[error("This file is read-only.")]
    ReadOnly,
    #[error(transparent)]
    Io(#[from] anyhow::Error),
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HistoryEntry {
    pub id: String,
    #[ts(type = "number")]
    pub saved_at: i64,
    #[ts(type = "number")]
    pub size: u64,
}

/// Validates a candidate settings object (Codex's own schema via a probe).
#[async_trait::async_trait]
pub trait Validator: Send + Sync {
    /// Ok(true) = validated, Ok(false) = validator unavailable, Err = rejected with reason.
    async fn validate(&self, candidate: &Value) -> Result<bool, String>;
    async fn validate_text(&self, candidate: &Value, _text: &str) -> Result<bool, String> {
        self.validate(candidate).await
    }
}

#[derive(Clone)]
pub struct SettingsStore {
    paths: Paths,
    history_dir: PathBuf,
    managed_path: PathBuf,
    writes: std::sync::Arc<tokio::sync::Mutex<()>>,
}

/// Hex sha256 used as the compare-and-swap token for file contents.
pub fn hash_content(content: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(content)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl SettingsStore {
    pub fn new(paths: Paths) -> Self {
        let history_dir = paths.data_dir.join("history");
        Self {
            paths,
            history_dir,
            managed_path: PathBuf::from(MANAGED_SETTINGS),
            writes: Default::default(),
        }
    }

    pub fn path_for(&self, scope: Scope, project: Option<&Path>) -> Result<PathBuf, SettingsError> {
        let project = || {
            project
                .filter(|p| p.is_absolute())
                .ok_or_else(|| SettingsError::BadRequest("Choose a project first.".into()))
        };
        Ok(match scope {
            Scope::User => self.paths.claude_dir.join("config.toml"),
            Scope::Project => {
                let path = project()?.join(".codex/config.toml");
                if path.is_symlink() || project()?.join(".codex").is_symlink() {
                    return Err(SettingsError::BadRequest(
                        "Project settings cannot be symlinks.".into(),
                    ));
                }
                path
            }
            Scope::Local => {
                return Err(SettingsError::BadRequest(
                    "Codex supports user or project settings.".into(),
                ));
            }
            Scope::Managed => self.managed_path.clone(),
        })
    }

    pub fn read(
        &self,
        scope: Scope,
        project: Option<&Path>,
    ) -> Result<SettingsFile, SettingsError> {
        let path = self.path_for(scope, project)?;
        Ok(read_file(scope, &path))
    }

    /// Applies `ops` to the current file (if `base_hash` still matches) and writes it.
    pub async fn patch(
        &self,
        scope: Scope,
        project: Option<&Path>,
        base_hash: Option<&str>,
        ops: &[PatchOp],
        validator: &dyn Validator,
    ) -> Result<(SettingsFile, bool), SettingsError> {
        let path = self.path_for(scope, project)?;
        let _guard = self.writes.lock().await;
        let current = read_file(scope, &path);
        guard_writable(&current)?;
        if let Some(h) = base_hash
            && h != current.hash
        {
            return Err(SettingsError::Conflict(Box::new(current)));
        }
        if let Some(e) = &current.parse_error {
            return Err(SettingsError::BadRequest(format!(
                "This file isn't valid TOML ({e}). Fix it in the file editor first."
            )));
        }
        let mut value = current
            .value
            .clone()
            .unwrap_or_else(|| Value::Object(Map::new()));
        for op in ops {
            apply_op(&mut value, op).map_err(SettingsError::BadRequest)?;
        }
        let text = render_patch(&current, &value)?;
        self.commit(scope, &path, &current, &text, validator).await
    }

    /// Replaces the whole file (raw editor). Preserves whitespace and comments.
    pub async fn replace(
        &self,
        scope: Scope,
        project: Option<&Path>,
        base_hash: &str,
        content: &str,
        validator: &dyn Validator,
    ) -> Result<(SettingsFile, bool), SettingsError> {
        let path = self.path_for(scope, project)?;
        let _guard = self.writes.lock().await;
        let current = read_file(scope, &path);
        guard_writable(&current)?;
        if base_hash != current.hash {
            return Err(SettingsError::Conflict(Box::new(current)));
        }
        self.commit(scope, &path, &current, content, validator)
            .await
    }

    async fn commit(
        &self,
        scope: Scope,
        path: &Path,
        current: &SettingsFile,
        text: &str,
        validator: &dyn Validator,
    ) -> Result<(SettingsFile, bool), SettingsError> {
        if text.len() > 4 * 1024 * 1024 {
            return Err(SettingsError::BadRequest("Settings exceed 4 MB.".into()));
        }
        let value = parse_toml(text).map_err(SettingsError::BadRequest)?;
        let validated = validator
            .validate_text(&value, text)
            .await
            .map_err(SettingsError::Invalid)?;
        if scope == Scope::Project
            && (path.is_symlink() || path.parent().is_some_and(|p| p.is_symlink()))
        {
            return Err(SettingsError::BadRequest(
                "Project settings cannot be symlinks.".into(),
            ));
        }
        // Re-check right before writing: a CLI may have written in the meantime.
        let latest = read_file(scope, path);
        if latest.hash != current.hash {
            return Err(SettingsError::Conflict(Box::new(latest)));
        }
        if let Some(old) = &current.content {
            self.remember(path, old)?;
        }
        write_atomic(path, text.as_bytes())?;
        Ok((read_file(scope, path), validated))
    }

    fn history_folder(&self, path: &Path) -> PathBuf {
        self.history_dir
            .join(hash_content(path.display().to_string().as_bytes()))
    }

    /// Keeps the previous content (newest 20 versions per file).
    pub fn remember(&self, path: &Path, content: &str) -> Result<()> {
        let dir = self.history_folder(path);
        std::fs::create_dir_all(&dir)?;
        crate::paths::set_mode(&self.history_dir, 0o700)?;
        let mut stamp = now_ms();
        while dir.join(format!("{stamp}.bak")).exists() {
            stamp += 1;
        }
        let file = dir.join(format!("{stamp}.bak"));
        std::fs::write(&file, content)?;
        crate::paths::set_mode(&file, 0o600)?;
        std::fs::write(dir.join("PATH"), path.display().to_string())?;
        let mut entries: Vec<_> = std::fs::read_dir(&dir)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "bak"))
            .collect();
        entries.sort();
        while entries.len() > HISTORY_KEEP {
            let _ = std::fs::remove_file(entries.remove(0));
        }
        Ok(())
    }

    pub fn history(&self, path: &Path) -> Vec<HistoryEntry> {
        let Ok(rd) = std::fs::read_dir(self.history_folder(path)) else {
            return Vec::new();
        };
        let mut out: Vec<HistoryEntry> = rd
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                let stem = p.file_stem()?.to_str()?.to_owned();
                (p.extension()? == "bak").then(|| HistoryEntry {
                    saved_at: stem.parse().unwrap_or(0),
                    size: e.metadata().map(|m| m.len()).unwrap_or(0),
                    id: stem,
                })
            })
            .collect();
        out.sort_by(|a, b| b.saved_at.cmp(&a.saved_at));
        out
    }

    pub fn history_content(&self, path: &Path, id: &str) -> Result<String, SettingsError> {
        if !id.chars().all(|c| c.is_ascii_digit()) {
            return Err(SettingsError::BadRequest("bad version id".into()));
        }
        std::fs::read_to_string(self.history_folder(path).join(format!("{id}.bak")))
            .map_err(|_| SettingsError::BadRequest("That version no longer exists.".into()))
    }
}

fn guard_writable(file: &SettingsFile) -> Result<(), SettingsError> {
    if file.read_only {
        Err(SettingsError::ReadOnly)
    } else {
        Ok(())
    }
}

pub fn read_file(scope: Scope, path: &Path) -> SettingsFile {
    let read_only = scope == Scope::Managed;
    match std::fs::read(path) {
        Ok(bytes) => {
            let content = String::from_utf8_lossy(&bytes).into_owned();
            let (value, parse_error) = if content.trim().is_empty() {
                (Some(Value::Object(Map::new())), None)
            } else {
                match parse_toml(&content) {
                    Ok(v) => (Some(v), None),
                    Err(e) => (None, Some(e)),
                }
            };
            SettingsFile {
                scope,
                path: path.display().to_string(),
                exists: true,
                read_only,
                hash: hash_content(&bytes),
                value,
                content: Some(content),
                parse_error,
            }
        }
        Err(error) => SettingsFile {
            scope,
            path: path.display().to_string(),
            exists: false,
            read_only: read_only || error.kind() != std::io::ErrorKind::NotFound,
            hash: String::new(),
            value: None,
            content: None,
            parse_error: None,
        },
    }
}

/// Rename a same-directory temporary file, preserving mode and resolving a user
/// configuration symlink. Project and resource checks reject symlinks upstream.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let target = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => std::fs::canonicalize(path)
            .with_context(|| format!("{} links to a file that doesn't exist", path.display()))?,
        _ => path.to_owned(),
    };
    let path = target.as_path();
    let dir = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("no parent folder"))?;
    std::fs::create_dir_all(dir)?;
    let mode = std::fs::metadata(path).ok().map(|m| {
        use std::os::unix::fs::PermissionsExt;
        m.permissions().mode()
    });
    let tmp = dir.join(format!(
        ".{}.cui-{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        uuid::Uuid::new_v4()
    ));
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if let Some(mode) = mode {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode))?;
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    Ok(())
}

fn pointer_tokens(path: &str) -> Result<Vec<String>, String> {
    if path.is_empty() || path == "/" {
        return Err("the settings root itself can't be changed this way".into());
    }
    if !path.starts_with('/') {
        return Err(format!("invalid path `{path}`"));
    }
    Ok(path[1..]
        .split('/')
        .map(|t| t.replace("~1", "/").replace("~0", "~"))
        .collect())
}

fn parent_object<'a>(
    root: &'a mut Value,
    tokens: &[String],
    create: bool,
) -> Result<Option<&'a mut Map<String, Value>>, String> {
    let mut cur = root;
    for t in tokens {
        let obj = cur
            .as_object_mut()
            .ok_or_else(|| format!("`{t}` is inside something that isn't an object"))?;
        if !obj.contains_key(t) {
            if !create {
                return Ok(None);
            }
            obj.insert(t.clone(), Value::Object(Map::new()));
        }
        cur = obj.get_mut(t).ok_or("unreachable")?;
    }
    Ok(cur.as_object_mut())
}

pub fn apply_op(root: &mut Value, op: &PatchOp) -> Result<(), String> {
    match op {
        PatchOp::Set { path, value } => {
            let tokens = pointer_tokens(path)?;
            let (last, parents) = tokens.split_last().ok_or("empty path")?;
            let obj = parent_object(root, parents, true)?.ok_or("parent isn't an object")?;
            obj.insert(last.clone(), value.clone());
        }
        PatchOp::Remove { path } => {
            let tokens = pointer_tokens(path)?;
            let (last, parents) = tokens.split_last().ok_or("empty path")?;
            if let Some(obj) = parent_object(root, parents, false)? {
                obj.shift_remove(last);
            }
        }
        PatchOp::Append { path, value } => {
            let tokens = pointer_tokens(path)?;
            let (last, parents) = tokens.split_last().ok_or("empty path")?;
            let obj = parent_object(root, parents, true)?.ok_or("parent isn't an object")?;
            let arr = obj
                .entry(last.clone())
                .or_insert_with(|| Value::Array(Vec::new()));
            let arr = arr
                .as_array_mut()
                .ok_or_else(|| format!("`{last}` isn't a list"))?;
            if !arr.contains(value) {
                arr.push(value.clone());
            }
        }
        PatchOp::RemoveValue { path, value } => {
            let tokens = pointer_tokens(path)?;
            let (last, parents) = tokens.split_last().ok_or("empty path")?;
            if let Some(obj) = parent_object(root, parents, false)?
                && let Some(arr) = obj.get_mut(last).and_then(Value::as_array_mut)
            {
                arr.retain(|v| v != value);
            }
        }
    }
    Ok(())
}

pub fn parse_toml(text: &str) -> Result<Value, String> {
    toml_edit::de::from_str(text).map_err(|e| {
        let at = e.span().map_or(0, |r| r.start.min(text.len()));
        let line = text.as_bytes()[..at]
            .iter()
            .filter(|b| **b == b'\n')
            .count()
            + 1;
        format!("Invalid TOML at line {line}.")
    })
}

// Only rewrite changed keys. Re-serializing the entire document would lose comments,
// inline table style, dotted keys and order, even on a one-key UI toggle.
fn render_patch(current: &SettingsFile, next: &Value) -> Result<String, SettingsError> {
    use toml_edit::{DocumentMut, Item};
    fn merge(
        target: &mut Item,
        old: &Value,
        new: &Value,
        replacement: &Item,
    ) -> Result<(), SettingsError> {
        if old == new {
            return Ok(());
        }
        if let (Some(old), Some(new), Some(table), Some(next)) = (
            old.as_object(),
            new.as_object(),
            target.as_table_like_mut(),
            replacement.as_table_like(),
        ) {
            for key in old.keys().filter(|k| !new.contains_key(*k)) {
                table.remove(key);
            }
            for (key, val) in new {
                let item = next
                    .get(key)
                    .ok_or_else(|| SettingsError::Invalid(format!("Invalid value for {key}")))?;
                if let (Some(prior), Some(dst)) = (old.get(key), table.get_mut(key)) {
                    merge(dst, prior, val, item)?;
                } else {
                    table.insert(key, item.clone());
                }
            }
        } else {
            let mut updated = replacement.clone();
            if let (Some(prev), Some(v)) = (target.as_value(), updated.as_value_mut()) {
                *v.decor_mut() = prev.decor().clone();
            }
            *target = updated;
        }
        Ok(())
    }
    let mut doc: DocumentMut = current
        .content
        .as_deref()
        .unwrap_or("")
        .parse()
        .map_err(|_| SettingsError::BadRequest("Invalid TOML".into()))?;
    let replacement = toml_edit::ser::to_document(next)
        .map_err(|_| SettingsError::BadRequest("Unsupported TOML value".into()))?;
    let empty = Value::Object(Map::new());
    merge(
        doc.as_item_mut(),
        current.value.as_ref().unwrap_or(&empty),
        next,
        replacement.as_item(),
    )?;
    let text = doc.to_string();
    if parse_toml(&text).map_err(SettingsError::BadRequest)? != *next {
        return Err(SettingsError::Invalid(
            "This change cannot be saved without losing data.".into(),
        ));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Always(Result<bool, String>);
    #[async_trait::async_trait]
    impl Validator for Always {
        async fn validate(&self, _: &Value) -> Result<bool, String> {
            self.0.clone()
        }
    }

    fn store() -> (tempfile::TempDir, SettingsStore) {
        let dir = tempfile::tempdir().unwrap();
        let mut paths = Paths::detect().unwrap();
        paths.data_dir = dir.path().join("data");
        paths.claude_dir = dir.path().join("codex");
        std::fs::create_dir_all(&paths.claude_dir).unwrap();
        (dir, SettingsStore::new(paths))
    }

    #[test]
    fn ops_preserve_order_and_unknown_keys() {
        let mut v: Value =
            serde_json::from_str(r#"{"zeta":1,"permissions":{"allow":["A"]},"alpha":{"x":true}}"#)
                .unwrap();
        apply_op(
            &mut v,
            &PatchOp::Append {
                path: "/permissions/allow".into(),
                value: json!("B"),
            },
        )
        .unwrap();
        apply_op(
            &mut v,
            &PatchOp::Append {
                path: "/permissions/allow".into(),
                value: json!("B"),
            },
        )
        .unwrap();
        apply_op(
            &mut v,
            &PatchOp::Set {
                path: "/permissions/defaultMode".into(),
                value: json!("plan"),
            },
        )
        .unwrap();
        apply_op(
            &mut v,
            &PatchOp::RemoveValue {
                path: "/permissions/allow".into(),
                value: json!("A"),
            },
        )
        .unwrap();
        apply_op(
            &mut v,
            &PatchOp::Set {
                path: "/env/A~1B".into(),
                value: json!("1"),
            },
        )
        .unwrap();
        apply_op(
            &mut v,
            &PatchOp::Remove {
                path: "/alpha".into(),
            },
        )
        .unwrap();
        assert_eq!(
            serde_json::to_string(&v).unwrap(),
            r#"{"zeta":1,"permissions":{"allow":["B"],"defaultMode":"plan"},"env":{"A/B":"1"}}"#
        );
    }

    #[tokio::test]
    async fn conflict_history_and_validation() {
        let (_d, s) = store();
        let ok = Always(Ok(true));
        let path = s.path_for(Scope::User, None).unwrap();
        std::fs::write(&path, "model = \"gpt-5\"\n").unwrap();
        let first = s.read(Scope::User, None).unwrap();
        // Someone else writes in between → conflict, nothing written.
        std::fs::write(&path, "# retained\nmodel = \"gpt-5-mini\"\n").unwrap();
        let err = s
            .patch(
                Scope::User,
                None,
                Some(&first.hash),
                &[PatchOp::Set {
                    path: "/x".into(),
                    value: json!(1),
                }],
                &ok,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, SettingsError::Conflict(_)));
        let fresh = s.read(Scope::User, None).unwrap();
        let (after, validated) = s
            .patch(
                Scope::User,
                None,
                Some(&fresh.hash),
                &[PatchOp::Set {
                    path: "/model_context_window".into(),
                    value: json!(30),
                }],
                &ok,
            )
            .await
            .unwrap();
        assert!(validated);
        assert!(after.content.as_deref().unwrap().contains("# retained"));
        assert_eq!(after.value.unwrap()["model_context_window"], 30);
        let hist = s.history(&path);
        assert_eq!(hist.len(), 1);
        assert_eq!(
            s.history_content(&path, &hist[0].id).unwrap(),
            "# retained\nmodel = \"gpt-5-mini\"\n"
        );
        // Rejected by the validator → file untouched.
        let bad = Always(Err("model_context_window".into()));
        let cur = s.read(Scope::User, None).unwrap();
        assert!(
            s.patch(
                Scope::User,
                None,
                Some(&cur.hash),
                &[PatchOp::Set {
                    path: "/model_context_window".into(),
                    value: json!("x")
                }],
                &bad
            )
            .await
            .is_err()
        );
        assert_eq!(s.read(Scope::User, None).unwrap().hash, cur.hash);
    }

    #[tokio::test]
    async fn invalid_toml_is_never_overwritten_by_ops() {
        let (_d, s) = store();
        let path = s.path_for(Scope::User, None).unwrap();
        std::fs::write(&path, "{ broken").unwrap();
        let cur = s.read(Scope::User, None).unwrap();
        assert!(cur.parse_error.is_some());
        let err = s
            .patch(
                Scope::User,
                None,
                Some(&cur.hash),
                &[PatchOp::Set {
                    path: "/a".into(),
                    value: json!(1),
                }],
                &Always(Ok(true)),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, SettingsError::BadRequest(_)));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ broken");
    }

    #[test]
    fn writes_through_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("dotfiles/config.toml");
        std::fs::create_dir_all(real.parent().unwrap()).unwrap();
        std::fs::write(&real, "{}").unwrap();
        let link = dir.path().join("config.toml");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_atomic(&link, b"{\"a\":1}").unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "the link stays a link"
        );
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "{\"a\":1}");
        // A link to nothing is an error, not a new plain file in its place.
        let dangling = dir.path().join("dangling.json");
        std::os::unix::fs::symlink(dir.path().join("missing.json"), &dangling).unwrap();
        assert!(write_atomic(&dangling, b"{}").is_err());
        assert!(
            std::fs::symlink_metadata(&dangling)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn project_scopes_need_a_project() {
        let (_d, s) = store();
        assert!(s.path_for(Scope::Local, None).is_err());
        assert!(
            s.path_for(Scope::Project, Some(Path::new("/tmp/p")))
                .unwrap()
                .ends_with(".codex/config.toml")
        );
    }
}
