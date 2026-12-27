//! Join a review only to its exact native turn and answer. Never edit Codex rollouts.
use super::{AgentState, TeamPhase, TeamRun};
use crate::store::{Db, OptionalExtension};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use ts_rs::TS;

#[derive(Debug, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Performance {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub effort: Option<String>,
    pub model: String,
    pub role: String,
    pub completed: usize,
    pub failed: usize,
    pub assessed: usize,
    pub used: usize,
    pub rated: usize,
    pub helpful: usize,
    #[ts(type = "number")]
    pub average_ms: u64,
}

#[derive(Serialize, Deserialize)]
struct Observation {
    #[serde(default)]
    effort: Option<String>,
    model: String,
    role: String,
    state: AgentState,
    elapsed_ms: u64,
    used: Option<bool>,
    #[serde(default)]
    helpful: Option<bool>,
}

fn observations(run: &TeamRun) -> Vec<Observation> {
    run.agents
        .iter()
        .filter(|a| matches!(a.state, AgentState::Done | AgentState::Failed))
        .map(|a| Observation {
            effort: a.effort.clone(),
            model: a.model.clone(),
            role: a.role.clone(),
            state: a.state,
            elapsed_ms: a.elapsed_ms,
            used: a.used,
            helpful: a.helpful,
        })
        .collect()
}

// No provider text or unsent request goes into the in-flight marker. A
// restart fences the prior handoff even if the native thread has no answer.
async fn begin_workspace(db: &Db, session: &str, run: &mut TeamRun) -> Result<Option<String>> {
    let key = format!("team:inflight:{session}");
    let marker = uuid::Uuid::new_v4().to_string();
    let value = marker.clone();
    let prior = db.call(move |c| {
        let tx=c.transaction()?;
        let prior: Option<String>=tx.query_row("SELECT value FROM kv WHERE key=?1",[&key], |r|r.get(0)).optional()?;
        tx.execute("INSERT INTO kv(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",rusqlite::params![key,value])?;
        tx.commit()?;
        Ok(prior)
    }).await?;
    run.workspace_marker = Some(marker);
    Ok(prior)
}

/// After all provider setup, fence the launch, then verify the original
/// consent and project identity immediately before dispatch. Only a known
/// rejection before writing can roll the marker back.
pub(crate) async fn authorize_workspace(
    providers: &super::Providers,
    db: &Db,
    session: &str,
    run: &mut TeamRun,
    input: &Value,
    pack: Option<&super::memory::Pack>,
    writer: Option<&super::Writer>,
) -> Result<()> {
    let prior = if writer.is_some() {
        begin_workspace(db, session, run).await?
    } else {
        None
    };
    let check = async {
        providers.check_workspace().await?;
        if run.memory.is_some() || !input["projectMemory"].is_null() {
            let pack =
                pack.ok_or_else(|| anyhow::anyhow!("The original sharing approval is missing."))?;
            anyhow::ensure!(
                !pack.ids.is_empty()
                    && run.memory.as_ref() == Some(&pack.ids)
                    && pack.data == input["projectMemory"]
                    && providers.accepts_memory(),
                "Project sharing changed before the workspace could start."
            );
            pack.recheck().await?;
        }
        Ok::<_, anyhow::Error>(())
    }
    .await;
    if check.is_err()
        && let Some(marker) = run.workspace_marker.take()
    {
        let key = format!("team:inflight:{session}");
        db.call(move |c| {
            if let Some(old) = prior {
                c.execute(
                    "UPDATE kv SET value=?3 WHERE key=?1 AND value=?2",
                    rusqlite::params![key, marker, old],
                )?;
            } else {
                c.execute(
                    "DELETE FROM kv WHERE key=?1 AND value=?2",
                    rusqlite::params![key, marker],
                )?;
            }
            Ok(())
        })
        .await?;
    }
    check
}

pub(crate) async fn interrupted(db: &Db, session: &str) -> Result<bool> {
    let key = format!("team:inflight:{session}");
    db.call(move |c| {
        c.query_row("SELECT EXISTS(SELECT 1 FROM kv WHERE key=?1)", [key], |r| {
            r.get(0)
        })
    })
    .await
}

