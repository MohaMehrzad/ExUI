//! End-to-end checks for native Codex history using disposable rollouts and an in-memory index.
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use super::{Indexer, codex, export, indexer::SessionQuery, transcript};
use crate::store::{Db, INDEX_SCHEMA};
use serde_json::{Value, json};

const THREAD: &str = "019cf147-121c-71b0-b736-20b9c504cb43";
const A: &str = "019cf149-fd76-7e87-af60-447d50718b52";
const B: &str = "019cf152-16aa-734b-a676-f6da144bacfe";

fn setup() -> (tempfile::TempDir, Indexer, PathBuf) {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("sessions");
    let dir = root.join("2026/12/01");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("rollout-2026-12-01T12-00-00-{THREAD}.jsonl"));
    let indexer = Indexer::new(Db::open_memory(INDEX_SCHEMA).unwrap(), root);
    (home, indexer, file)
}
fn line(kind: &str, payload: Value) -> String {
    format!(
        "{}\n",
        json!({"timestamp":"2026-12-01T12:00:01.123Z","type":kind,"payload":payload})
    )
}
fn meta() -> String {
    line(
        "session_meta",
        json!({"id":THREAD,"cwd":"/tmp/synthetic","source":"cli","cli_version":"0.179.0","history_mode":"paginated","base_instructions":"PRIVATE"}),
    )
}
fn turn(id: &str) -> String {
    line("event_msg", json!({"type":"task_started","turn_id":id}))
        + &line(
            "turn_context",
            json!({"turn_id":id,"cwd":"/tmp/synthetic","model":"test-model", "effort": if id == A { "ultra" } else { "high" }}),
        )
}

fn item(turn: &str, v: Value) -> String {
    line(
        "event_msg",
        json!({"type":"item_completed","turn_id":turn,"thread_id":THREAD,"item":v}),
    )
}

fn user(id: &str, text: &str) -> String {
    item(
        id,
        json!({"type":"UserMessage","id":format!("{id}-item"),"content":[{"type":"text","text":text}]}),
    )
}
fn agent(id: &str, text: &str) -> String {
    item(
        id,
        json!({"type":"AgentMessage","id":format!("{id}-reply"),"content":[{"type":"text","text":text}]}),
    )
}
fn append(file: &Path, s: &str) {
    OpenOptions::new()
        .append(true)
        .open(file)
        .unwrap()
        .write_all(s.as_bytes())
        .unwrap();
}
fn search(text: &str) -> SessionQuery {
    SessionQuery {
        text: Some(text.into()),
        limit: 100,
        ..Default::default()
    }
}

