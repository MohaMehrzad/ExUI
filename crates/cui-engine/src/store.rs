//! SQLite stores: `app.db` (user data, migrated) and `index.db` (rebuildable cache).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use rusqlite::Connection;
/// Re-exported so dependent crates use the same rusqlite version.
pub use rusqlite::{self, OptionalExtension, params};

/// A connection shared behind a mutex; all access runs on the blocking pool.
#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
    path: PathBuf,
}

/// Versioned schema: index `i` upgrades `user_version` i → i+1.
pub type Migrations = &'static [&'static str];

pub const APP_MIGRATIONS: Migrations = &[
    r#"
CREATE TABLE devices (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL,
    user_agent TEXT,
    remote INTEGER NOT NULL DEFAULT 0,
    revoked_at INTEGER
);
CREATE TABLE workspaces (
    path TEXT PRIMARY KEY,
    pinned INTEGER NOT NULL DEFAULT 0,
    trusted INTEGER NOT NULL DEFAULT 0,
    hidden INTEGER NOT NULL DEFAULT 0,
    added_at INTEGER NOT NULL,
    last_used_at INTEGER,
    defaults TEXT
);
CREATE TABLE session_meta (
    session_id TEXT PRIMARY KEY,
    title TEXT,
    pinned INTEGER NOT NULL DEFAULT 0,
    archived INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    device_id TEXT,
    action TEXT NOT NULL,
    detail TEXT
);
CREATE TABLE child_processes (
    pid INTEGER PRIMARY KEY,
    start_time_us INTEGER NOT NULL,
    session_id TEXT,
    started_at INTEGER NOT NULL
);
"#,
    r#"
-- Web Push: one subscription per device that turned notifications on (cui-server/src/push.rs).
CREATE TABLE push_subscriptions (
    endpoint TEXT PRIMARY KEY,
    device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    p256dh BLOB NOT NULL,
    auth BLOB NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX push_subscriptions_device ON push_subscriptions(device_id);
"#,
    r#"
-- "Try N ways": one prompt, several sessions in git worktrees (cui-engine/src/attempts.rs).
CREATE TABLE attempt_groups (
    id TEXT PRIMARY KEY,
    repo TEXT NOT NULL,
    base TEXT NOT NULL,
    prompt TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    status TEXT NOT NULL,
    kept INTEGER
);
CREATE TABLE attempts (
    group_id TEXT NOT NULL REFERENCES attempt_groups(id) ON DELETE CASCADE,
    n INTEGER NOT NULL,
    session_id TEXT NOT NULL,
    style TEXT NOT NULL,
    worktree TEXT NOT NULL,
    branch TEXT NOT NULL,
    PRIMARY KEY (group_id, n)
);
"#,
    "CREATE TABLE checkpoints(session_id TEXT NOT NULL,turn_id TEXT NOT NULL,patch TEXT NOT NULL,UNIQUE(session_id,turn_id));",
];

/// Bump `INDEX_VERSION` whenever the parser or schema changes: the cache is then rebuilt.
pub const INDEX_VERSION: i64 = 5;
pub const INDEX_SCHEMA: &str = r#"
CREATE TABLE files (
    path TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    inode INTEGER NOT NULL,
    size INTEGER NOT NULL,
    mtime_ms INTEGER NOT NULL,
    offset INTEGER NOT NULL,
    state TEXT NOT NULL
);
CREATE TABLE sessions (
    session_id TEXT PRIMARY KEY,
    path TEXT NOT NULL,
    cwd TEXT,
    title TEXT NOT NULL,
    title_source TEXT NOT NULL,
    first_prompt TEXT,
    created_at TEXT,
    updated_at TEXT,
    git_branch TEXT,
    version TEXT,
    entrypoint TEXT,
    leaf_uuid TEXT,
    message_count INTEGER NOT NULL DEFAULT 0,
    cost_usd REAL,
    model TEXT,
    forked_from TEXT,
    size INTEGER NOT NULL DEFAULT 0
);
-- Retain event-time dimensions. The latest session settings can change
-- without incurring another token of usage.
CREATE TABLE token_usage (
    path TEXT NOT NULL,
    origin TEXT NOT NULL,
    stamp TEXT NOT NULL,
    total INTEGER NOT NULL,
    day TEXT NOT NULL,
    project TEXT NOT NULL,
    model TEXT NOT NULL,
    tokens INTEGER NOT NULL,
    PRIMARY KEY(path,origin,stamp,total)
) WITHOUT ROWID;
CREATE INDEX token_usage_day ON token_usage(day);
CREATE INDEX sessions_cwd ON sessions(cwd);
CREATE INDEX sessions_updated ON sessions(updated_at DESC);
-- What you and Codex wrote (prompts and replies, not tool output), for full-text search.
CREATE TABLE messages (
    id INTEGER PRIMARY KEY,
    session_id TEXT NOT NULL,
    uuid TEXT,
    role TEXT NOT NULL,
    text TEXT NOT NULL
);
CREATE INDEX messages_session ON messages(session_id);
CREATE VIRTUAL TABLE messages_fts USING fts5(text, content='messages', content_rowid='id', tokenize='unicode61 remove_diacritics 2');
CREATE TRIGGER messages_ai AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts(rowid, text) VALUES (new.id, new.text);
END;
CREATE TRIGGER messages_ad AFTER DELETE ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, text) VALUES ('delete', old.id, old.text);
END;
"#;

