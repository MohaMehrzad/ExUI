//! Append-only JSONL transcript writer for standalone Antigravity sessions
//! (when Codex is not installed or a session runs purely on `agy acp`).
//!
//! Writes records in the exact ExUI non-Codex JSONL format already parsed by
//! `history::indexer` and `history::transcript`, so search, sidebar, reload,
//! resume, export, and Trash work identically without Codex.

use crate::claude::Target;
use crate::history::{codex, transcript};
use crate::store::{Db, OptionalExtension};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// Keep the original locked until a repaired transcript can be published.
/// A canceled launch only drops the private stage.
struct Recovery {
    original: std::fs::File,
    stamp: std::fs::Metadata,
}

impl Recovery {
    fn check(&self, path: &Path) -> Result<()> {
        let current = path.symlink_metadata()?;
        let stamp = |m: &std::fs::Metadata| (m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec());
        anyhow::ensure!(
            current.is_file() && stamp(&self.stamp) == stamp(&current),
            "The history file changed during recovery. Reopen the conversation."
        );
        Ok(())
    }
}

impl Drop for Recovery {
    fn drop(&mut self) {
        let _ = self.original.unlock();
    }
}

/// Only an unfinished JSON object at EOF can be dropped. A whole object
/// without its line feed is still a real message. Other damage is an error.
fn standalone_row(line: &[u8], session: &str) -> Result<Option<Value>> {
    let row: Value = match serde_json::from_slice(line) {
        Ok(row) => row,
        Err(e) if line.last() != Some(&b'\n') && line.first() == Some(&b'{') && e.is_eof() => {
            return Ok(None);
        }
        Err(e) => return Err(e).context("Damaged standalone conversation record"),
    };
    let valid = match row["type"].as_str() {
        Some("last-prompt" | "custom-title" | "ai-title" | "derived-from") => {
            row.get("uuid").is_none()
        }
        Some("user" | "assistant" | "system") => {
            row["entrypoint"] == "antigravity" && row["uuid"].is_string()
        }
        _ => false,
    };
    anyhow::ensure!(
        valid && row["sessionId"] == session,
        "The history record does not match this conversation"
    );
    Ok(Some(row))
}

fn prepare_resume(
    dir: &Path,
    path: &Path,
    session: &str,
) -> Result<Option<(tempfile::TempPath, Recovery)>> {
    let file = codex::open(path)?;
    file.try_lock()
        .context("History is already being written")?;
    let stamp = file.metadata()?;
    let len = stamp.len();
    let guard = Recovery {
        original: file,
        stamp,
    };
    let mut end = [b'\n'];
    if len != 0 {
        guard.original.read_exact_at(&mut end, len - 1)?;
    }
    if end[0] == b'\n' {
        return Ok(None);
    }
    let mut stage = tempfile::NamedTempFile::new_in(dir)?;
    let mut reader = BufReader::new((&guard.original).take(len));
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if standalone_row(&line, session)?.is_none() {
            break;
        }
        stage.write_all(&line)?;
        if line.last() != Some(&b'\n') {
            stage.write_all(b"\n")?;
        }
    }
    stage.as_file().sync_all()?;
    guard.check(path)?;
    Ok(Some((stage.into_temp_path(), guard)))
}

pub struct AgyTranscript {
    path: PathBuf,
    session_id: String,
    cwd: String,
    last_uuid: Option<String>,
    identity: (u64, u64),
    committed: u64,
    staged: Option<(tempfile::TempPath, PathBuf)>,
    recovery: Option<Recovery>,
    pub(super) recovery_notice: Option<String>,
}

impl AgyTranscript {
    #[cfg(test)]
    fn open(root: &Path, target: &Target, cwd: &Path) -> Result<Self> {
        let mut transcript = Self::prepare(root, target, cwd, None)?;
        transcript.publish()?;
        Ok(transcript)
    }