#[tokio::test]
async fn codex_paginated_history_is_searchable_and_safe_to_export() {
    let (home, idx, file) = setup();
    let output = "big tool output ".repeat(transcript::MAX_BLOCK_BYTES / 4);
    let raw = meta()
        + &turn(A)
        + &line(
            "response_item",
            json!({"type":"message","role":"user","content":[{"type":"input_text","text":"PRIVATE"}]}),
        )
        + &user(A, "Find the bug")
        + &item(
            A,
            json!({"type":"CommandExecution","id":"cmd","command":["cargo","test"],"aggregated_output":output,"status":"failed","exit_code":1}),
        )
        + &item(
            A,
            json!({"type":"Reasoning","id":"rsn","summary_text":["Brief summary"],"raw_content":["PRIVATE"]}),
        )
        + &item(
            A,
            json!({"type":"FileChange","id":"fc","status":"completed","changes":{"a.rs":{"type":"add","content":"first"},"b.rs":{"type":"update","unified_diff":"@@ -1 +1 @@\n-old\n+new\n"}}}),
        )
        + &line(
            "compacted",
            json!({"replacement_history":[{"text":"PRIVATE"}]}),
        )
        + &agent(A, "The fault was transient")
        + &line(
            "response_item",
            json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"The fault was transient"}]}),
        )
        + &line(
            "token_usage_record",
            json!({"thread_token_usage":{"total_tokens":13}}),
        )
        + &line(
            "event_msg",
            json!({"type":"token_count","info":{"total_token_usage":{"total_tokens":13}}}),
        );
    fs::write(&file, &raw).unwrap();
    let names = home.path().join("session_index.jsonl");
    fs::write(
        &names,
        format!("{}\n", json!({"id":THREAD,"thread_name":"First title"})),
    )
    .unwrap();
    assert_eq!(idx.scan().await.unwrap().parsed, 1);
    let s = idx.get(THREAD).await.unwrap().unwrap();
    assert!(s.is_codex() && !s.is_archived());
    assert_eq!(s.title, "First title");
    assert_eq!(s.first_prompt.as_deref(), Some("Find the bug"));
    assert_eq!(s.message_count, 2);
    assert_eq!(s.model.as_deref(), Some("test-model"));
    assert_eq!(
        idx.cost_breakdown("model", None).await.unwrap()[0].tokens,
        13
    );
    assert!(idx.list(search("private")).await.unwrap().is_empty());
    assert!(idx.list(search("output")).await.unwrap().is_empty());
    assert_eq!(idx.list(search("transien")).await.unwrap().len(), 1);
    append(
        &names,
        &format!("{}\n", json!({"id":THREAD,"thread_name":"Second title"})),
    );
    idx.scan().await.unwrap();
    assert_eq!(
        idx.get(THREAD).await.unwrap().unwrap().title,
        "Second title"
    );
    let page = transcript::load_page(&file, None, 100).unwrap();
    assert_eq!(page.total, 8);
    assert_eq!(page.records[0]["uuid"], A);
    assert_eq!(page.records[1]["message"]["content"][0]["name"], "Bash");
    assert_eq!(page.records[2]["message"]["content"][0]["is_error"], true);
    assert_eq!(page.records[2]["message"]["content"][0]["truncated"], true);
    assert_eq!(
        page.records[3]["message"]["content"][0]["thinking"],
        "Brief summary"
    );
    assert!(!serde_json::to_string(&page).unwrap().contains("PRIVATE"));
    assert_eq!(
        page.records[4]["message"]["content"][1]["input"]["old_string"],
        "old\n"
    );
    assert_eq!(
        page.records[5]["message"]["content"][1]["tool_use_id"],
        "fc-1"
    );
    assert_eq!(page.records[6]["subtype"], "compact_boundary");
    let full = transcript::load_record(&file, "cmd-result")
        .unwrap()
        .unwrap();
    assert_eq!(full["message"]["content"][0]["content"], output);
    let md = export::to_markdown(
        &export::ExportInfo {
            title: &s.title,
            session_id: THREAD,
            cwd: None,
            model: None,
            created_at: None,
        },
        &page.records,
    );
    assert_eq!(md.matches("The fault was transient").count(), 1);
    assert!(md.contains("## Codex") && md.contains("**Bash**") && md.contains("**Edit**"));
    assert!(!md.contains("PRIVATE") && !md.contains("big tool output"));
    assert_eq!(fs::read_to_string(file).unwrap(), raw);
}

#[tokio::test]
async fn direct_context_on_resume_requires_the_last_visible_exchange() {
    use crate::team::{self, NEON, TeamOptions, TeamPhase, TeamRun, WorkspaceExecutor};
    let (_home, _idx, file) = setup();
    let db = Db::open_memory(&crate::store::APP_MIGRATIONS.join("\n")).unwrap();
    let mut run = TeamRun::new(
        TeamOptions {
            limit: 1,
            workspace_only: Some(true),
            direct_chat: Some(true),
            workspace: Some(WorkspaceExecutor {
                model: NEON.into(),
                effort: None,
            }),
            ..Default::default()
        },
        NEON.into(),
        "First",
    );
    run.turn_id = Some(A.into());
    run.message_id = Some(format!("msg_exui_a_{A}"));
    run.handoff = "Reply".into();
    run.bypass = Some("Direct".into());
    run.finish(TeamPhase::Complete);
    team::save(&db, THREAD, &run).await.unwrap();
    fs::write(
        &file,
        meta()
            + &line(
                "response_item",
                json!({"type":"message","role":"user","id":format!("msg_exui_u_{A}_{NEON}"),
                    "content":[{"type":"input_text","text":"First"}]}),
            )
            + &line(
                "response_item",
                json!({"type":"message","role":"assistant","id":run.message_id,
                    "content":[{"type":"output_text","text":"Reply"}]}),
            ),
    )
    .unwrap();
    assert_eq!(
        team::previous(&db, THREAD, file.to_str()).await.unwrap().1,
        Some(run)
    );
    append(
        &file,
        &(turn(B) + &user(B, "Private") + &agent(B, "Native")),
    );
    assert_eq!(
        team::previous(&db, THREAD, file.to_str()).await.unwrap().1,
        None
    );
}