pub(crate) async fn checkpoint_review(db: &Db, session: &str, run: &mut TeamRun) {
    let mut checkpoint = run.clone();
    checkpoint.finish(TeamPhase::Partial);
    checkpoint.warnings.push("The native response was saved before final review. If the process stopped, its actions were not replayed.".into());
    if save(db, session, &checkpoint).await.is_err() {
        run.warnings
            .push("The recovery checkpoint could not be saved.".into());
    }
}

pub(crate) async fn save(db: &Db, session: &str, run: &TeamRun) -> Result<TeamRun> {
    let mut final_run = run.clone();
    let session = session.to_owned();
    db.call(move|c|{
        let tx=c.transaction()?;
        // Only the owner of a launched workspace can settle its marker.
        if final_run.turn_id.is_some() && let Some(marker) = &final_run.workspace_marker {
            tx.execute("DELETE FROM kv WHERE key=?1 AND value=?2",rusqlite::params![format!("team:inflight:{session}"),marker])?;
        }
        let insert="INSERT INTO kv(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value";
        let encode=|e|rusqlite::Error::ToSqlConversionFailure(Box::new(e));
        if let Some(turn)=&final_run.turn_id{
            let key=format!("team:run:{session}:{turn}");
            // A second client can open the saved checkpoint and rate an
            // assignment while the lead is still synthesizing its answer.
            let prior:Option<String>=tx.query_row("SELECT value FROM kv WHERE key=?1",[&key],|r|r.get(0)).optional()?;
            if let Some(raw)=prior &&
                let Ok(checkpoint)=serde_json::from_str::<TeamRun>(&raw) &&
                checkpoint.message_id==final_run.message_id && checkpoint.revision>=final_run.revision{
                if checkpoint.phase==TeamPhase::Complete && final_run.phase==TeamPhase::Partial {
                    return Ok(checkpoint);
                }
                for task in &mut final_run.agents{
                    if let Some(old)=checkpoint.agents.iter().find(|a|a.id==task.id && a.model==task.model && a.digest==task.digest){
                        task.helpful=old.helpful;
                    }
                }
                final_run.revision=checkpoint.revision.saturating_add(1);
            }
            tx.execute(insert,[key,serde_json::to_string(&final_run).map_err(encode)?])?;
        }
        // Failed preflights have no native answer. Only retain anonymous
        // routing outcomes, never unsent requests or raw provider output.
        let stats=observations(&final_run);
        if !stats.is_empty(){
            let id=final_run.turn_id.as_deref().unwrap_or(&final_run.client_uuid);
            tx.execute(insert,[format!("team:metrics:{session}:{id}"),serde_json::to_string(&stats).map_err(encode)?])?;
            tx.execute("DELETE FROM kv WHERE rowid IN (SELECT rowid FROM kv WHERE key GLOB 'team:metrics:*' ORDER BY rowid DESC LIMIT -1 OFFSET 100)",[])?;
        }
        tx.commit()?;
        Ok(final_run)
    }).await
}

#[derive(Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export)]
pub struct TeamRating {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub task_id: Option<String>,
    pub turn_id: String,
    pub message_id: String,
    pub model: String,
    pub helpful: Option<bool>,
}