    pub(super) fn prepare(
        root: &Path,
        target: &Target,
        cwd: &Path,
        db: Option<&Db>,
    ) -> Result<Self> {
        let dir = root.join("exui");
        std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
        anyhow::ensure!(
            dir.symlink_metadata()?.is_dir(),
            "Invalid history directory"
        );
        crate::paths::set_mode(&dir, 0o700)?;
        let session_id = target.session_id();
        let destination = transcript_path(&dir, session_id)?;
        let mut recovery = None;
        let mut recovery_notice = None;
        let (path, staged, last_uuid) = match target {
            Target::Resume { .. } => {
                let (source, staged) = match prepare_resume(&dir, &destination, session_id)? {
                    Some((file, guard)) => {
                        recovery = Some(guard);
                        (file.to_path_buf(), Some((file, destination)))
                    }
                    None => (destination, None),
                };
                let page = transcript::load_page(&source, None, 1)?;
                let last = page
                    .records
                    .last()
                    .and_then(|r| r["uuid"].as_str())
                    .map(str::to_owned);
                if let Some(row) = page.records.last() {
                    anyhow::ensure!(
                        row["sessionId"] == session_id && row["entrypoint"] == "antigravity",
                        "This chat is not a standalone Antigravity conversation"
                    );
                }
                (source, staged, last)
            }
            _ => {
                // The worker may outlive a cancelled startup. The actor publishes
                // only after provider initialization and all fallible setup.
                let mut file = tempfile::NamedTempFile::new_in(&dir)?;
                let last = if let Target::Fork { from, at, .. } = target {
                    let (last, partial) =
                        copy_prefix(&dir, &mut file, session_id, from, at.as_deref(), db)?;
                    if partial {
                        recovery_notice=Some("The original chat ended during a save. This branch contains all complete records. The original file is unchanged.".into());
                    }
                    last
                } else {
                    None
                };
                file.as_file().sync_all()?;
                (
                    file.path().to_owned(),
                    Some((file.into_temp_path(), destination)),
                    last,
                )
            }
        };
        let meta = codex::open(&path)?.metadata()?;
        Ok(Self {
            path,
            session_id: session_id.to_owned(),
            cwd: cwd.display().to_string(),
            last_uuid,
            identity: (meta.dev(), meta.ino()),
            committed: meta.len(),
            staged,
            recovery,
            recovery_notice,
        })
    }

    pub(super) fn publish(&mut self) -> Result<()> {
        if let Some((file, path)) = self.staged.take() {
            if let Some(guard) = self.recovery.take() {
                guard.check(&path)?;
                let backup = format!(".{}.{}.partial", self.session_id, uuid::Uuid::new_v4());
                let full = path.with_file_name(&backup);
                std::fs::hard_link(&path, &full)
                    .context("Cannot preserve the interrupted history file")?;
                guard.check(&full)?;
                guard.check(&path)?;
                file.persist(&path)?;
                self.recovery_notice = Some(format!(
                    "Recovered complete messages after an interrupted save. The original history is preserved as {backup} beside this chat."
                ));
            } else {
                file.persist_noclobber(&path)?;
            }
            self.path = path;
        }
        Ok(())
    }