#[tokio::test]
async fn team_handoff_matches_only_surviving_native_answers() {
    use crate::team::{self, TeamLead, TeamOptions, TeamPhase, TeamRun};
    let (_home, _idx, file) = setup();
    let db = Db::open_memory(&crate::store::APP_MIGRATIONS.join("\n")).unwrap();
    fs::write(
        &file,
        meta()
            + &turn(A)
            + &user(A, "First")
            + &agent(A, "Original")
            + &turn(B)
            + &user(B, "Second")
            + &agent(B, "Abandoned"),
    )
    .unwrap();
    for id in [A, B] {
        let mut run = TeamRun::new(
            TeamOptions {
                lead: TeamLead::Astra,
                limit: 2,
                workers: vec![],
                share_mentions: false,
                ..Default::default()
            },
            "model".into(),
            "prompt",
        );
        run.turn_id = Some(id.into());
        run.message_id = Some(format!("{id}-reply"));
        run.handoff = id.into();
        run.finish(TeamPhase::Complete);
        team::save(&db, THREAD, &run).await.unwrap();
    }
    assert_eq!(
        team::previous(&db, THREAD, file.to_str())
            .await
            .unwrap()
            .1
            .unwrap()
            .handoff,
        B
    );
    append(
        &file,
        &line(
            "event_msg",
            json!({"type":"thread_rolled_back","num_turns":1}),
        ),
    );
    assert_eq!(
        team::previous(&db, THREAD, file.to_str())
            .await
            .unwrap()
            .1
            .unwrap()
            .handoff,
        A
    );
    append(
        &file,
        &line(
            "event_msg",
            json!({"type":"thread_rolled_back","num_turns":1}),
        ),
    );
    assert_eq!(
        team::previous(&db, THREAD, file.to_str()).await.unwrap(),
        (true, None)
    );
}

#[tokio::test]
async fn codex_partial_appends_and_rollback_keep_search_and_transcript_in_sync() {
    let (_home, idx, file) = setup();
    let mut raw = meta()
        + &turn(A)
        + &user(A, "First")
        + &agent(A, "Original")
        + &turn(B)
        + &user(B, "Second")
        + &agent(B, "Abandoned");
    raw.pop();
    fs::write(&file, &raw).unwrap();
    assert_eq!(
        idx.get_fresh(THREAD).await.unwrap().unwrap().message_count,
        3
    );
    assert_eq!(transcript::load_page(&file, None, 20).unwrap().total, 3);
    append(&file, "\n");
    let (a, b) = tokio::join!(idx.update(file.clone()), idx.update(file.clone()));
    let updates = [a.unwrap(), b.unwrap()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    assert_eq!(updates, vec![THREAD]);
    assert_eq!(idx.list(search("Abandoned")).await.unwrap().len(), 1);
    append(
        &file,
        &line(
            "event_msg",
            json!({"type":"thread_rolled_back","num_turns":1}),
        ),
    );
    idx.update(file.clone()).await.unwrap();
    assert!(idx.list(search("Abandoned")).await.unwrap().is_empty());
    assert!(idx.list(search("Second")).await.unwrap().is_empty());
    assert_eq!(idx.list(search("Original")).await.unwrap().len(), 1);
    let page = transcript::load_page(&file, None, 10).unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.model.as_deref(), Some("test-model"));
    assert_eq!(page.effort.as_deref(), Some("ultra"));
    assert!(transcript::load_record(&file, B).unwrap().is_none());
    assert_eq!(idx.get(THREAD).await.unwrap().unwrap().message_count, 2);
}

