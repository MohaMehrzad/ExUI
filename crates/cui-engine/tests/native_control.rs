//! Run with EXUI_CODEX_BIN and EXUI_TEST_PYTHON set to absolute executables.
//! The only plugin and MCP server under test are generated in a fresh home.
//! No login, model inference or host configuration is used.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use cui_engine::control::CliValidator;
use cui_engine::control::cli::CliRunner;
use cui_engine::control::jobs::{JobManager, JobStatus};
use cui_engine::control::mcp::McpService;
use cui_engine::control::plugins::PluginService;
use cui_engine::control::probe::{ProbeKind, ProbeManager};
use cui_engine::control::settings::{PatchOp, Scope, SettingsStore};
use cui_engine::env::EnvSnapshot;
use cui_engine::locks::SessionLocks;
use cui_engine::store::Db;
use cui_engine::{Paths, SessionManager};
use serde_json::json;

async fn wait_for_job(jobs: &JobManager, id: &str) {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let current = jobs.get(id).unwrap();
            if current.status != JobStatus::Running {
                assert_eq!(current.status, JobStatus::Succeeded, "{:?}", current.error);
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "requires installed Codex CLI and Python 3"]
async fn native_control_center() {
    let codex = PathBuf::from(std::env::var_os("EXUI_CODEX_BIN").unwrap());
    let python = PathBuf::from(std::env::var_os("EXUI_TEST_PYTHON").unwrap());
    assert!(codex.is_absolute() && python.is_absolute());
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let home = root.join("codex");
    let paths = Paths {
        home: root.clone(),
        data_dir: root.join("data"),
        logs_dir: root.join("logs"),
        claude_dir: home.clone(),
        claude_json: home.join("config.toml"),
    };
    paths.ensure_dirs().unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let env = EnvSnapshot {
        vars: BTreeMap::from([
            ("HOME".into(), root.display().to_string()),
            ("CODEX_HOME".into(), home.display().to_string()),
            ("PATH".into(), "/usr/bin:/bin".into()),
        ]),
        source: "native-control-test".into(),
        captured_at_ms: 0,
    };
    let sessions = SessionManager::new(
        Db::open_app(&paths.app_db()).unwrap(),
        env,
        Some(codex),
        SessionLocks::default(),
    );
    let probes = ProbeManager::new(sessions.clone(), root.join("probe"));
    let cli = CliRunner::new(sessions.clone());
    let store = SettingsStore::new(paths.clone());
    let files = cui_engine::control::resources::ResourceFiles::new(paths, store.clone());
    let rule = home.join("rules/test.rules");
    files
        .validate_candidate(
            &rule,
            r#"prefix_rule(pattern=["git","status"], decision="prompt")"#,
            &[],
            &probes,
        )
        .await
        .unwrap();
    assert!(
        files
            .validate_candidate(
                &rule,
                r#"prefix_rule(pattern=["git","status"], decision="invalid")"#,
                &[],
                &probes
            )
            .await
            .is_err()
    );
    let hooks = home.join("hooks.json");
    files
        .validate_candidate(
            &hooks,
            r#"{"hooks":{"PreToolUse":[{"hooks":[{"type":"command","command":"echo test"}]}]}}"#,
            &[],
            &probes,
        )
        .await
        .unwrap();
    assert!(
        files
            .validate_candidate(&hooks, "{broken", &[], &probes)
            .await
            .is_err()
    );
    assert!(!hooks.exists() && !rule.exists());
    let validator = CliValidator {
        probes: probes.clone(),
    };
    let initial =
        "# Keep this header\napproval_policy = \"on-request\"\nsandbox_mode = \"read-only\"\n";
    let (saved, checked) = store
        .replace(Scope::User, None, "", initial, &validator)
        .await
        .unwrap();
    assert!(checked);
    assert!(
        store
            .patch(
                Scope::User,
                None,
                Some(&saved.hash),
                &[PatchOp::Set {
                    path: "/approval_policy".into(),
                    value: json!("invalid")
                }],
                &validator
            )
            .await
            .is_err()
    );
    assert_eq!(
        store.read(Scope::User, None).unwrap().content.as_deref(),
        Some(initial)
    );
    let call = |method| probes.request(probes.neutral_cwd(), ProbeKind::Config, method, json!({}));
    assert_eq!(
        call("get_settings").await.unwrap()["effective"]["approval_policy"],
        "on-request"
    );
    assert!(
        call("list_models").await.unwrap()["models"]
            .as_array()
            .is_some_and(|a| !a.is_empty())
    );
    assert!(call("get_hooks_listing").await.unwrap()["hooks"].is_array());
    let mcp = McpService::new(probes.clone(), cli.clone(), sessions.clone(), store.clone());
    let code = r#"import sys,json
for line in sys.stdin:
    frame=json.loads(line)
    if 'id' not in frame: continue
    if frame['method']=='initialize':
        result={'protocolVersion':frame['params']['protocolVersion'],'capabilities':{'tools':{}},'serverInfo':{'name':'exui-test','version':'1.0'}}
    elif frame['method']=='tools/list':
        result={'tools':[{'name':'local_status','inputSchema':{'type':'object'},'annotations':{'readOnlyHint':True}}]}
    else: result={}
    print(json.dumps({'jsonrpc':'2.0','id':frame['id'],'result':result}),flush=True)
"#;
    let config = json!({"type":"stdio","command":python,"args":["-I","-u","-c",code],"env":{"SAMPLE":"sensitive"}});
    let test = mcp
        .test(probes.neutral_cwd(), "local", &config, None)
        .await
        .unwrap();
    assert_eq!(test.status, "connected");
    assert_eq!(test.tools[0].name, "local_status");
    assert!(test.tools[0].read_only);
    assert_eq!(
        store.read(Scope::User, None).unwrap().content.as_deref(),
        Some(initial)
    );
    mcp.add(probes.neutral_cwd(), "local", "user", &config)
        .await
        .unwrap();
    let all = mcp.list(probes.neutral_cwd()).await.unwrap();
    assert!(
        all.iter()
            .any(|s| s.name == "local" && s.status == "connected")
    );
    assert!(!serde_json::to_string(&all).unwrap().contains("sensitive"));
    let revision = all
        .iter()
        .find(|s| s.name == "local")
        .unwrap()
        .revision
        .as_deref()
        .unwrap();
    mcp.toggle(probes.neutral_cwd(), "local", "user", revision, false)
        .await
        .unwrap();
    assert!(
        mcp.list(probes.neutral_cwd())
            .await
            .unwrap()
            .iter()
            .any(|s| s.name == "local" && s.status == "disabled")
    );
    assert!(
        mcp.remove(probes.neutral_cwd(), "local", "user", revision)
            .await
            .is_err()
    );
    let refreshed = mcp.list(probes.neutral_cwd()).await.unwrap();
    let current = refreshed
        .iter()
        .find(|s| s.name == "local")
        .unwrap()
        .revision
        .as_deref()
        .unwrap();
    mcp.remove(probes.neutral_cwd(), "local", "user", current)
        .await
        .unwrap();
    let market = root.join("market");
    std::fs::create_dir_all(market.join(".agents/plugins")).unwrap();
    std::fs::create_dir_all(market.join("plugins/reviewer/.codex-plugin")).unwrap();
    std::fs::write(market.join(".agents/plugins/marketplace.json"),json!({"name":"exui-local","plugins":[{"name":"reviewer","source":{"source":"local","path":"./plugins/reviewer"},"policy":{"installation":"AVAILABLE","authentication":"ON_INSTALL"},"category":"Productivity"}]}).to_string()).unwrap();
    std::fs::write(
        market.join("plugins/reviewer/.codex-plugin/plugin.json"),
        json!({"name":"reviewer","version":"1.0.0","description":"Synthetic fixture."}).to_string(),
    )
    .unwrap();
    let jobs = JobManager::new(cli.clone());
    let plugins = PluginService::new(cli, jobs.clone(), sessions, probes.clone(), root, store);
    let job = plugins.add_marketplace(market.to_str().unwrap()).unwrap();
    wait_for_job(&jobs, &job.id).await;
    let id = "reviewer@exui-local";
    assert_eq!(
        plugins.list(true).await.unwrap()["available"][0]["pluginId"],
        id
    );
    let job = plugins.install(id, "user", false, None).unwrap();
    wait_for_job(&jobs, &job.id).await;
    assert_eq!(plugins.list(false).await.unwrap()["installed"][0]["id"], id);
    plugins.set_enabled(id, None, false).await.unwrap();
    assert_eq!(
        plugins.list(false).await.unwrap()["installed"][0]["enabled"],
        false
    );
    let job = plugins.uninstall(id, "user", false).unwrap();
    wait_for_job(&jobs, &job.id).await;
    plugins.remove_marketplace("exui-local").await.unwrap();
    assert_eq!(plugins.marketplaces().await.unwrap(), json!([]));
    probes.shutdown().await;
}