/// Update one existing assignment. A late rating never revives an expired
/// observation or pushes it ahead of newer work.
pub async fn rate(db: &Db, session: &str, rating: TeamRating) -> Result<Option<TeamRun>> {
    if uuid::Uuid::parse_str(session).is_err()
        || super::Transport::for_model(&rating.model).is_none()
        || rating.turn_id.is_empty()
        || rating.turn_id.len() > 160
        || rating.message_id.len() > 160
    {
        return Ok(None);
    }
    let key = format!("team:run:{session}:{}", rating.turn_id);
    let metrics = format!("team:metrics:{session}:{}", rating.turn_id);
    db.call(move |c| {
        let tx = c.transaction()?;
        let Some(raw) = tx
            .query_row("SELECT value FROM kv WHERE key=?1", [&key], |r| {
                r.get::<_, String>(0)
            })
            .optional()?
        else {
            return Ok(None);
        };
        let Ok(mut run) = serde_json::from_str::<TeamRun>(&raw) else {
            return Ok(None);
        };
        if run.turn_id.as_ref() != Some(&rating.turn_id)
            || run.message_id.as_ref() != Some(&rating.message_id)
        {
            return Ok(None);
        }
        if rating.task_id.is_none()
            && run
                .agents
                .iter()
                .filter(|a| a.model == rating.model && a.state == AgentState::Done)
                .count()
                != 1
        {
            return Ok(None);
        }
        let Some(agent) = run.agents.iter_mut().find(|a| {
            a.model == rating.model
                && a.state == AgentState::Done
                && (rating.task_id.is_none() || rating.task_id == a.id)
        }) else {
            return Ok(None);
        };
        if agent.helpful == rating.helpful {
            return Ok(Some(run));
        }
        agent.helpful = rating.helpful;
        run.revision = run.revision.saturating_add(1);
        let encode = |e| rusqlite::Error::ToSqlConversionFailure(Box::new(e));
        let record = serde_json::to_string(&run).map_err(encode)?;
        let stats = serde_json::to_string(&observations(&run)).map_err(encode)?;
        tx.execute("UPDATE kv SET value=?1 WHERE key=?2", [record, key])?;
        tx.execute("UPDATE kv SET value=?1 WHERE key=?2", [stats, metrics])?;
        tx.commit()?;
        Ok(Some(run))
    })
    .await
}

impl TeamRun {
    /// Only the latest eligible team result may become advisor context. The
    /// private workspace ledger is deliberately unavailable to this path.
    pub(crate) fn brief(&self) -> Option<Value> {
        if self.options.direct_chat == Some(true)
            || self.options.workspace_only == Some(true)
            || self.memory.as_ref().is_some_and(|ids| !ids.is_empty())
            || self.options.share_changes == Some(true)
            || self.bypass.is_some()
            || self.phase != TeamPhase::Complete
            || self.handoff.trim().is_empty()
            || ![&self.prompt, &self.plan, &self.handoff]
                .iter()
                .all(|s| super::memory::safe_text(s))
        {
            return None;
        }
        Some(
            serde_json::json!({"request":self.prompt,"lead":self.options.lead.model(),"plan":self.plan,"answer":self.handoff}),
        )
    }

    pub(crate) fn capture_brief(&mut self, workspace_answer: &str) {
        self.handoff.clear();
        let answer = if self.answer.is_empty() {
            workspace_answer
        } else {
            &self.answer
        };
        if super::memory::safe_text(answer) && super::memory::safe_text(workspace_answer) {
            self.handoff = super::clipped(answer, 8000);
            if self.brief().is_none() {
                self.handoff.clear();
            }
        }
    }
}