    pub(super) fn recovering(&self) -> bool {
        self.recovery.is_some()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn check_writable(&mut self) -> Result<()> {
        self.write_batch(&[])
    }

    /// A batch either advances the durable leaf or leaves it unchanged.
    pub fn append_records(&mut self, records: &[Value], prompt: Option<&str>) -> Result<()> {
        let mut parent = self.last_uuid.clone();
        let mut batch = Vec::new();
        for raw in records {
            let mut record = raw.clone();
            let uuid = record["uuid"]
                .as_str()
                .context("Missing transcript record ID")?
                .to_owned();
            record["sessionId"] = json!(self.session_id);
            record["cwd"] = json!(self.cwd);
            record
                .as_object_mut()
                .context("Invalid transcript record")?
                .entry("timestamp")
                .or_insert_with(|| json!(iso_now()));
            record["entrypoint"] = json!("antigravity");
            record["parentUuid"] = json!(parent);
            write_record(&mut batch, &record)?;
            parent = Some(uuid);
        }
        if let (Some(prompt), Some(leaf)) = (prompt, &parent) {
            write_record(
                &mut batch,
                &json!({
                    "type":"last-prompt","sessionId":self.session_id,
                    "leafUuid":leaf,"lastPrompt":prompt.chars().take(240).collect::<String>()
                }),
            )?;
        }
        self.write_batch(&batch)?;
        self.last_uuid = parent;
        Ok(())
    }

    pub fn append_record(&mut self, record: Value) -> Result<()> {
        self.append_records(&[record], None)
    }

    pub fn append_title(&mut self, kind: &str, title: &str) -> Result<()> {
        let record = if kind == "custom-title" {
            json!({"type": "custom-title", "sessionId": self.session_id, "customTitle": title})
        } else {
            json!({"type": "ai-title", "sessionId": self.session_id, "aiTitle": title})
        };
        let mut batch = Vec::new();
        write_record(&mut batch, &record)?;
        self.write_batch(&batch)
    }

    fn write_batch(&mut self, batch: &[u8]) -> Result<()> {
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&self.path)
            .with_context(|| format!("open {}", self.path.display()))?;
        file.try_lock()
            .context("History is already being written")?;
        // A concurrent child launch can inherit a locked descriptor until
        // exec. Explicitly unlock on every path instead of relying on close.
        let result = self.write_locked(&mut file, batch);
        if let Err(e) = file.unlock() {
            tracing::warn!(error=%e,"Unable to release history lock");
        }
        result
    }

    fn write_locked(&mut self, file: &mut std::fs::File, batch: &[u8]) -> Result<()> {
        let meta = file.metadata()?;
        anyhow::ensure!(
            meta.is_file() && self.identity == (meta.dev(), meta.ino()),
            "The history file was replaced"
        );
        let start = meta.len();
        anyhow::ensure!(
            start == self.committed,
            "The history file changed outside this chat"
        );
        if start > 0 {
            let mut end = [0; 1];
            file.read_exact_at(&mut end, start - 1)?;
            anyhow::ensure!(end[0] == b'\n', "History has an incomplete final record");
        }
        if batch.is_empty() {
            return Ok(());
        }
        if let Err(err) = file.write_all(batch).and_then(|()| file.sync_data()) {
            file.set_len(start)
                .and_then(|()| file.sync_data())
                .with_context(|| format!("Failed to undo incomplete history write ({err})"))?;
            return Err(err.into());
        }
        self.committed += batch.len() as u64;
        Ok(())
    }
}

fn transcript_path(dir: &Path, id: &str) -> Result<PathBuf> {
    anyhow::ensure!(
        !id.is_empty()
            && id.len() <= 128
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
        "Invalid chat ID"
    );
    Ok(dir.join(format!("{id}.jsonl")))
}

fn write_record(mut out: impl Write, row: &Value) -> Result<()> {
    serde_json::to_writer(&mut out, row)?;
    out.write_all(b"\n")?;
    Ok(())
}

