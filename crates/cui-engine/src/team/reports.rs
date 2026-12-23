//! Join a review only to its exact native turn and answer. Never edit Codex rollouts.
use super::{AgentState, TeamPhase, TeamRun};
use crate::store::{Db, OptionalExtension};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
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
pub(crate) async fn begin_workspace(db: &Db, session: &str) -> Result<()> {
    let key = format!("team:inflight:{session}");
    db.call(move |c|{
        c.execute("INSERT INTO kv(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[key,crate::store::now_ms().to_string()])?;
        Ok(())
    }).await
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

pub(crate) async fn save(db: &Db, session: &str, run: &TeamRun) -> Result<TeamRun> {
    let mut final_run = run.clone();
    let session = session.to_owned();
    db.call(move|c|{
        let tx=c.transaction()?;
        tx.execute("DELETE FROM kv WHERE key=?1",[format!("team:inflight:{session}")])?;
        let insert="INSERT INTO kv(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value";
        let encode=|e|rusqlite::Error::ToSqlConversionFailure(Box::new(e));
        if let Some(turn)=&final_run.turn_id{
            let key=format!("team:run:{session}:{turn}");
            // A second client can open the saved checkpoint and rate an
            // assignment while the lead is still synthesizing its answer.
            let prior:Option<String>=tx.query_row("SELECT value FROM kv WHERE key=?1",[&key],|r|r.get(0)).optional()?;
            if let Some(raw)=prior &&
                let Ok(checkpoint)=serde_json::from_str::<TeamRun>(&raw) &&
                checkpoint.message_id==final_run.message_id && checkpoint.revision>final_run.revision{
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
    let mut keys = HashMap::new();
    for (i, r) in records.iter().enumerate() {
        if r["type"] == "user"
            && r["turnId"] == r["uuid"]
            && let Some(turn) = r["turnId"].as_str()
        {
            edits.push((i, turn.to_owned(), format!("team:edits:{session}:{turn}")));
        }
        if r["type"] == "assistant"
            && r["message"]["content"][0]["type"] == "text"
            && let (Some(turn), Some(id)) = (r["turnId"].as_str(), r["uuid"].as_str())
        {
            keys.entry(format!("{prefix}{turn}"))
                .or_insert_with(HashMap::new)
                .insert(id.to_owned(), i);
        }
    }
    if keys.is_empty() && edits.is_empty() {
        return Ok(());
    }
    let (reports, edits) = db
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
            Ok((out, changes))
        })
        .await?;
    for (i, report) in reports {
        records[i]["message"]["model"] = Value::String(report.executor.clone());
        records[i]["team"] = serde_json::to_value(report)?;
    }
    for (i, turn, items) in edits.into_iter().rev() {
        let mut rows = Vec::new();
        for item in items {
            if item["type"] != "fileChange" {
                continue;
            }
            let Some(id) = item["id"].as_str() else {
                continue;
            };
            let line = serde_json::json!({"payload":item});
            for (key, result) in [(id.to_owned(), false), (format!("{id}-result"), true)] {
                if let Some(row) =
                    crate::history::codex::render(&line, &key, Some(&turn), None, result)
                {
                    rows.push(row);
                }
            }
        }
        records.splice(i + 1..i + 1, rows);
    }
    Ok(())
}