pub(crate) async fn previous(
    db: &Db,
    session: &str,
    path: Option<&str>,
) -> Result<(bool, Option<TeamRun>)> {
    if uuid::Uuid::parse_str(session).is_err() {
        return Ok((false, None));
    }
    if interrupted(db, session).await? {
        return Ok((true, None));
    }
    let prefix = format!("team:run:{session}:*");
    let rows = db
        .call(move |c| {
            let mut stmt =
                c.prepare("SELECT value FROM kv WHERE key GLOB ?1 ORDER BY rowid DESC LIMIT 12")?;
            stmt.query_map([prefix], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()
        })
        .await?;
    if rows.is_empty() {
        return Ok((false, None));
    }
    let Some(path) = path.map(std::path::PathBuf::from) else {
        return Ok((true, None));
    };
    // The native transcript incorporates rollbacks. A saved report alone is
    // never enough evidence that its conversation still contains that answer.
    let previous = tokio::task::spawn_blocking(move || {
        for s in rows {
            let run: TeamRun = serde_json::from_str(&s).ok()?;
            let id = run.message_id.as_deref()?;
            // A rolled-back turn is gone. An extant but ineligible turn is
            // a boundary, never a reason to resurrect an older brief.
            let record = if run.options.direct_chat == Some(true) {
                // A native turn after this exchange ends direct continuity.
                // Do not resurrect an older context after a provider switch.
                crate::history::transcript::load_page(&path, None, 1)
                    .ok()?
                    .records
                    .pop()
            } else {
                crate::history::transcript::load_record(&path, id).ok()?
            };
            let Some(item) = record else {
                // Older standalone records could name an assistant answer even
                // when the provider only persisted the user prompt.
                if let Some(turn) = run.turn_id.as_deref()
                    && crate::history::transcript::load_record(&path, turn)
                        .ok()?
                        .is_some()
                {
                    return None;
                }
                continue;
            };
            return (item["type"] == "assistant"
                && item["uuid"] == id
                && item["turnId"] == run.turn_id.as_deref()?
                && run.phase == TeamPhase::Complete
                && !run.handoff.is_empty())
            .then_some(run);
        }
        None
    })
    .await?;
    Ok((true, previous))
}

/// Only return aggregate completion, timing and lead assessments across recent teams.
/// Reports themselves are kept in the originating conversation.
pub async fn performance(db: &Db) -> Result<Vec<Performance>> {
    db.call(|c| {
        let mut stmt = c.prepare(
            "SELECT value FROM kv WHERE key GLOB 'team:metrics:*' ORDER BY rowid DESC LIMIT 100",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut metrics = BTreeMap::<(String, String, Option<String>), Performance>::new();
        for row in rows {
            let Ok(agents) = serde_json::from_str::<Vec<Observation>>(&row?) else {
                continue;
            };
            for a in agents {
                if !matches!(a.state, AgentState::Done | AgentState::Failed) {
                    continue;
                }
                let m = metrics
                    .entry((a.model.clone(), a.role.clone(), a.effort.clone()))
                    .or_insert_with(|| Performance {
                        effort: a.effort,
                        model: a.model,
                        role: a.role,
                        ..Default::default()
                    });
                if a.state == AgentState::Failed {
                    m.failed += 1;
                    continue;
                }
                m.completed += 1;
                m.average_ms = m.average_ms.saturating_add(a.elapsed_ms);
                if let Some(used) = a.used {
                    m.assessed += 1;
                    m.used += usize::from(used);
                }
                if let Some(helpful) = a.helpful {
                    m.rated += 1;
                    m.helpful += usize::from(helpful);
                }
            }
        }
        let mut results: Vec<_> = metrics.into_values().collect();
        for m in &mut results {
            m.average_ms /= m.completed.max(1) as u64;
        }
        Ok(results)
    })
    .await
}

pub async fn decorate(db: &Db, session: &str, records: &mut Vec<Value>) -> Result<()> {
    if records.is_empty() || uuid::Uuid::parse_str(session).is_err() {
        return Ok(());
    }
    let prefix = format!("team:run:{session}:");
    let mut edits = Vec::new();
    let mut standalone = HashMap::<String, Vec<usize>>::new();
    let mut plans = Vec::new();
    let mut keys = HashMap::new();
    for (i, r) in records.iter().enumerate() {
        if r["type"] == "assistant"
            && r.pointer("/message/content/0/name")
                .is_some_and(|n| n == "ExitPlanMode")
            && let (Some(turn), Some(tool)) = (r["turnId"].as_str(), r["uuid"].as_str())
        {
            plans.push((i, format!("plan:decision:{session}:{turn}:{tool}")));
        }
        if r["entrypoint"] == "antigravity"
            && r["agyCallId"].is_string()
            && let Some(turn) = r["turnId"].as_str()
        {
            standalone
                .entry(format!("team:edits:{session}:{turn}"))
                .or_default()
                .push(i);
        }
        // A standalone file contains its own tool frames, which may be on
        // another page. Never inject a second pair at the prompt boundary.
        if r["type"] == "user"
            && r["entrypoint"] != "antigravity"
            && r["turnId"] == r["uuid"]
            && let Some(turn) = r["turnId"].as_str()
        {
            edits.push((i, turn.to_owned(), format!("team:edits:{session}:{turn}")));
        }
        if r["type"] == "assistant"
            && r["message"]["content"].as_array().is_some_and(|blocks| {
                blocks.iter().any(|b| {
                    b["type"] == "text" && b["text"].as_str().is_some_and(|t| !t.trim().is_empty())
                })
            })
            && let (Some(turn), Some(id)) = (r["turnId"].as_str(), r["uuid"].as_str())
        {
            keys.entry(format!("{prefix}{turn}"))
                .or_insert_with(HashMap::new)
                .insert(id.to_owned(), i);
        }
    }
    if keys.is_empty() && edits.is_empty() && plans.is_empty() && standalone.is_empty() {
        return Ok(());
    }
    let (reports, edits, outcomes, legacy) = db
        .call(move |c| {
            let mut out = Vec::new();
            let mut stmt = c.prepare_cached("SELECT value FROM kv WHERE key = ?1")?;
            for (key, messages) in keys {
                let Some(raw) = stmt
                    .query_row([key], |row| row.get::<_, String>(0))
                    .optional()?
                else {
                    continue;
                };
                if let Ok(run) = serde_json::from_str::<TeamRun>(&raw)
                    && let Some(i) = run.message_id.as_ref().and_then(|id| messages.get(id))
                {
                    out.push((*i, run));
                }
            }
            let mut changes = Vec::new();
            for (i, turn, key) in edits {
                if let Some(raw) = stmt
                    .query_row([key], |r| r.get::<_, String>(0))
                    .optional()?
                    && let Ok(items) = serde_json::from_str::<Vec<Value>>(&raw)
                {
                    changes.push((i, turn, items));
                }
            }
            let mut legacy = Vec::new();
            for (key, indices) in standalone {
                if let Some(raw) = stmt
                    .query_row([key], |r| r.get::<_, String>(0))
                    .optional()?
                    && let Ok(items) = serde_json::from_str::<Vec<Value>>(&raw)
                {
                    legacy.push((indices, items));
                }
            }
            let mut outcomes = Vec::new();
            for (i, key) in plans {
                if let Some(verdict) = stmt
                    .query_row([key], |r| r.get::<_, String>(0))
                    .optional()?
                    && matches!(verdict.as_str(), "approved" | "rejected")
                {
                    outcomes.push((i, verdict));
                }
            }
            Ok((out, changes, outcomes, legacy))
        })
        .await?;
    for (indices, items) in legacy {
        for i in indices {
            crate::history::transcript::restore_legacy_edits(&mut records[i], &items);
        }
    }
    for (i, verdict) in outcomes {
        records[i]["planOutcome"] = Value::String(verdict);
    }
    for (i, report) in reports {
        records[i]["message"]["model"] = Value::String(report.executor.clone());
        records[i]["team"] = serde_json::to_value(report)?;
    }
    // Standalone transcripts already contain the original tool pair. Only
    // synthesize missing change records for rollouts without those frames.
    let mut present: HashSet<String> = records
        .iter()
        .filter_map(|r| r["uuid"].as_str().map(str::to_owned))
        .collect();
    for (i, turn, items) in edits.into_iter().rev() {
        let mut rows = Vec::new();
        for item in items {
            if item["type"] != "fileChange" {
                continue;
            }
            let Some(id) = item["id"].as_str() else {
                continue;
            };
            // Existing standalone files used short, turn-local IDs. The history
            // reader normalizes those too, while old saved edit rows retain them.
            let scoped = crate::claude::agy::translate::tool_id(&turn, id);
            let id = if present.contains(&scoped) || present.contains(&format!("{scoped}-result")) {
                scoped.as_str()
            } else {
                id
            };
            let line = serde_json::json!({"payload":item});
            for (key, result) in [(id.to_owned(), false), (format!("{id}-result"), true)] {
                if !present.contains(&key)
                    && let Some(row) =
                        crate::history::codex::render(&line, &key, Some(&turn), None, result)
                {
                    present.insert(key);
                    rows.push(row);
                }
            }
        }
        records.splice(i + 1..i + 1, rows);
    }
    Ok(())
}

#[tokio::test]
async fn interruption_ownership_checkpoints_and_standalone_history() {
    use crate::claude::agy::translate::{ExtractedEdit, tool_result_frame, tool_use_frame};
    use crate::history::export::{ExportInfo, to_markdown};
    use serde_json::json;
    let db =
        Db::open_memory("CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);").unwrap();
    let session = uuid::Uuid::new_v4().to_string();
    let info = ExportInfo {
        title: "Test",
        session_id: &session,
        cwd: None,
        created_at: None,
        model: None,
    };
    let mut run = TeamRun::new(Default::default(), "testExecutor".into(), "synthetic");
    let mut owner = run.clone();
    begin_workspace(&db, &session, &mut owner).await.unwrap();
    assert!(interrupted(&db, &session).await.unwrap());
    run.finish(TeamPhase::Failed);
    save(&db, &session, &run).await.unwrap();
    assert!(interrupted(&db, &session).await.unwrap());
    owner.turn_id = Some("other-turn".into());
    begin_workspace(&db, &session, &mut run).await.unwrap();
    save(&db, &session, &owner).await.unwrap();
    assert!(
        interrupted(&db, &session).await.unwrap(),
        "a delayed save must not clear a newer marker"
    );
    run.turn_id = Some("turn".into());
    run.message_id = Some("answer".into());
    run.finish(TeamPhase::Partial);
    let first = save(&db, &session, &run).await.unwrap();
    run.answer = "final reviewed response".into();
    run.finish(TeamPhase::Complete);
    let done = save(&db, &session, &run).await.unwrap();
    assert!(!interrupted(&db, &session).await.unwrap());
    assert!(done.revision > first.revision);
    let late = save(&db, &session, &first).await.unwrap();
    assert_eq!(late.phase, TeamPhase::Complete);
    for thought in [false, true] {
        let mut content = vec![json!({"type":"text","text":"workspace response"})];
        if thought {
            content.insert(
                0,
                json!({"type":"thinking","thinking":"synthetic thinking block"}),
            );
        }
        let mut records = vec![
            json!({"type":"assistant","uuid":"answer","turnId":"turn","message":{"role":"assistant","content":content}}),
        ];
        decorate(&db, &session, &mut records).await.unwrap();
        assert!(to_markdown(&info, &records).contains("final reviewed response"));
        assert!(records[0]["team"].is_object());
    }
    let edit = ExtractedEdit {
        path: "demo.txt".into(),
        rel_path: Some("demo.txt".into()),
        kind: "add",
        old_text: None,
        new_text: Some("hello\n".into()),
        patch: "@@ -0,0 +1 @@\n+hello\n".into(),
        added: 1,
        removed: 0,
    };
    let mut records = vec![
        json!({"type":"user","uuid":"turn","turnId":"turn","message":{"role":"user","content":"create file"}}),
        tool_use_frame(
            "one",
            "turn",
            "testExecutor",
            "Write",
            json!({"file_path":"demo.txt","content":"hello\n"}),
        ),
        tool_result_frame("one", "turn", "success", false),
    ];
    let before = to_markdown(&info, &records).matches("demo.txt").count();
    db.kv_set(
        &format!("team:edits:{session}:turn"),
        &json!([edit.as_file_change_item("one")]).to_string(),
    )
    .await
    .unwrap();
    decorate(&db, &session, &mut records).await.unwrap();
    assert_eq!(
        to_markdown(&info, &records).matches("demo.txt").count(),
        before
    );
    decorate(&db, &session, &mut records).await.unwrap();
    assert_eq!(records.len(), 3);
    let mut page = vec![records[0].clone()];
    page[0]["entrypoint"] = json!("antigravity");
    decorate(&db, &session, &mut page).await.unwrap();
    assert_eq!(page.len(), 1);
}