/// Stream a snapshot into a sibling temporary file. History pagination truncates
/// large blocks, so it must never serve as the data source for a new branch.
fn copy_prefix(
    dir: &Path,
    mut staged: &mut tempfile::NamedTempFile,
    child: &str,
    from: &str,
    at: Option<&str>,
    db: Option<&Db>,
) -> Result<(Option<String>, bool)> {
    let source = transcript_path(dir, from)?;
    let input = codex::open(&source)?;
    input
        .try_lock_shared()
        .context("The parent chat is being saved. Try again.")?;
    let stamp = input.metadata()?;
    // Only lock long enough to pin a completed append boundary. The source
    // may receive new messages while a long prefix is copied.
    input.unlock()?;
    let len = stamp.len();
    let mut partial = false;
    let mut reader = BufReader::new(input.take(len));
    let mut previous_raw: Option<String> = None;
    let mut legacy_items: Option<(String, Vec<Value>)> = None;
    let mut seen = std::collections::HashSet::new();
    write_record(
        &mut staged,
        &json!({"type":"derived-from","sessionId":child,"sessions":[{"id":from}]}),
    )?;
    let mut parent: Option<String> = None;
    let mut found = at.is_none();
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        let Some(mut row) = standalone_row(&line, from)? else {
            partial = true;
            break;
        };
        if row.get("uuid").is_none() {
            continue;
        }
        let prompt = row["type"] == "user"
            && row
                .pointer("/message/content/0/type")
                .and_then(Value::as_str)
                != Some("tool_result");
        transcript::check_standalone_parent(
            row["parentUuid"].as_str(),
            parent.as_deref(),
            previous_raw.as_deref(),
            prompt,
        )?;
        previous_raw = row["uuid"].as_str().map(str::to_owned);
        let legacy = row["agyCallId"].is_null();
        transcript::normalize_standalone_tool(&mut row);
        if legacy
            && row["agyCallId"].is_string()
            && let Some(db) = db
            && let Some(turn) = row["turnId"].as_str()
        {
            if legacy_items.as_ref().is_none_or(|(id, _)| id != turn) {
                let key = format!("team:edits:{from}:{turn}");
                let raw: Option<String> = db.call_blocking(|c| {
                    c.query_row("SELECT value FROM kv WHERE key=?1", [key], |r| r.get(0))
                        .optional()
                })?;
                let items = raw
                    .as_deref()
                    .map(serde_json::from_str)
                    .transpose()?
                    .unwrap_or_default();
                legacy_items = Some((turn.to_owned(), items));
            }
            if let Some((_, items)) = &legacy_items {
                transcript::restore_legacy_edits(&mut row, items);
            }
        }
        let id = row["uuid"]
            .as_str()
            .context("Missing parent record ID")?
            .to_owned();
        anyhow::ensure!(seen.insert(id.clone()), "Duplicate conversation record");
        if at == Some(&id) {
            anyhow::ensure!(
                row["type"] == "user"
                    && row
                        .pointer("/message/content/0/type")
                        .and_then(Value::as_str)
                        != Some("tool_result"),
                "Choose a user message to edit"
            );
            found = true;
            break;
        }
        if let Some(db) = db
            && !row["agyCallId"].is_string()
        {
            snapshot_review(db, from, &mut row)?;
        }
        row["sessionId"] = json!(child);
        row["parentUuid"] = json!(parent);
        write_record(&mut staged, &row)?;
        parent = Some(id);
    }
    anyhow::ensure!(found, "That message is no longer in the parent chat");
    let current = source.symlink_metadata()?;
    anyhow::ensure!(
        current.is_file()
            && (stamp.dev(), stamp.ino()) == (current.dev(), current.ino())
            && current.len() >= len,
        "The original conversation changed during the fork"
    );
    Ok((parent, partial))
}