#[tokio::test]
async fn codex_zstd_archived_moved_and_unarchived_without_duplicate_or_lost_fts_rows() {
    let (home, idx, plain) = setup();
    let file = plain.with_extension("jsonl.zst");
    let raw = meta()
        + &turn(A)
        + &user(A, "Compressed")
        + &agent(A, "Foundword")
        + &item(
            A,
            json!({"type":"CommandExecution","id":"cmd","command":["ls"],"status":"completed","aggregated_output":"ok"}),
        );
    fs::write(&file, zstd::stream::encode_all(raw.as_bytes(), 1).unwrap()).unwrap();
    idx.scan().await.unwrap();
    let newer = transcript::load_page(&file, None, 2).unwrap();
    let older = transcript::load_page(&file, newer.cursor.as_deref(), 2).unwrap();
    assert!(newer.has_more && !older.has_more);
    assert_eq!(older.records[0]["uuid"], A);
    assert_eq!(newer.records[1]["message"]["content"][0]["content"], "ok");
    let folder = home.path().join("archived_sessions");
    fs::create_dir_all(&folder).unwrap();
    let archived = folder.join(file.file_name().unwrap());
    fs::rename(&file, &archived).unwrap();
    idx.scan().await.unwrap();
    assert!(idx.get(THREAD).await.unwrap().unwrap().is_archived());
    assert_eq!(
        idx.list_archived(search("Foundword"), true, vec![])
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(
        idx.list_archived(search("Foundword"), false, vec![])
            .await
            .unwrap()
            .is_empty()
    );
    fs::write(&plain, raw).unwrap();
    fs::remove_file(&archived).unwrap();
    idx.scan().await.unwrap();
    assert!(!idx.get(THREAD).await.unwrap().unwrap().is_archived());
    assert_eq!(
        idx.list_archived(search("Foundword"), false, vec![])
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(
        idx.list_archived(search("Foundword"), false, vec![THREAD.into()])
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn codex_legacy_messages_deduplicate_and_ignore_injected_context_and_subagents() {
    let (_home, idx, file) = setup();
    let raw = line("session_meta", json!({"id":THREAD,"cwd":"/tmp/synthetic"}))
        + &turn(A)
        + &line(
            "response_item",
            json!({"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>injected"}]}),
        )
        + &line(
            "response_item",
            json!({"type":"message","role":"user","content":[{"type":"input_text","text":"hello"}]}),
        )
        + &line(
            "event_msg",
            json!({"type":"user_message","message":"hello"}),
        )
        + &line(
            "response_item",
            json!({"type":"function_call","name":"exec_command","arguments":"{\"cmd\":\"pwd\"}","call_id":"x"}),
        )
        + &line(
            "response_item",
            json!({"type":"function_call_output","output":"folder","call_id":"x"}),
        )
        + &line("event_msg", json!({"type":"agent_message","message":"yes"}))
        + &line(
            "response_item",
            json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"yes"}]}),
        );
    fs::write(&file, raw).unwrap();
    fs::write(
        file.with_file_name(format!("rollout-2026-12-01T12-00-00-{B}.jsonl")),
        line("session_meta", json!({"id":B,"parent_thread_id":THREAD}))
            + &turn(B)
            + &user(B, "subagent"),
    )
    .unwrap();
    idx.scan().await.unwrap();
    assert!(idx.get(B).await.unwrap().is_none());
    assert_eq!(idx.get(THREAD).await.unwrap().unwrap().message_count, 2);
    assert_eq!(idx.get(THREAD).await.unwrap().unwrap().title, "hello");
    let page = transcript::load_page(&file, None, 40).unwrap();
    assert_eq!(page.total, 4);
    assert_eq!(
        page.records[1]["message"]["content"][0]["input"]["command"],
        "pwd"
    );
    assert_eq!(page.records[2]["message"]["content"][0]["tool_use_id"], "x");
}