impl Db {
    /// Opens `app.db`, backing it up before running pending migrations.
    pub fn open_app(path: &Path) -> Result<Self> {
        let existed = path.exists();
        let conn = open_conn(path)?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let target = APP_MIGRATIONS.len() as i64;
        if version < target {
            if existed && version > 0 {
                let mut backup = path.with_extension(format!("db.bak-v{version}"));
                // A rolled-back version may be migrated again with newer user data.
                if backup.try_exists()? {
                    backup =
                        path.with_extension(format!("db.bak-v{version}-{}", uuid::Uuid::new_v4()));
                }
                conn.execute("VACUUM INTO ?1", [backup.display().to_string()])
                    .with_context(|| format!("backup before migration to {}", backup.display()))?;
            }
            for (i, sql) in APP_MIGRATIONS.iter().enumerate().skip(version as usize) {
                conn.execute_batch(&format!(
                    "BEGIN; {sql}; PRAGMA user_version = {}; COMMIT;",
                    i + 1
                ))
                .with_context(|| format!("app.db migration {}", i + 1))?;
            }
        }
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            path: path.to_owned(),
        })
    }

    /// Opens `index.db`; deletes and rebuilds it when the index version changed or it's corrupt.
    pub fn open_index(path: &Path) -> Result<Self> {
        let conn = match open_conn(path) {
            Ok(c) => c,
            Err(_) => {
                remove_db_files(path);
                open_conn(path)?
            }
        };
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap_or(-1);
        let conn = if version != INDEX_VERSION {
            drop(conn);
            remove_db_files(path);
            let conn = open_conn(path)?;
            conn.execute_batch(&format!(
                "BEGIN; {INDEX_SCHEMA}; PRAGMA user_version = {INDEX_VERSION}; COMMIT;"
            ))?;
            conn
        } else {
            conn
        };
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            path: path.to_owned(),
        })
    }

    /// In-memory database for tests.
    pub fn open_memory(schema: &str) -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(schema)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            path: PathBuf::from(":memory:"),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Runs `f` with the connection on the blocking thread pool.
    pub async fn call<T, F>(&self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = conn.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            f(&mut guard)
        })
        .await
        .context("database task panicked")?
        .map_err(anyhow::Error::from)
    }

    /// Synchronous access for code already on a blocking thread.
    pub fn call_blocking<T>(
        &self,
        f: impl FnOnce(&mut Connection) -> rusqlite::Result<T>,
    ) -> Result<T> {
        let mut guard = self
            .conn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&mut guard).map_err(anyhow::Error::from)
    }
}

fn open_conn(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path).with_context(|| format!("open {}", path.display()))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    // Prompts and device tokens live here: owner-only.
    for suffix in ["", "-wal", "-shm"] {
        let p = PathBuf::from(format!("{}{suffix}", path.display()));
        if p.exists() {
            crate::paths::set_mode(&p, 0o600)?;
        }
    }
    Ok(conn)
}

fn remove_db_files(path: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// Key/value helpers on app.db.
impl Db {
    pub async fn kv_get(&self, key: &str) -> Result<Option<String>> {
        let key = key.to_owned();
        self.call(move |c| {
            use rusqlite::OptionalExtension;
            c.query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0))
                .optional()
        })
        .await
    }

    pub async fn kv_set(&self, key: &str, value: &str) -> Result<()> {
        let (key, value) = (key.to_owned(), value.to_owned());
        self.call(move |c| {
            c.execute(
                "INSERT INTO kv(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [key, value],
            )
            .map(|_| ())
        })
        .await
    }

    pub async fn audit(
        &self,
        device_id: Option<String>,
        action: &str,
        detail: Option<String>,
    ) -> Result<()> {
        let action = action.to_owned();
        self.call(move |c| {
            c.execute(
                "INSERT INTO audit_log(at, device_id, action, detail) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![now_ms(), device_id, action, detail],
            )
            .map(|_| ())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn app_db_migrates_and_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let db = Db::open_app(&path).unwrap();
        db.kv_set("a", "1").await.unwrap();
        drop(db);
        let db = Db::open_app(&path).unwrap();
        assert_eq!(db.kv_get("a").await.unwrap().as_deref(), Some("1"));
        let v: i64 = db
            .call(|c| c.query_row("PRAGMA user_version", [], |r| r.get(0)))
            .await
            .unwrap();
        assert_eq!(v, APP_MIGRATIONS.len() as i64);
    }

    #[test]
    fn migration_after_rollback_preserves_the_first_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(APP_MIGRATIONS[0]).unwrap();
            db.execute_batch("PRAGMA user_version = 1").unwrap();
        }
        drop(Db::open_app(&path).unwrap());
        let backup = dir.path().join("app.db.bak-v1");
        let original = std::fs::read(&backup).unwrap();
        std::fs::copy(&backup, &path).unwrap();
        drop(Db::open_app(&path).unwrap());
        assert_eq!(std::fs::read(backup).unwrap(), original);
    }

    #[tokio::test]
    async fn index_db_rebuilds_on_version_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("CREATE TABLE junk(x); PRAGMA user_version = 999;")
                .unwrap();
        }
        let db = Db::open_index(&path).unwrap();
        let n: i64 = db
            .call(|c| {
                c.query_row(
                    "SELECT count(*) FROM sqlite_master WHERE name = 'junk'",
                    [],
                    |r| r.get(0),
                )
            })
            .await
            .unwrap();
        assert_eq!(n, 0);
    }
}