/// Copy only the reviewed answer the parent displayed, never its editable
/// report, ratings, permission decisions or executable Rewind checkpoints.
fn snapshot_review(db: &Db, session: &str, record: &mut Value) -> Result<()> {
    if record["type"] != "assistant" {
        return Ok(());
    }
    let (Some(turn), Some(id)) = (record["turnId"].as_str(), record["uuid"].as_str()) else {
        return Ok(());
    };
    let key = format!("team:run:{session}:{turn}");
    let raw: Option<String> = db.call_blocking(|c| {
        c.query_row("SELECT value FROM kv WHERE key=?1", [key], |r| r.get(0))
            .optional()
    })?;
    if let Some(raw) = raw
        && let Ok(run) = serde_json::from_str::<crate::team::TeamRun>(&raw)
        && run.turn_id.as_deref() == Some(turn)
        && run.message_id.as_deref() == Some(id)
        && !run.answer.trim().is_empty()
        && let Some(block) = record
            .pointer_mut("/message/content")
            .and_then(Value::as_array_mut)
            .and_then(|a| {
                a.iter_mut().find(|b| {
                    b["type"] == "text" && b["text"].as_str().is_some_and(|s| !s.trim().is_empty())
                })
            })
    {
        block["text"] = Value::String(run.answer);
    }
    Ok(())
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
        let mut t = AgyTranscript::open(
            dir.path(),
            &Target::New {
                session_id: id.clone(),
            },
            &cwd,
        )
        .unwrap();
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
        t.append_records(&[], Some("Inspect main.rs")).unwrap();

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

    #[tokio::test]
    async fn saved_standalone_multi_file_edits_survive_split_pages_and_forks() {
        use crate::claude::agy::translate::ExtractedEdit;
        use crate::history::export::{ExportInfo, to_markdown};
        use crate::team;
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_memory("CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);")
            .unwrap();
        let session = uuid::Uuid::new_v4().to_string();
        let mut t = AgyTranscript::open(
            dir.path(),
            &Target::New {
                session_id: session.clone(),
            },
            dir.path(),
        )
        .unwrap();
        let mut expected = Vec::new();
        for n in 1..=2 {
            let turn = format!("u{n}");
            let first = format!("first{n}.txt");
            let second = format!("second{n}.txt");
            expected.push(first.clone());
            expected.push(second.clone());
            let edit = |path: &str| ExtractedEdit {
                path: path.into(),
                rel_path: Some(path.into()),
                kind: "add",
                old_text: None,
                new_text: Some("exact".into()),
                patch: "@@ -0,0 +1 @@\n+exact\n".into(),
                added: 1,
                removed: 0,
            };
            let items = [
                edit(&first).as_file_change_item("call_1"),
                edit(&second).as_file_change_item("call_1-1"),
            ];
            db.kv_set(
                &format!("team:edits:{session}:{turn}"),
                &json!(items).to_string(),
            )
            .await
            .unwrap();
            let input = if n == 1 {
                json!({"type":"tool_use","id":"call_1","name":"Write","input":{"file_path":first,"content":"exact"}})
            } else {
                json!({"type":"tool_use","id":"call_1","name":"unknown","input":{}})
            };
            t.append_records(&[
                json!({"uuid":turn,"turnId":turn,"type":"user","message":{"content":"edit both"}}),
                json!({"uuid":"call_1","turnId":turn,"type":"assistant","message":{"id":"call_1","content":[input]}}),
                json!({"uuid":"call_1-result","turnId":turn,"type":"user","message":{"id":"call_1-result","content":[{"type":"tool_result","tool_use_id":"call_1","content":"success","is_error":false}]}}),
                json!({"uuid":format!("a{n}"),"turnId":turn,"type":"assistant","message":{"content":[{"type":"text","text":"done"}]}}),
            ],Some("edit both")).unwrap();
        }
        let bytes = std::fs::read(t.path()).unwrap();
        let verify = |records: &[Value], turns: usize| {
            assert_eq!(records.len(), 4 * turns);
            let mut ids = std::collections::HashSet::new();
            for (i, turn) in records.chunks_exact(4).enumerate() {
                let uses = turn[1]["message"]["content"].as_array().unwrap();
                let results = turn[2]["message"]["content"].as_array().unwrap();
                assert_eq!(uses.len(), 2);
                assert_eq!(results.len(), 2);
                assert_eq!(results[0]["content"], "success");
                for j in 0..2 {
                    assert_eq!(uses[j]["input"]["file_path"], expected[2 * i + j]);
                    assert_eq!(uses[j]["input"]["content"], "exact");
                    assert_eq!(uses[j]["id"], results[j]["tool_use_id"]);
                    assert!(ids.insert(uses[j]["id"].as_str().unwrap()));
                }
            }
            let md = to_markdown(
                &ExportInfo {
                    title: "Test",
                    session_id: &session,
                    cwd: None,
                    created_at: None,
                    model: None,
                },
                records,
            );
            for (n, path) in expected.iter().enumerate() {
                assert_eq!(md.matches(path).count(), usize::from(n < 2 * turns));
            }
        };
        let mut cursor = None;
        let mut rebuilt = Vec::new();
        loop {
            let mut page = transcript::load_page(t.path(), cursor.as_deref(), 1).unwrap();
            team::decorate(&db, &session, &mut page.records)
                .await
                .unwrap();
            team::decorate(&db, &session, &mut page.records)
                .await
                .unwrap();
            assert_eq!(page.records.len(), 1);
            rebuilt.push(page.records.pop().unwrap());
            cursor = page.cursor;
            if !page.has_more {
                break;
            }
        }
        rebuilt.reverse();
        verify(&rebuilt, 2);
        for (turns, at) in [(1, Some("u2".into())), (2, None)] {
            let id = uuid::Uuid::new_v4().to_string();
            let target = Target::Fork {
                from: session.clone(),
                session_id: id.clone(),
                at,
            };
            let mut child =
                AgyTranscript::prepare(dir.path(), &target, dir.path(), Some(&db)).unwrap();
            child.publish().unwrap();
            let page = transcript::load_page(child.path(), None, 50).unwrap();
            verify(&page.records, turns);
            assert!(
                db.kv_get(&format!("team:edits:{id}:u1"))
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        assert_eq!(std::fs::read(t.path()).unwrap(), bytes);
    }

    #[test]
    fn restored_chain_and_fork_use_exact_ancestors() {
        use crate::claude::agy::translate::{tool_result_frame, tool_use_frame};
        use std::collections::HashSet;
        let d = tempfile::tempdir().unwrap();
        let open = |target| AgyTranscript::open(d.path(), &target, d.path());
        let id = uuid::Uuid::new_v4().to_string();
        let image = "A".repeat(100_000);
        let mut first = open(Target::New {
            session_id: id.clone(),
        })
        .unwrap();
        let path = first.path().to_owned();
        for n in 1..=2 {
            if n > 1 {
                first = open(Target::Resume {
                    session_id: id.clone(),
                })
                .unwrap();
            }
            let turn = format!("u{n}");
            first.append_records(&[
                json!({"uuid":turn,"turnId":turn,"type":"user","message":{"content":[{"type":"text","text":format!("ask {n}")},{"type":"image","source":{"data":image}}]}}),
                tool_use_frame("call_1", &turn, "test","Read",json!({})),
                tool_result_frame("call_1",&turn, "done",false),
                json!({"uuid":format!("a{n}"),"type":"assistant","message":{"content":[{"type":"text","text":format!("reply {n}")}]}})
            ],Some("ask")).unwrap();
        }
        let bytes = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(bytes.lines().nth(5).unwrap()).unwrap()["parentUuid"],
            "a1"
        );
        let page = transcript::load_page(&path, None, 50).unwrap();
        assert_eq!(page.total, 8);
        assert_eq!(
            page.records
                .iter()
                .map(|r| r["uuid"].as_str().unwrap())
                .collect::<HashSet<_>>()
                .len(),
            8
        );
        // Original files have a detached second turn and unscoped tool IDs.
        let mut old = String::new();
        for line in bytes.lines() {
            let mut r: Value = serde_json::from_str(line).unwrap();
            if r["uuid"] == "u2" {
                r["parentUuid"] = Value::Null;
            }
            if let Some(raw) = r.as_object_mut().unwrap().remove("agyCallId") {
                let result = r["type"] == "user";
                r["uuid"] = if result {
                    json!("call_1-result")
                } else {
                    raw.clone()
                };
                r["message"]["id"] = r["uuid"].clone();
                r["message"]["content"][0][if result { "tool_use_id" } else { "id" }] = raw;
            }
            old.push_str(&format!("{r}\n"));
        }
        std::fs::write(&path, &old).unwrap();
        let restored = transcript::load_page(&path, None, 4).unwrap();
        assert_eq!(restored.records, page.records[4..]);
        assert_eq!(
            transcript::load_page(&path, restored.cursor.as_deref(), 4)
                .unwrap()
                .records,
            page.records[..4]
        );
        for (name, at, count) in [
            ("whole", None, 8),
            ("prefix", Some("u2"), 4),
            ("first", Some("u1"), 0),
        ] {
            let mut child = open(Target::Fork {
                from: id.clone(),
                session_id: name.into(),
                at: at.map(str::to_owned),
            })
            .unwrap();
            child
                .append_record(json!({"uuid":"new","type":"user","message":{"content":"branched"}}))
                .unwrap();
            let records = transcript::load_page(child.path(), None, 50)
                .unwrap()
                .records;
            assert_eq!(records.len(), count + 1);
            assert!(records.iter().all(|r| r["sessionId"] == name));
            if count > 0 {
                assert_eq!(records[count]["parentUuid"], records[count - 1]["uuid"]);
                let full = transcript::load_record(child.path(), "u1")
                    .unwrap()
                    .unwrap();
                assert_eq!(full["message"]["content"][1]["source"]["data"], image);
            } else {
                assert!(records[0]["parentUuid"].is_null());
            }
        }
        for bad in ["missing", "a2"] {
            assert!(
                open(Target::Fork {
                    from: id.clone(),
                    session_id: "bad".into(),
                    at: Some(bad.into())
                })
                .is_err()
            );
            assert!(!d.path().join("exui/bad.jsonl").exists());
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), old);
    }

    #[test]
    fn interrupted_tails_recover_only_on_publish_and_preserve_the_original() {
        for (suffix, keep) in [(b"{\"type\":\"last-prompt\",\"lastPrompt\":\"cut off".as_slice(),false),
          (b"{\"type\":\"assistant\",\"message\":{\"content\":\"\xf0\x9f".as_slice(),false),
          (br#"{"type":"assistant","sessionId":"thread","entrypoint":"antigravity","uuid":"a1","parentUuid":"u1","message":{"content":"intact"}}"#.as_slice(),true)] {
            let tmp=tempfile::tempdir().unwrap();
            let dir=tmp.path();
            let mut t=AgyTranscript::open(dir,&Target::New{session_id:"thread".into()},dir).unwrap();
            t.append_record(json!({"type":"user","uuid":"u1","message":{"content":"original"}})).unwrap();
            let path=t.path().to_owned();
            let resume=Target::Resume{session_id:"thread".into()};
            let fork=Target::Fork{from:"thread".into(),session_id:"copy".into(),at:None};
            let mut f=OpenOptions::new().append(true).open(&path).unwrap();
            f.write_all(suffix).unwrap();
            let bytes=std::fs::read(&path).unwrap();
            f.try_lock().unwrap();
            assert!(AgyTranscript::prepare(dir,&resume,dir,None).is_err());
            assert!(AgyTranscript::prepare(dir,&fork,dir,None).is_err());
            f.unlock().unwrap();
            let copy=AgyTranscript::open(dir,&fork,dir).unwrap();
            assert_eq!(transcript::load_page(copy.path(),None,20).unwrap().total,1+usize::from(keep));
            assert_eq!(std::fs::read(&path).unwrap(),bytes);
            let staged=AgyTranscript::prepare(dir,&resume,dir,None).unwrap();
            assert_ne!(staged.path(),path);
            assert_eq!(std::fs::read(&path).unwrap(),bytes);
            drop(staged);
            assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(),2);
            let mut recovered=AgyTranscript::open(dir,&resume,dir).unwrap();
            recovered.append_record(json!({"type":"user","uuid":"u2","message":{"content":"new"}})).unwrap();
            let page=transcript::load_page(&path,None,20).unwrap();
            assert_eq!(page.total,2+usize::from(keep));
            assert_eq!(page.records.last().unwrap()["parentUuid"],if keep{"a1"}else{"u1"});
            let backups:Vec<_>=std::fs::read_dir(path.parent().unwrap()).unwrap().map(|e|e.unwrap().path()).filter(|p|p.extension().is_some_and(|e| e=="partial")).collect();
            assert_eq!(backups.len(),1);
            assert_eq!(std::fs::read(&backups[0]).unwrap(),bytes);
            let mut again=AgyTranscript::open(dir,&resume,dir).unwrap();
            again.check_writable().unwrap();
        }
    }

    #[test]
    fn recovery_refuses_damaged_or_swapped_history() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut t = AgyTranscript::open(
            dir,
            &Target::New {
                session_id: "a".into(),
            },
            dir,
        )
        .unwrap();
        t.append_record(json!({"type":"user","uuid":"u1"})).unwrap();
        let path = t.path().to_owned();
        let original = std::fs::read(&path).unwrap();
        let resume = Target::Resume {
            session_id: "a".into(),
        };
        for suffix in [
            "broken",
            r#"{"type":!}"#,
            r#"{"type":"user","uuid":"u2","sessionId":"b","entrypoint":"antigravity"}"#,
            r#"{"type":"assistant","uuid":"u2","sessionId":"a","entrypoint":"antigravity","parentUuid":"foreign"}"#,
        ] {
            let bytes = [&original[..], suffix.as_bytes()].concat();
            std::fs::write(&path, &bytes).unwrap();
            assert!(AgyTranscript::open(dir, &resume, dir).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
        std::fs::write(&path, [&original[..], br#"{"type":"assistant"#].concat()).unwrap();
        let mut pending = AgyTranscript::prepare(dir, &resume, dir, None).unwrap();
        std::fs::rename(&path, dir.join("moved")).unwrap();
        std::fs::write(&path, &original).unwrap();
        assert!(pending.publish().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn append_failure_does_not_move_the_leaf_or_create_a_replacement_file() {
        let d = tempfile::tempdir().unwrap();
        let mut t = AgyTranscript::open(
            d.path(),
            &Target::New {
                session_id: "thread".into(),
            },
            d.path(),
        )
        .unwrap();
        let file = t.path().to_owned();
        let temp = d.path().join("temporary");
        t.append_record(json!({"type":"user","uuid":"ok"})).unwrap();
        std::fs::rename(&file, &temp).unwrap();
        assert!(
            t.append_record(json!({"type":"assistant","uuid":"missing"}))
                .is_err()
        );
        assert!(!file.exists());
        std::fs::rename(&temp, &file).unwrap();
        t.append_record(json!({"type":"user","uuid":"next"}))
            .unwrap();
        let raw = std::fs::read_to_string(file).unwrap();
        let last: Value = serde_json::from_str(raw.lines().last().unwrap()).unwrap();
        assert_eq!(last["parentUuid"], "ok");
    }

    #[test]
    fn staging_and_identity_checks_keep_the_original_history_intact() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let new = Target::New {
            session_id: "a".into(),
        };
        let mut t = AgyTranscript::open(dir, &new, dir).unwrap();
        t.append_record(json!({"type":"user","uuid":"u1"})).unwrap();
        t.append_title("custom-title", "Test").unwrap();
        let bytes = std::fs::read(t.path()).unwrap();
        let fork = Target::Fork {
            session_id: "b".into(),
            from: "a".into(),
            at: None,
        };
        let staged = AgyTranscript::prepare(dir, &fork, dir, None).unwrap();
        let path = staged.path().to_owned();
        assert!(path.exists());
        assert!(!dir.join("exui/b.jsonl").exists());
        drop(staged);
        assert!(!path.exists());
        for (session, parent, uuid) in [
            ("b", None, "u2"),
            ("a", Some("missing"), "u2"),
            ("a", None, "u1"),
        ] {
            let entry = json!({"type":"user","sessionId":session,"entrypoint":"antigravity","parentUuid":parent,"uuid":uuid});
            let mut file = OpenOptions::new().append(true).open(t.path()).unwrap();
            write_record(&mut file, &entry).unwrap();
            assert!(transcript::load_page(t.path(), None, 10).is_err());
            assert!(AgyTranscript::open(dir, &fork, dir).is_err());
            assert!(
                AgyTranscript::open(
                    dir,
                    &Target::Resume {
                        session_id: "a".into()
                    },
                    dir
                )
                .is_err()
            );
            std::fs::write(t.path(), &bytes).unwrap();
        }
        std::fs::write(t.path(), []).unwrap();
        assert!(t.append_record(json!({"type":"user","uuid":"u2"})).is_err());
        assert_eq!(std::fs::metadata(t.path()).unwrap().len(), 0);
    }
}
