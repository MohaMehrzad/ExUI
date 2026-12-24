//! Append-only JSONL transcript writer for standalone Antigravity sessions
//! (when Codex is not installed or a session runs purely on `agy acp`).
//!
//! Writes records in the exact ExUI non-Codex JSONL format already parsed by
//! `history::indexer` and `history::transcript`, so search, sidebar, reload,
//! resume, export, and Trash work identically without Codex.

use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct AgyTranscript {
    path: PathBuf,
    session_id: String,
    cwd: String,
    last_uuid: Option<String>,
}

impl AgyTranscript {
    /// Opens or creates `<root>/exui/<session_id>.jsonl` with `0o600` permissions.
    pub fn open(
        root: &Path,
        session_id: &str,
        cwd: &Path,
        last_uuid: Option<String>,
    ) -> Result<Self> {
        let dir = root.join("exui");
        std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
        crate::paths::set_mode(&dir, 0o700)?;
        let path = dir.join(format!("{session_id}.jsonl"));
        if !path.exists() {
            let file = File::create(&path)?;
            drop(file);
            crate::paths::set_mode(&path, 0o600)?;
        }
        Ok(Self {
            path,
            session_id: session_id.to_owned(),
            cwd: cwd.display().to_string(),
            last_uuid,
        })
    }

    #[cfg(test)]
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn append_record(&mut self, mut record: Value) -> Result<()> {
        let Some(obj) = record.as_object_mut() else {
            return Ok(());
        };
        obj.entry("sessionId")
            .or_insert_with(|| json!(self.session_id));
        obj.entry("cwd").or_insert_with(|| json!(self.cwd));
        obj.entry("timestamp").or_insert_with(|| json!(iso_now()));
        obj.entry("entrypoint")
            .or_insert_with(|| json!("antigravity"));
        let uuid = obj.get("uuid").and_then(Value::as_str).map(str::to_owned);
        if !obj.contains_key("parentUuid") {
            obj.insert("parentUuid".into(), json!(self.last_uuid));
        }
        if let Some(u) = uuid {
            self.last_uuid = Some(u);
        }
        self.write_line(&record)
    }

    pub fn append_title(&self, kind: &str, title: &str) -> Result<()> {
        let record = if kind == "custom-title" {
            json!({"type": "custom-title", "sessionId": self.session_id, "customTitle": title})
        } else {
            json!({"type": "ai-title", "sessionId": self.session_id, "aiTitle": title})
        };
        self.write_line(&record)
    }

    pub fn append_last_prompt(&self, prompt: &str) -> Result<()> {
        let Some(leaf) = &self.last_uuid else {
            return Ok(());
        };
        let record = json!({
            "type": "last-prompt",
            "sessionId": self.session_id,
            "leafUuid": leaf,
            "lastPrompt": prompt.chars().take(240).collect::<String>()
        });
        self.write_line(&record)
    }

    fn write_line(&self, v: &Value) -> Result<()> {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .with_context(|| format!("open {}", self.path.display()))?;
        let line = serde_json::to_string(v)?;
        file.write_all(line.as_bytes())?;
        file.write_all(b"\n")?;
        file.flush()?;
        Ok(())
    }
}

fn iso_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    // Civil date/time in UTC (Howard Hinnant's algorithm, zero external deps).
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3_600;
    let min = (rem % 3_600) / 60;
    let sec = rem % 60;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{Indexer, transcript};
    use crate::store::Db;

    #[tokio::test]
    async fn transcript_is_indexed_and_loadable_without_codex() {
        let dir = tempfile::tempdir().unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let cwd = dir.path().join("proj");
        std::fs::create_dir_all(&cwd).unwrap();
        let mut t = AgyTranscript::open(dir.path(), &id, &cwd, None).unwrap();
        t.append_record(json!({
            "type": "user",
            "uuid": "t1",
            "turnId": "t1",
            "message": {"role": "user", "content": "Inspect main.rs"}
        }))
        .unwrap();
        t.append_record(json!({
            "type": "assistant",
            "uuid": "a1",
            "turnId": "t1",
            "message": {"role": "assistant", "model": "gemini-4-neon-xhigh", "content": [{"type": "text", "text": "Everything looks good."}]}
        }))
        .unwrap();
        t.append_last_prompt("Inspect main.rs").unwrap();

        let idx_db = Db::open_memory(crate::store::INDEX_SCHEMA).unwrap();
        let idx = Indexer::new(idx_db, dir.path().to_path_buf());
        let stats = idx.scan().await.unwrap();
        assert_eq!(stats.parsed, 1);
        let summary = idx.get(&id).await.unwrap().unwrap();
        assert_eq!(summary.title, "Inspect main.rs");
        assert_eq!(summary.model.as_deref(), Some("gemini-4-neon-xhigh"));

        let page = transcript::load_page(t.path(), None, 50).unwrap();
        assert_eq!(page.records.len(), 2);
        assert_eq!(
            page.records[1]["message"]["content"][0]["text"],
            "Everything looks good."
        );
    }
}