#[test]
fn live_app_server_items_share_the_persisted_display_schema() {
    let item = |v: Value, result| {
        codex::render(
            &json!({"payload":v}),
            if result { "id-result" } else { "id" },
            Some(A),
            Some("test-model"),
            result,
        )
        .unwrap()
    };
    let update = json!({"type":"fileChange","changes":[{"kind":{"type":"update"},"path":"lib.rs","diff":"@@ -1 +1 @@\n-a\n+b\n"}]});
    assert_eq!(
        item(update.clone(), false)["message"]["content"][0]["input"]["new_string"],
        "b\n"
    );
    assert_eq!(
        item(update, true)["message"]["content"][0]["tool_use_id"],
        "id"
    );
    let output = item(
        json!({"type":"commandExecution","command":"exit 1","exitCode":1,"aggregatedOutput":"failure"}),
        true,
    );
    assert_eq!(output["message"]["content"][0]["is_error"], true);
    let user = item(
        json!({"type":"userMessage","content":[{"type":"image","url":"data:image/png;base64,AAAA"}]}),
        false,
    );
    assert_eq!(user["message"]["content"][0]["source"]["data"], "AAAA");
    let agent = item(
        json!({"type":"subAgentActivity","agentThreadId":"child","agentPath":"demo","kind":"started"}),
        false,
    );
    assert_eq!(agent["message"]["content"][0]["input"]["agent_id"], "child");
}

/// Exercises the installed CLI, with no credentials, model request or real session.
#[tokio::test]
#[ignore = "Set EXUI_CODEX_BIN to an absolute Codex CLI path for this isolated integration check"]
async fn codex_archive_round_trip_with_installed_cli() {
    use crate::{
        claude::SessionManager, control::probe::ProbeManager, env::EnvSnapshot, locks::SessionLocks,
    };
    let bin = PathBuf::from(std::env::var_os("EXUI_CODEX_BIN").expect("EXUI_CODEX_BIN"));
    assert!(bin.is_absolute() && bin.is_file());
    for compressed in [false, true] {
        let (home, indexer, file) = setup();
        let vars = [
            ("PATH".to_string(), std::env::var("PATH").unwrap()),
            ("HOME".to_string(), home.path().display().to_string()),
            ("CODEX_HOME".to_string(), home.path().display().to_string()),
        ]
        .into_iter()
        .collect();
        let env = EnvSnapshot {
            vars,
            source: "test".into(),
            captured_at_ms: 0,
        };
        let probes = ProbeManager::new(
            SessionManager::new(
                Db::open_memory("").unwrap(),
                env,
                Some(bin.clone()),
                SessionLocks::default(),
            ),
            home.path().join("probe"),
        );
        let raw = line(
            "session_meta",
            json!({"id":THREAD,"session_id":THREAD,"timestamp":"2026-12-01T12:00:00.000Z",
            "cwd":home.path(),"source":"cli","originator":"exui","cli_version":"0.179.0","history_mode":"paginated","model_provider":"openai"}),
        ) + &item(
            A,
            json!({"type":"UserMessage","id":A,"content":[{"type":"text","text":"Find the synthetic transcript","text_elements":[]}]}),
        );
        if compressed {
            fs::write(
                file.with_extension("jsonl.zst"),
                zstd::stream::encode_all(raw.as_bytes(), 1).unwrap(),
            )
            .unwrap();
        } else {
            fs::write(file, raw).unwrap();
        }
        indexer.scan().await.unwrap();
        for archive in [true, false] {
            super::set_archived(&indexer, &probes, THREAD, archive)
                .await
                .unwrap();
            let summary = indexer.get_fresh(THREAD).await.unwrap().unwrap();
            assert_eq!(summary.is_archived(), archive);
            assert_eq!(
                summary.first_prompt.as_deref(),
                Some("Find the synthetic transcript")
            );
            assert_eq!(
                indexer
                    .list_archived(search("synthetic"), archive, vec![])
                    .await
                    .unwrap()
                    .len(),
                1
            );
            assert_eq!(
                transcript::load_page(&summary.path, None, 10)
                    .unwrap()
                    .records[0]["uuid"],
                A
            );
        }
    }
}
