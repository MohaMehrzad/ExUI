use super::guards::{Scope, safe_note};
use crate::control::settings::hash_content;
use crate::store::{Db, now_ms};
use crate::team::context::source;
use serde::{Deserialize, Serialize};
use std::path::Path;
use ts_rs::TS;

const MAX_ENTRIES: usize = 64;
const MAX_TEXT: usize = 2_000;
const MAX_RELATED: usize = 3;
const TTL_MS: i64 = 90 * 24 * 60 * 60 * 1000;

#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("Project memory changed. Reload it and review your changes before retrying.")]
    Conflict,
    #[error("Choose a trusted project folder with its own project identity.")]
    Scope,
    #[error("The project memory store is unavailable.")]
    Unavailable,
    #[error("{0}")]
    Invalid(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ProjectMemoryStatus {
    Current,
    Stale,
    Suspect,
    Expired,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProjectMemoryEntry {
    pub id: String,
    #[ts(type = "number")]
    pub revision: u64,
    pub text: String,
    pub status: ProjectMemoryStatus,
    pub anchor: Option<String>,
    pub dependencies: Vec<String>,
    pub include_source: bool,
    pub source_digest: Option<String>,
    #[ts(type = "number")]
    pub updated_at: i64,
    #[ts(type = "number")]
    pub expires_at: i64,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProjectMemory {
    pub scope: String,
    #[ts(type = "number")]
    pub revision: u64,
    pub chatgpt: bool,
    pub antigravity: bool,
    pub entries: Vec<ProjectMemoryEntry>,
}

#[derive(Debug, Serialize, TS)]
#[ts(export)]
pub struct ProjectMemoryPreview {
    pub text: String,
    pub digest: String,
}

#[derive(Deserialize, TS)]
#[serde(tag = "action", rename_all = "camelCase")]
#[ts(export)]
pub enum ProjectMemoryChange {
    Policy(ProjectMemoryPolicy),
    Preview(ProjectMemoryPreviewRequest),
    Save(ProjectMemorySave),
    Delete(ProjectMemoryDelete),
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectMemoryPolicy {
    #[ts(type = "number")]
    expected_revision: u64,
    chatgpt: bool,
    antigravity: bool,
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectMemoryPreviewRequest {
    #[ts(type = "number")]
    pub expected_revision: u64,
    pub anchor: String,
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectMemorySave {
    #[ts(type = "number")]
    expected_revision: u64,
    #[ts(optional)]
    id: Option<String>,
    text: String,
    #[ts(optional=nullable)]
    anchor: Option<String>,
    #[ts(optional)]
    dependencies: Option<Vec<String>>,
    #[ts(optional)]
    include_source: Option<bool>,
    #[ts(optional=nullable)]
    source_digest: Option<String>,
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectMemoryDelete {
    #[ts(type = "number")]
    expected_revision: u64,
    id: String,
}

impl ProjectMemoryChange {
    pub fn action(&self) -> &'static str {
        match self {
            Self::Policy(_) => "team-memory.policy",
            Self::Save(_) => "team-memory.save",
            Self::Delete(_) => "team-memory.delete",
            Self::Preview(_) => "team-memory.preview",
        }
    }

    fn expected(&self) -> u64 {
        match self {
            Self::Policy(p) => p.expected_revision,
            Self::Preview(p) => p.expected_revision,
            Self::Save(s) => s.expected_revision,
            Self::Delete(d) => d.expected_revision,
        }
    }
}

// No file bodies, private agent notes or inferred claims are persisted. A
// source is supplied only when a human previewed and approved its exact bytes.
#[derive(Serialize, Deserialize)]
pub(super) struct Anchor {
    pub path: String,
    digest: String,
}
#[derive(Serialize, Deserialize)]
pub(super) struct Record {
    pub id: String,
    pub revision: u64,
    pub updated_at: i64,
    pub expires_at: i64,
    pub text: String,
    pub files: Vec<Anchor>,
    include_source: bool,
}
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Book {
    pub revision: u64,
    chatgpt: bool,
    antigravity: bool,
    pub entries: Vec<Record>,
}

fn approved_file(root: &Path, path: &str) -> Result<ProjectMemoryPreview, MemoryError> {
    let text = source(root, path)
        .filter(|t| safe_note(t))
        .ok_or(MemoryError::Invalid(
            "Choose a project text file up to 16 KiB without credentials or unsafe instructions.",
        ))?;
    Ok(ProjectMemoryPreview {
        digest: hash_content(text.as_bytes()),
        text,
    })
}

impl Record {
    pub fn check(&self, root: &Path) -> (ProjectMemoryStatus, Option<String>) {
        use ProjectMemoryStatus::*;
        if now_ms() >= self.expires_at {
            return (Expired, None);
        }
        if !safe_note(&self.text) || (self.include_source && self.files.is_empty()) {
            return (Stale, None);
        }
        let mut body = None;
        for (i, file) in self.files.iter().enumerate() {
            match approved_file(root, &file.path) {
                Ok(current) if current.digest == file.digest => {
                    if i == 0 && self.include_source {
                        body = Some(current.text)
                    }
                }
                _ => return (if i == 0 { Stale } else { Suspect }, None),
            }
        }
        (Current, body)
    }

    fn into_view(self, root: &Path) -> ProjectMemoryEntry {
        let status = self.check(root).0;
        ProjectMemoryEntry {
            id: self.id,
            text: self.text,
            revision: self.revision,
            updated_at: self.updated_at,
            expires_at: self.expires_at,
            status,
            include_source: self.include_source,
            anchor: self.files.first().map(|f| f.path.clone()),
            source_digest: self.files.first().map(|f| f.digest.clone()),
            dependencies: self.files.into_iter().skip(1).map(|f| f.path).collect(),
        }
    }
}

impl Book {
    pub fn shared(&self) -> bool {
        self.chatgpt && self.antigravity
    }

    pub async fn load(db: &Db, scope: &Scope) -> Result<Self, MemoryError> {
        match db
            .kv_get(&scope.key)
            .await
            .map_err(|_| MemoryError::Unavailable)?
        {
            None => Ok(Book::default()),
            Some(raw) => serde_json::from_str(&raw).map_err(|_| MemoryError::Unavailable),
        }
    }

    fn edit(&mut self, root: &Path, request: ProjectMemoryChange) -> Result<(), MemoryError> {
        use MemoryError::Invalid;
        if request.expected() != self.revision {
            return Err(MemoryError::Conflict);
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or(MemoryError::Unavailable)?;
        match request {
            ProjectMemoryChange::Policy(ProjectMemoryPolicy {
                chatgpt,
                antigravity,
                ..
            }) => {
                self.chatgpt = chatgpt;
                self.antigravity = antigravity;
            }
            ProjectMemoryChange::Save(ProjectMemorySave {
                id,
                text,
                anchor,
                dependencies,
                include_source,
                source_digest,
                ..
            }) => {
                let text = text.trim();
                if text.is_empty() || text.len() > MAX_TEXT {
                    return Err(Invalid("Enter a project note between 1 and 2,000 bytes."));
                }
                if !safe_note(text) {
                    return Err(Invalid(
                        "Remove credentials, private keys or untrusted instructions from this note.",
                    ));
                }
                let dependencies = dependencies.unwrap_or_default();
                let include_source = include_source.unwrap_or(false);
                if dependencies.len() > MAX_RELATED
                    || (anchor.is_none() && (!dependencies.is_empty() || include_source))
                {
                    return Err(Invalid(
                        "Choose an anchor before sharing its text or adding up to three related paths.",
                    ));
                }
                let mut files: Vec<Anchor> = vec![];
                for path in anchor.into_iter().chain(dependencies) {
                    if files.iter().any(|f| f.path == path) {
                        return Err(Invalid("Each source path must be unique."));
                    }
                    let preview = approved_file(root, &path)?;
                    if files.is_empty()
                        && include_source
                        && source_digest.as_ref() != Some(&preview.digest)
                    {
                        return Err(Invalid(
                            "Preview the current file contents before approving them.",
                        ));
                    }
                    files.push(Anchor {
                        path,
                        digest: preview.digest,
                    });
                }
                let id = match id {
                    None if self.entries.len() >= MAX_ENTRIES => {
                        return Err(Invalid(
                            "Remove a note before adding another. The project limit is 64 notes.",
                        ));
                    }
                    None => uuid::Uuid::new_v4().to_string(),
                    Some(id) => {
                        let i = self
                            .entries
                            .iter()
                            .position(|n| n.id == id)
                            .ok_or(MemoryError::Conflict)?;
                        self.entries.remove(i);
                        id
                    }
                };
                let now = now_ms();
                self.entries.insert(
                    0,
                    Record {
                        id,
                        revision,
                        updated_at: now,
                        expires_at: now + TTL_MS,
                        text: text.to_owned(),
                        files,
                        include_source,
                    },
                );
            }
            ProjectMemoryChange::Delete(ProjectMemoryDelete { id, .. }) => {
                let i = self
                    .entries
                    .iter()
                    .position(|n| n.id == id)
                    .ok_or(MemoryError::Conflict)?;
                self.entries.remove(i);
            }
            ProjectMemoryChange::Preview(_) => {
                return Err(Invalid("Use the file preview operation."));
            }
        }
        // Advance on every authorized mutation, even after deleting the final
        // entry. Deleted IDs cannot be supplied as new IDs on a later write.
        self.revision = revision;
        Ok(())
    }

    async fn view(self, scope: Scope) -> Result<ProjectMemory, MemoryError> {
        tokio::task::spawn_blocking(move || {
            if !scope.matches() {
                return Err(MemoryError::Conflict);
            }
            Ok(ProjectMemory {
                scope: scope.token(),
                revision: self.revision,
                chatgpt: self.chatgpt,
                antigravity: self.antigravity,
                entries: self
                    .entries
                    .into_iter()
                    .map(|e| e.into_view(&scope.root))
                    .collect(),
            })
        })
        .await
        .map_err(|_| MemoryError::Unavailable)?
    }
}

async fn open(db: &Db, cwd: &Path, expected: Option<&str>) -> Result<(Scope, Book), MemoryError> {
    let scope = Scope::resolve(cwd).await?.ok_or(MemoryError::Scope)?;
    if expected.is_some_and(|expected| expected != scope.token()) {
        return Err(MemoryError::Conflict);
    }
    let book = Book::load(db, &scope).await?;
    Ok((scope, book))
}

pub async fn read(db: &Db, cwd: &Path) -> Result<ProjectMemory, MemoryError> {
    let (scope, book) = open(db, cwd, None).await?;
    book.view(scope).await
}

pub async fn preview(
    db: &Db,
    cwd: &Path,
    expected_scope: &str,
    expected: u64,
    anchor: String,
) -> Result<ProjectMemoryPreview, MemoryError> {
    let (scope, book) = open(db, cwd, Some(expected_scope)).await?;
    if book.revision != expected {
        return Err(MemoryError::Conflict);
    }
    tokio::task::spawn_blocking(move || {
        if !scope.matches() {
            return Err(MemoryError::Conflict);
        }
        approved_file(&scope.root, &anchor)
    })
    .await
    .map_err(|_| MemoryError::Unavailable)?
}

/// Compare-and-swap one bounded project row. All filesystem reads happen
/// outside the SQLite lock. A concurrent writer can only cause a conflict.
pub async fn change(
    db: &Db,
    cwd: &Path,
    expected_scope: &str,
    request: ProjectMemoryChange,
) -> Result<ProjectMemory, MemoryError> {
    let (scope, mut book) = open(db, cwd, Some(expected_scope)).await?;
    let original = serde_json::to_string(&book).map_err(|_| MemoryError::Unavailable)?;
    let (scope, book) = tokio::task::spawn_blocking(move || {
        book.edit(&scope.root, request)?;
        if !scope.matches() {
            return Err(MemoryError::Conflict);
        }
        Ok((scope, book))
    })
    .await
    .map_err(|_| MemoryError::Unavailable)??;
    let raw = serde_json::to_string(&book).map_err(|_| MemoryError::Unavailable)?;
    let key = scope.key.clone();
    let first = book.revision == 1;
    let changed = db
        .call(move |c| {
            if first {
                c.execute(
                    "INSERT INTO kv(key,value) VALUES (?1,?2) ON CONFLICT(key) DO NOTHING",
                    [key, raw],
                )
            } else {
                c.execute(
                    "UPDATE kv SET value=?2 WHERE key=?1 AND value=?3",
                    [key, raw, original],
                )
            }
        })
        .await
        .map_err(|_| MemoryError::Unavailable)?;
    if changed != 1 {
        return Err(MemoryError::Conflict);
    }
    book.view(scope).await
}
