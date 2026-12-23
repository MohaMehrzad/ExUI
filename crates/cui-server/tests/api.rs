//! End-to-end API test: real server, real HTTP/WebSocket, `fake-claude` as the CLI.
//! Covers the security rules (Host, Origin, CSRF, auth) and the main user flows.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cui_engine::env::EnvSnapshot;
use cui_engine::{Engine, EngineOptions, Paths};
use cui_server::control::{ControlCmd, request};
use futures_util::{SinkExt, StreamExt};
use reqwest::header::{COOKIE, HOST, ORIGIN, SET_COOKIE};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// A Tailscale-style name: requests with this Host count as coming from another device.
const REMOTE_HOST: &str = "mac.example.ts.net";

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Builds fake-claude once per test binary (parallel rebuilds would race with spawning it).
fn fake_claude() -> PathBuf {
    static BIN: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BIN.get_or_init(|| {
        let root = workspace_root();
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "--locked", "-q", "-p", "fake-claude"])
            .current_dir(&root)
            .status()
            .expect("cargo build fake-claude");
        assert!(status.success());
        root.join("target/debug/fake-claude")
    })
    .clone()
}

struct Harness {
    _tmp: tempfile::TempDir,
    base: String,
    origin: String,
    port: u16,
    project: PathBuf,
    control: PathBuf,
    http: reqwest::Client,
    cookie: String,
    csrf: String,
    server: cui_server::RunningServer,
}

async fn start() -> Harness {
    start_with_env(&[]).await
}

/// Like `start`, with extra environment for the CLI (e.g. FAKE_CLAUDE_VERSION).
async fn start_with_env(extra: &[(&str, &str)]) -> Harness {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(fake_claude(), bin.join("codex")).unwrap();
    let claude_dir = root.join("codex");
    std::fs::create_dir_all(claude_dir.join("sessions")).unwrap();
    let project = root.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let paths = Paths {
        home: root.clone(),
        data_dir: root.join("data"),
        logs_dir: root.join("logs"),
        claude_dir: claude_dir.clone(),
        claude_json: claude_dir.join("config.toml"),
    };
    let mut vars = BTreeMap::new();
    vars.insert("PATH".into(), format!("{}:/usr/bin:/bin", bin.display()));
    vars.insert("HOME".into(), root.display().to_string());
    vars.insert("SHELL".into(), "/bin/sh".into());
    vars.insert("CODEX_HOME".into(), claude_dir.display().to_string());
    for (k, v) in extra {
        vars.insert((*k).into(), (*v).into());
    }
    let env = EnvSnapshot {
        vars,
        source: "test".into(),
        captured_at_ms: 0,
    };
    let control = paths.control_socket();
    let engine = Engine::start_with(
        paths,
        EngineOptions {
            env_override: Some(env),
        },
    )
    .await
    .unwrap();
    let server = cui_server::start(
        engine,
        cui_server::ServerConfig {
            port: 0,
            extra_hosts: vec![REMOTE_HOST.into()],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let port = server.addr.port();
    Harness {
        _tmp: tmp,
        base: format!("http://127.0.0.1:{port}"),
        origin: format!("http://localhost:{port}"),
        port,
        project,
        control,
        http: reqwest::Client::new(),
        cookie: String::new(),
        csrf: String::new(),
        server,
    }
}

impl Harness {
    fn get(&self, path: &str) -> reqwest::RequestBuilder {
        self.http
            .get(format!("{}{path}", self.base))
            .header(HOST, format!("localhost:{}", self.port))
            .header(COOKIE, &self.cookie)
    }

    fn send(&self, method: reqwest::Method, path: &str, body: Value) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.base))
            .header(HOST, format!("localhost:{}", self.port))
            .header(ORIGIN, &self.origin)
            .header(COOKIE, &self.cookie)
            .header("x-exui-csrf", &self.csrf)
            .json(&body)
    }

    fn post(&self, path: &str, body: Value) -> reqwest::RequestBuilder {
        self.send(reqwest::Method::POST, path, body)
    }

    /// Sends and returns (status, JSON body or Null).
    async fn call(&self, method: reqwest::Method, path: &str, body: Value) -> (u16, Value) {
        let resp = self.send(method, path, body).send().await.unwrap();
        let status = resp.status().as_u16();
        (status, resp.json().await.unwrap_or(Value::Null))
    }

    async fn get_json(&self, path: &str) -> Value {
        let resp = self.get(path).send().await.unwrap();
        assert!(resp.status().is_success(), "GET {path} → {}", resp.status());
        resp.json().await.unwrap()
    }

    /// The same request as if it came from a phone over Tailscale.
    fn remote(&self, method: reqwest::Method, path: &str, body: Value) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.base))
            .header(HOST, REMOTE_HOST)
            .header(ORIGIN, format!("https://{REMOTE_HOST}"))
            .header(COOKIE, &self.cookie)
            .header("x-exui-csrf", &self.csrf)
            .json(&body)
    }

    async fn login(&mut self) {
        let reply = request(&self.control, &ControlCmd::LoginUrl).await.unwrap();
        let url = reply["url"].as_str().unwrap();
        let token = url.split("#t=").nth(1).unwrap().to_owned();
        let resp = self
            .post(
                "/api/auth/exchange",
                json!({"token": token, "deviceName": "Test Mac"}),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 204);
        let mut cookies = Vec::new();
        for c in resp.headers().get_all(SET_COOKIE) {
            let pair = c.to_str().unwrap().split(';').next().unwrap().to_owned();
            if let Some(v) = pair.strip_prefix("exui_csrf=") {
                self.csrf = v.to_owned();
            }
            cookies.push(pair);
        }
        self.cookie = cookies.join("; ");
        // The same link can't be used twice.
        let again = self
            .post(
                "/api/auth/exchange",
                json!({"token": token, "deviceName": "x"}),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(again.status(), 403);
    }

    async fn ws(&self) -> Ws {
        let mut req = format!("ws://127.0.0.1:{}/api/ws", self.port)
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert("host", format!("localhost:{}", self.port).parse().unwrap());
        req.headers_mut()
            .insert("origin", self.origin.parse().unwrap());
        req.headers_mut()
            .insert("cookie", self.cookie.parse().unwrap());
        let (socket, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        Ws {
            socket,
            seen: Vec::new(),
        }
    }
}

struct Ws {
    socket: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    seen: Vec<Value>,
}

impl Ws {
    async fn send(&mut self, v: Value) {
        self.socket
            .send(Message::Text(v.to_string().into()))
            .await
            .unwrap();
    }

    async fn until(&mut self, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            match tokio::time::timeout(left, self.socket.next()).await {
                Ok(Some(Ok(Message::Text(t)))) => {
                    let v: Value = serde_json::from_str(t.as_str()).unwrap();
                    self.seen.push(v.clone());
                    if pred(&v) {
                        return v;
                    }
                }
                Ok(Some(Ok(_))) => continue,
                _ => panic!(
                    "timed out waiting for {what}; saw types {:?}",
                    self.seen
                        .iter()
                        .map(|v| (v["type"].clone(), v["event"]["type"].clone()))
                        .collect::<Vec<_>>()
                ),
            }
        }
    }
}

fn is_turn_result(v: &Value) -> bool {
    v["type"] == "event" && v["event"]["type"] == "turn_result"
}

async fn wait_for(what: &str, mut check: impl AsyncFnMut() -> bool) {
    for _ in 0..100 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    panic!("timed out: {what}");
}

#[tokio::test(flavor = "multi_thread")]
async fn security_rules() {
    let mut h = start().await;
    // Health is public; unknown hosts are rejected (DNS rebinding).
    assert_eq!(h.get("/api/health").send().await.unwrap().status(), 200);
    let evil = h
        .http
        .get(format!("{}/api/health", h.base))
        .header(HOST, "attacker.example")
        .send()
        .await
        .unwrap();
    assert_eq!(evil.status(), 421);
    // Everything else needs a session.
    assert_eq!(h.get("/api/sessions").send().await.unwrap().status(), 401);
    assert_eq!(
        h.get("/").send().await.unwrap().status(),
        200,
        "the UI shell itself is public"
    );
    h.login().await;
    assert_eq!(h.get("/api/auth/me").send().await.unwrap().status(), 200);
    // Mutations need the CSRF header and a same-origin Origin.
    let no_csrf = h
        .http
        .post(format!("{}/api/workspaces", h.base))
        .header(HOST, format!("localhost:{}", h.port))
        .header(COOKIE, &h.cookie)
        .json(&json!({"path": "/tmp"}))
        .send()
        .await
        .unwrap();
    assert_eq!(no_csrf.status(), 403);
    let cross = h
        .post("/api/workspaces", json!({"path": "/tmp"}))
        .header(ORIGIN, "https://attacker.example")
        .send()
        .await
        .unwrap();
    assert_eq!(cross.status(), 403);
    // Another port on localhost (any dev server) is another origin, though the same site: the
    // browser sends it our cookies, so it may neither write nor open the event stream.
    let other_port = if h.port == 3000 { 3001 } else { 3000 };
    let other = format!("http://localhost:{other_port}");
    let r = h
        .http
        .post(format!("{}/api/workspaces", h.base))
        .header(HOST, format!("localhost:{}", h.port))
        .header(ORIGIN, &other)
        .header(COOKIE, &h.cookie)
        .header("x-exui-csrf", &h.csrf)
        .json(&json!({"path": "/tmp"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "a write from another port");
    let mut ws_req = format!("ws://127.0.0.1:{}/api/ws", h.port)
        .into_client_request()
        .unwrap();
    ws_req
        .headers_mut()
        .insert("host", format!("localhost:{}", h.port).parse().unwrap());
    ws_req
        .headers_mut()
        .insert("origin", other.parse().unwrap());
    ws_req
        .headers_mut()
        .insert("cookie", h.cookie.parse().unwrap());
    assert!(
        tokio_tungstenite::connect_async(ws_req).await.is_err(),
        "the event stream from another port"
    );
    // Reads too, when the browser says so (Fetch Metadata).
    let r = h
        .get("/api/sessions")
        .header("sec-fetch-site", "same-site")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "a read from another port");
    let r = h
        .get("/api/sessions")
        .header("sec-fetch-site", "same-origin")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    // The HTML shell carries a strict CSP.
    let page = h.get("/").send().await.unwrap();
    let csp = page
        .headers()
        .get("content-security-policy")
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    assert!(
        csp.contains("default-src 'self'")
            && csp.contains("object-src 'none'")
            && csp.contains("frame-ancestors 'none'")
    );
    assert_eq!(
        page.headers().get("x-content-type-options").unwrap(),
        "nosniff"
    );
    // Device code flow: pending → approved via the control socket → cookie on poll.
    let code: Value = h
        .post("/api/auth/code", json!({"deviceName": "Phone"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let poll = h
        .get(&format!("/api/auth/code/{}", code["id"].as_str().unwrap()))
        .send()
        .await
        .unwrap();
    assert_eq!(poll.json::<Value>().await.unwrap()["status"], "pending");
    let approved = request(
        &h.control,
        &ControlCmd::Approve {
            code: code["code"].as_str().unwrap().to_owned(),
        },
    )
    .await
    .unwrap();
    assert_eq!(approved["ok"], true);
    let poll = h
        .get(&format!("/api/auth/code/{}", code["id"].as_str().unwrap()))
        .send()
        .await
        .unwrap();
    assert!(
        poll.headers()
            .get_all(SET_COOKIE)
            .iter()
            .any(|c| c.to_str().unwrap().starts_with("exui_session="))
    );
    // Logout revokes this device.
    assert_eq!(
        h.post("/api/auth/logout", json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(h.get("/api/auth/me").send().await.unwrap().status(), 401);
    h.server.shutdown.notify_waiters();
    let _ = tokio::time::timeout(Duration::from_secs(30), h.server.handle).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn session_lifecycle() {
    let mut h = start().await;
    h.login().await;
    let cwd = h.project.display().to_string();

    // A new folder must be trusted first.
    let r = h
        .post("/api/sessions", json!({"cwd": cwd, "text": "hello"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 409);
    assert_eq!(
        r.json::<Value>().await.unwrap()["error"]["code"],
        "untrusted_folder"
    );
    let started: Value = h
        .post(
            "/api/sessions",
            json!({"cwd": cwd, "text": "hello", "trustFolder": true}),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let id = started["sessionId"].as_str().unwrap().to_owned();

    let mut ws = h.ws().await;
    ws.until("hello", |v| v["type"] == "hello").await;
    ws.send(json!({"type": "subscribe", "sessionId": id})).await;
    ws.until("snapshot", |v| v["type"] == "snapshot").await;
    let done = ws.until("first turn", is_turn_result).await;
    assert_eq!(done["event"]["result"]["subtype"], "success");

    // Permission: allow via REST; a second answer is rejected.
    let sent: Value = h
        .post(
            &format!("/api/sessions/{id}/messages"),
            json!({"text": "please write a file"}),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let write_turn = sent["messageUuid"].as_str().unwrap().to_owned();
    let req = ws
        .until("permission", |v| {
            v["type"] == "event" && v["event"]["type"] == "input_requested"
        })
        .await;
    let input_id = req["event"]["input"]["id"].as_str().unwrap().to_owned();
    let ok = h
        .post(
            &format!("/api/sessions/{id}/answer"),
            json!({"inputId": input_id, "response": {"behavior": "allow"}}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), 204);
    let twice = h
        .post(
            &format!("/api/sessions/{id}/answer"),
            json!({"inputId": input_id, "response": {"behavior": "allow"}}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(twice.status(), 409);
    ws.until("permission turn", is_turn_result).await;

    // Rewind files to before that message: a dry run only looks, applying is audited.
    let rewind = |dry_run: bool| {
        h.post(
            &format!("/api/sessions/{id}/control"),
            json!({"subtype": "rewind_files", "body": {"user_message_id": write_turn, "dry_run": dry_run}}),
        )
        .send()
    };
    let preview: Value = rewind(true).await.unwrap().json().await.unwrap();
    assert_eq!(
        preview["canRewind"], true,
        "{preview} (rewinding to {write_turn})"
    );
    assert!(
        preview["filesChanged"][0]
            .as_str()
            .unwrap()
            .ends_with("fake-output.txt"),
        "{preview}"
    );
    let applied: Value = rewind(false).await.unwrap().json().await.unwrap();
    assert_eq!(applied["canRewind"], true);
    let again: Value = rewind(true).await.unwrap().json().await.unwrap();
    assert_eq!(again["filesChanged"], json!([]), "nothing left to undo");
    let audit = h.get_json("/api/control/audit?limit=20").await;
    let rewinds: Vec<&Value> = audit
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["action"] == "session.rewind")
        .collect();
    assert_eq!(rewinds.len(), 1, "only the real rewind is audited: {audit}");

    // Unknown control requests are refused.
    let bad = h
        .post(
            &format!("/api/sessions/{id}/control"),
            json!({"subtype": "initialize"}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 400);
    let usage: Value = h
        .post(
            &format!("/api/sessions/{id}/control"),
            json!({"subtype": "get_context_usage"}),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(usage["maxTokens"].as_u64().unwrap() > 0);

    // Rename while live, then the transcript is indexed and listed.
    let r = h
        .send(
            reqwest::Method::PATCH,
            &format!("/api/sessions/{id}"),
            json!({"title": "Renamed session"}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 204);
    let hh = &h;
    let idc = id.clone();
    wait_for("indexed transcript", async || {
        let page: Value = hh
            .get(&format!("/api/sessions/{idc}/messages"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        page["records"].as_array().is_some_and(|r| r.len() >= 4)
    })
    .await;
    let list: Value = h
        .get("/api/sessions")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let item = list
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["sessionId"] == id.as_str())
        .unwrap()
        .clone();
    assert_eq!(item["title"], "Renamed session");
    assert_eq!(item["cwd"], cwd.as_str());

    // Stop, then sending again resumes the session transparently.
    assert_eq!(
        h.post(&format!("/api/sessions/{id}/stop"), json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    ws.until("exit", |v| {
        v["type"] == "event" && v["event"]["type"] == "exited"
    })
    .await;
    // Resuming runs the folder's hooks and MCP servers again: an untrusted folder needs the
    // trust prompt first, like a new session.
    let (st, _) = h
        .call(
            reqwest::Method::PATCH,
            "/api/workspaces",
            json!({"path": cwd, "trusted": false}),
        )
        .await;
    assert_eq!(st, 204);
    let r = h
        .post(
            &format!("/api/sessions/{id}/messages"),
            json!({"text": "welcome back"}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 409);
    assert_eq!(
        r.json::<Value>().await.unwrap()["error"]["code"],
        "untrusted_folder"
    );
    let r = h
        .post(
            &format!("/api/sessions/{id}/messages"),
            json!({"text": "welcome back", "trustFolder": true}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    ws.send(json!({"type": "subscribe", "sessionId": id})).await;
    ws.until("resumed turn", is_turn_result).await;

    // A live session can't be deleted.
    let r = h
        .send(
            reqwest::Method::DELETE,
            &format!("/api/sessions/{id}"),
            json!({}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 409);

    h.server.shutdown.notify_waiters();
    let _ = tokio::time::timeout(Duration::from_secs(30), h.server.handle).await;
    assert!(
        !Path::new(&h.control).exists(),
        "control socket removed on shutdown"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn terminal_round_trip() {
    let mut h = start().await;
    h.login().await;
    let info: Value = h.post("/api/terminals", json!({"kind": "shell", "cwd": h.project.display().to_string(), "cols": 80, "rows": 24})).send().await.unwrap().json().await.unwrap();
    let id = info["id"].as_str().unwrap().to_owned();
    let mut req = format!("ws://127.0.0.1:{}/api/terminals/{id}/ws", h.port)
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("host", format!("localhost:{}", h.port).parse().unwrap());
    req.headers_mut()
        .insert("origin", h.origin.parse().unwrap());
    req.headers_mut()
        .insert("cookie", h.cookie.parse().unwrap());
    let (mut socket, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    socket
        .send(Message::Text(
            json!({"type": "resize", "cols": 100, "rows": 30})
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    socket
        .send(Message::Binary(b"echo term-$((6*7))\n".to_vec().into()))
        .await
        .unwrap();
    let mut seen = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !seen.contains("term-42") && tokio::time::Instant::now() < deadline {
        if let Ok(Some(Ok(Message::Binary(b)))) =
            tokio::time::timeout(Duration::from_millis(500), socket.next()).await
        {
            seen.push_str(&String::from_utf8_lossy(&b));
        }
    }
    assert!(seen.contains("term-42"), "terminal output: {seen:?}");
    assert_eq!(
        h.send(
            reqwest::Method::DELETE,
            &format!("/api/terminals/{id}"),
            json!({})
        )
        .send()
        .await
        .unwrap()
        .status(),
        204
    );
    // A cross-origin WebSocket is refused.
    let mut bad = format!("ws://127.0.0.1:{}/api/ws", h.port)
        .into_client_request()
        .unwrap();
    bad.headers_mut()
        .insert("host", format!("localhost:{}", h.port).parse().unwrap());
    bad.headers_mut()
        .insert("origin", "https://attacker.example".parse().unwrap());
    bad.headers_mut()
        .insert("cookie", h.cookie.parse().unwrap());
    assert!(tokio_tungstenite::connect_async(bad).await.is_err());
    h.server.shutdown.notify_waiters();
    let _ = tokio::time::timeout(Duration::from_secs(30), h.server.handle).await;
}

/// "Open in terminal" right after a turn: the session's folder comes from the live session,
/// because the history index may not have read the brand-new transcript yet.
#[tokio::test(flavor = "multi_thread")]
async fn claude_terminal_right_after_a_turn() {
    let mut h = start().await;
    h.login().await;
    let cwd = h.project.display().to_string();
    let started: Value = h
        .post(
            "/api/sessions",
            json!({"cwd": cwd, "text": "hello", "trustFolder": true}),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let id = started["sessionId"].as_str().unwrap().to_owned();
    let mut ws = h.ws().await;
    ws.until("hello", |v| v["type"] == "hello").await;
    ws.send(json!({"type": "subscribe", "sessionId": id})).await;
    ws.until("first turn", is_turn_result).await;

    let r = h
        .post(
            "/api/terminals",
            json!({"kind": "codex", "session_id": id, "cols": 80, "rows": 24}),
        )
        .send()
        .await
        .unwrap();
    let status = r.status();
    let body: Value = r.json().await.unwrap();
    assert_eq!(status, 200, "{body}");
    let term = body["id"].as_str().unwrap().to_owned();
    // The page keeps reading the session while the terminal holds it.
    let detail = h.get(&format!("/api/sessions/{id}")).send().await.unwrap();
    assert_eq!(detail.status(), 200);
    assert_eq!(
        detail.json::<Value>().await.unwrap()["terminal"]["id"],
        term.as_str()
    );
    assert_eq!(
        h.send(
            reqwest::Method::DELETE,
            &format!("/api/terminals/{term}"),
            json!({})
        )
        .send()
        .await
        .unwrap()
        .status(),
        204
    );
    h.server.shutdown.notify_waiters();
    let _ = tokio::time::timeout(Duration::from_secs(30), h.server.handle).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn control_center() {
    use reqwest::Method;
    let mut h = start().await;
    h.login().await;
    let project = h.project.display().to_string();
    let q = format!("project={}", urlencode(&project));
    // Unknown folders are refused until they're added as workspaces.
    let resp = h
        .get(&format!("/api/control/settings?{q}"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 403);
    assert_eq!(
        h.post("/api/workspaces", json!({"path": project}))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    // Reading a project's setup starts Codex in it (hooks, MCP servers): trust first.
    for path in ["settings", "permissions", "mcp"] {
        let resp = h
            .get(&format!("/api/control/{path}?{q}"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 409, "{path}");
        assert_eq!(
            resp.json::<Value>().await.unwrap()["error"]["code"],
            "untrusted_folder"
        );
    }
    let (st, _) = h
        .call(
            Method::PATCH,
            "/api/workspaces",
            json!({"path": project, "trusted": true}),
        )
        .await;
    assert_eq!(st, 204);

    // ---- settings: create, conflict, validation, history ----
    let view = h.get_json(&format!("/api/control/settings?{q}")).await;
    let user = &view["files"][0];
    assert_eq!(user["scope"], "user");
    assert_eq!(user["exists"], false);
    assert_eq!(
        view["files"].as_array().unwrap().len(),
        2,
        "Codex user and project layers"
    );
    let (st, saved) = h
        .call(
            Method::PATCH,
            "/api/control/settings/user",
            json!({"baseHash": "", "ops": [
                {"op": "set", "path": "/approval_policy", "value": "on-request"}
            ]}),
        )
        .await;
    assert_eq!(st, 200, "{saved}");
    assert_eq!(saved["validated"], true);
    let hash = saved["file"]["hash"].as_str().unwrap().to_owned();
    let (st, _) = h
        .call(
            Method::PATCH,
            "/api/control/settings/user",
            json!({"baseHash": "stale", "ops": [
                {"op": "set", "path": "/model", "value": "gpt-5"}
            ]}),
        )
        .await;
    assert_eq!(st, 409, "a stale base hash never overwrites");
    let (st, err) = h
        .call(
            Method::PATCH,
            "/api/control/settings/user",
            json!({"baseHash": hash, "ops": [
                {"op": "set", "path": "/model_context_window", "value": "seven"}
            ]}),
        )
        .await;
    assert_eq!(st, 422, "{err}");
    assert!(
        err["error"]["message"]
            .as_str()
            .unwrap()
            .contains("model_context_window")
    );
    let (st, saved) = h
        .call(
            Method::PATCH,
            "/api/control/settings/user",
            json!({"baseHash": hash, "ops": [
                {"op": "set", "path": "/model_context_window", "value": 30}
            ]}),
        )
        .await;
    assert_eq!(st, 200, "{saved}");
    let on_disk = cui_engine::control::settings::parse_toml(
        &std::fs::read_to_string(h._tmp.path().join("codex/config.toml")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        on_disk,
        json!({"approval_policy":"on-request","model_context_window":30})
    );
    let history = h.get_json("/api/control/settings/user/history").await;
    let versions = history["versions"].as_array().unwrap();
    assert_eq!(versions.len(), 1);
    let id = versions[0]["id"].as_str().unwrap();
    let old = h
        .get_json(&format!("/api/control/settings/user/version?id={id}"))
        .await;
    assert!(old["content"].as_str().unwrap().contains("on-request"));
    assert!(
        !old["content"]
            .as_str()
            .unwrap()
            .contains("model_context_window")
    );

    // ---- the CLI's own views reflect the write ----
    let perms = h.get_json(&format!("/api/control/permissions?{q}")).await;
    assert_eq!(perms["state"]["approvalPolicy"], "on-request");
    let models = h.get_json("/api/control/models").await;
    let catalog = models["models"].as_array().unwrap();
    assert_eq!(catalog.len(), 6);
    let astra = catalog
        .iter()
        .find(|m| m["value"] == "gpt-6.3-astra")
        .unwrap();
    assert_eq!(
        astra["supportedEffortLevels"],
        json!([
            "low",
            "medium",
            "high",
            "xhigh",
            "max",
            "ultra",
            "persistent"
        ])
    );
    let info = h.get_json("/api/control/cli-info").await;
    assert!(info["commands"].is_array());
    let usage = h.get_json("/api/control/usage").await;
    assert_eq!(usage["rate_limits"]["primary"]["utilization"], 42);

    // ---- MCP: add (secrets masked), reveal, toggle per project, test without saving ----
    let (st, body) = h
        .call(
            Method::POST,
            "/api/control/mcp",
            json!({"name": "echo", "scope": "user", "config": {
                "type": "stdio", "command": "/bin/cat", "args": [], "env": {"API_TOKEN": "s3cret"}
            }}),
        )
        .await;
    assert_eq!(st, 204, "{body}");
    let list = h.get_json(&format!("/api/control/mcp?{q}")).await;
    let echo = list["servers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "echo")
        .unwrap()
        .clone();
    assert_eq!(echo["status"], "connected");
    assert_eq!(echo["config"]["env"]["API_TOKEN"], "••••••");
    assert!(
        !list.to_string().contains("s3cret"),
        "secrets never leave unmasked"
    );
    assert_eq!(echo["toolCount"], 2);
    let (st, started) = h
        .call(
            Method::POST,
            "/api/sessions",
            json!({"cwd":project,"text":"hello"}),
        )
        .await;
    assert!((200..300).contains(&st), "{started}");
    let live = started["sessionId"].as_str().unwrap();
    wait_for("idle background session", async || {
        let sessions = h.get_json("/api/control/background").await;
        sessions
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["id"] == live && s["state"] == "idle")
    })
    .await;
    let (st, reply) = h
        .call(
            Method::POST,
            "/api/control/mcp/echo/reconnect",
            json!({"project":project}),
        )
        .await;
    assert_eq!(st, 200, "{reply}");
    assert_eq!(reply["reloaded"], 1);
    let secret = h
        .get_json(&format!(
            "/api/control/mcp/echo/secret?{q}&field=env&key=API_TOKEN"
        ))
        .await;
    assert_eq!(secret["value"], "s3cret");
    let (st, _) = h
        .call(
            Method::POST,
            "/api/control/mcp/echo/toggle",
            json!({"enabled": false}),
        )
        .await;
    assert_eq!(st, 200, "toggle changes the registered user scope");
    let (st, _) = h
        .call(
            Method::POST,
            "/api/control/mcp/echo/toggle",
            json!({"project": project, "enabled": false}),
        )
        .await;
    assert_eq!(st, 200);
    let list = h.get_json(&format!("/api/control/mcp?{q}")).await;
    assert_eq!(list["servers"][0]["status"], "disabled");
    let (st, tested) = h
        .call(
            Method::POST,
            "/api/control/mcp/test",
            json!({"name": "broken", "config": {"type": "stdio", "command": "/bin/fail-now"}}),
        )
        .await;
    assert_eq!(st, 200, "{tested}");
    assert_eq!(tested["server"]["status"], "failed");
    let list = h.get_json(&format!("/api/control/mcp?{q}")).await;
    assert!(
        list["servers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["name"] != "broken"),
        "tests aren't saved"
    );
    let (st, _) = h
        .call(
            Method::DELETE,
            "/api/control/mcp/echo?scope=user",
            Value::Null,
        )
        .await;
    assert_eq!(st, 204);

    // ---- plugins: install runs as a job ----
    let plugins = h.get_json("/api/control/plugins?available=true").await;
    assert_eq!(plugins["available"].as_array().unwrap().len(), 2);
    let (st, started) = h
        .call(
            Method::POST,
            "/api/control/plugins/install",
            json!({"id": "formatter@fake-market"}),
        )
        .await;
    assert_eq!(st, 200, "{started}");
    let job_id = started["job"]["id"].as_str().unwrap().to_owned();
    wait_for("plugin install job", async || {
        let jobs = h.get_json("/api/control/jobs").await;
        jobs["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|j| j["id"] == job_id && j["status"] == "succeeded")
    })
    .await;
    let plugins = h.get_json("/api/control/plugins").await;
    assert_eq!(plugins["installed"][0]["id"], "formatter@fake-market");
    let (st, bad) = h
        .call(
            Method::POST,
            "/api/control/plugins/install",
            json!({"id": "--help"}),
        )
        .await;
    assert_eq!(st, 400, "{bad}");

    // ---- file resources: create, conflict-safe save, path allowlist ----
    let (st, created) = h
        .call(
            Method::POST,
            "/api/control/resources",
            json!({"kind": "agent", "source": "user", "name": "Code Reviewer",
            "content": "name = \"code-reviewer\"\ndescription = \"Reviews code\"\ndeveloper_instructions = \"Be thorough.\""}),
        )
        .await;
    assert_eq!(st, 200, "{created}");
    let path = created["path"].as_str().unwrap().to_owned();
    assert!(path.ends_with("codex/agents/code-reviewer.toml"));
    let agents = h.get_json("/api/control/resources?kind=agent").await;
    assert_eq!(agents["items"][0]["name"], "code-reviewer");
    assert_eq!(agents["items"][0]["description"], "Reviews code");
    let (st, _) = h
        .call(
            Method::PUT,
            "/api/control/resources/item",
            json!({"path": path, "baseHash": "stale", "content": "x"}),
        )
        .await;
    assert_eq!(st, 409);
    let (st, _) = h
        .call(
            Method::PUT,
            "/api/control/resources/item",
            json!({"path": "/etc/hosts.md", "baseHash": "", "content": "x"}),
        )
        .await;
    assert_eq!(st, 403, "only Codex's own files");
    let (st, _) = h
        .call(
            Method::PUT,
            "/api/control/resources/item",
            json!({"path": format!("{project}/AGENTS.md"), "baseHash": "", "content": "# Rules"}),
        )
        .await;
    assert_eq!(st, 200, "memory files of known projects are editable");

    // ---- remote devices: View only blocks every write, and only the Mac may change it ----
    let resp = h
        .remote(
            Method::PUT,
            "/api/control/remote-policy",
            json!({"policy": "full"}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        403,
        "the policy can only be changed on the Mac"
    );
    let (st, _) = h
        .call(
            Method::PUT,
            "/api/control/remote-policy",
            json!({"policy": "view"}),
        )
        .await;
    assert_eq!(st, 204);
    let resp = h
        .remote(
            Method::PATCH,
            "/api/control/settings/user",
            json!({"ops": [{"op": "set", "path": "/model", "value": "gpt-5"}]}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 403);
    let resp = h
        .remote(Method::GET, "/api/control/settings", Value::Null)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200, "reading is still allowed");
    let redacted = resp.json::<Value>().await.unwrap();
    assert!(redacted["files"][0]["content"].is_null());
    assert_eq!(redacted["files"][0]["readOnly"], true);
    let history_resp = h
        .remote(
            Method::GET,
            &format!("/api/control/settings/user/version?id={id}"),
            Value::Null,
        )
        .send()
        .await
        .unwrap();
    assert_eq!(
        history_resp.status(),
        403,
        "history must not reveal masked MCP secrets"
    );
    let (st, _) = h
        .call(
            Method::PUT,
            "/api/control/remote-policy",
            json!({"policy": "full"}),
        )
        .await;
    assert_eq!(st, 204);
    let resp = h
        .remote(
            Method::PATCH,
            "/api/control/settings/user",
            json!({"ops": [{"op": "set", "path": "/model", "value": "gpt-5"}]}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        200,
        "Full control lets approved devices change settings"
    );

    // A stale preview cannot archive a different, unknown or active session.
    let (st, preview) = h
        .call(
            Method::POST,
            "/api/control/cli/purge",
            json!({"project":project,"dryRun":true}),
        )
        .await;
    assert_eq!(st, 200, "{preview}");
    assert_eq!(preview["sessions"], json!([]));
    let (st, _) = h
        .call(
            Method::POST,
            "/api/control/cli/purge",
            json!({"project":project,"dryRun":false,"ids":["not-previewed"]}),
        )
        .await;
    assert_eq!(st, 409);
    let (st, _) = h
        .call(
            Method::POST,
            "/api/control/cli/purge",
            json!({"project":project,"dryRun":false}),
        )
        .await;
    assert_eq!(st, 400);

    // ---- everything was audited ----
    let audit = h.get_json("/api/control/audit?limit=100").await;
    let actions: Vec<&str> = audit
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["action"].as_str())
        .collect();
    for expected in [
        "settings.write",
        "mcp.add",
        "secret.reveal",
        "mcp.toggle",
        "mcp.reconnect",
        "mcp.remove",
        "plugin.install",
        "file.create",
        "file.write",
        "policy.remote",
        "workspace.trust",
    ] {
        assert!(
            actions.contains(&expected),
            "missing audit entry {expected}: {actions:?}"
        );
    }
    h.server.shutdown.notify_waiters();
    let _ = tokio::time::timeout(Duration::from_secs(30), h.server.handle).await;
}

/// The access policy in front of every route (`policy.rs`). Only rules that hold whatever
/// `view_only_allows` decides for chatting are asserted here.
#[tokio::test(flavor = "multi_thread")]
async fn access_policy() {
    use reqwest::Method;
    let mut h = start().await;
    h.login().await;
    let shell =
        json!({"kind": "shell", "cwd": h.project.display().to_string(), "cols": 80, "rows": 24});
    let code_of =
        async |r: reqwest::Response| r.json::<Value>().await.unwrap()["error"]["code"].clone();

    for method in [Method::GET, Method::POST] {
        let r = h
            .remote(method, "/api/control/updates", json!({"action":"check"}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 403);
        assert_eq!(code_of(r).await, "mac_only");
    }
    // Mac only, whatever the policy: the Finder picker and Bypass mode (fork used to skip it).
    let r = h
        .remote(Method::POST, "/api/fs/choose-folder", json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert_eq!(code_of(r).await, "mac_only");
    let r = h
        .remote(
            Method::POST,
            &format!("/api/sessions/{}/fork", uuid::Uuid::new_v4()),
            json!({"options": {"permissionMode": "bypassPermissions"}}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert_eq!(code_of(r).await, "mac_only");

    // Full control: a remote device may open a terminal.
    let r = h
        .remote(Method::POST, "/api/terminals", shell.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let term = r.json::<Value>().await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    h.call(
        Method::DELETE,
        &format!("/api/terminals/{term}"),
        Value::Null,
    )
    .await;

    // View only: no shell, no setup, no devices — on every route that does those things,
    // including the ones that used to have no check at all.
    let (st, _) = h
        .call(
            Method::PUT,
            "/api/control/remote-policy",
            json!({"policy": "view"}),
        )
        .await;
    assert_eq!(st, 204);
    let me: Value = h
        .remote(Method::GET, "/api/auth/me", Value::Null)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(me["viewOnly"], true);
    let can: Vec<&str> = me["can"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    // Watch and stop, nothing more.
    assert_eq!(can, vec!["read", "stop"]);
    let r = h
        .remote(
            Method::POST,
            "/api/sessions/no-such-session/stop",
            json!({}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 204, "stopping is allowed");
    let team = json!({"lead":"astra", "limit":2, "workers":[], "shareMentions":true});
    for (method, path, body) in [
        (
            Method::POST,
            "/api/sessions",
            json!({"cwd": h.project, "text":"review @note.md", "team":team}),
        ),
        (
            Method::POST,
            "/api/sessions/no-such-session/messages",
            json!({"text":"review @note.md", "team":team}),
        ),
        (
            Method::POST,
            "/api/sessions/no-such-session/fork",
            json!({"text":"review @note.md", "team":team}),
        ),
        (
            Method::POST,
            "/api/sessions/no-such-session/team-rating",
            json!({"turnId":"turn", "messageId":"reply", "model":"gemini-4-neon-xhigh", "helpful":true}),
        ),
        (
            Method::POST,
            "/api/sessions",
            json!({"cwd": h.project.display().to_string(), "text": "hi"}),
        ),
        (
            Method::PATCH,
            "/api/sessions/no-such-session",
            json!({"archived": true}),
        ),
    ] {
        let r = h.remote(method.clone(), path, body).send().await.unwrap();
        assert_eq!(r.status(), 403, "{method} {path}");
        assert_eq!(code_of(r).await, "view_only", "{method} {path}");
    }
    for (method, path, body) in [
        (Method::POST, "/api/terminals", shell.clone()),
        (
            Method::POST,
            "/api/auth/approve",
            json!({"code": "ABC-DEF"}),
        ),
        (Method::POST, "/api/system/reload-env", json!({})),
        (
            Method::PATCH,
            "/api/control/settings/user",
            json!({"ops": [{"op": "set", "path": "/model", "value": "opus"}]}),
        ),
        (
            Method::GET,
            "/api/control/mcp/x/secret?field=env&key=K",
            Value::Null,
        ),
    ] {
        let r = h.remote(method.clone(), path, body).send().await.unwrap();
        assert_eq!(r.status(), 403, "{method} {path}");
        assert_eq!(code_of(r).await, "view_only", "{method} {path}");
    }
    assert_eq!(
        h.remote(Method::GET, "/api/sessions", Value::Null)
            .send()
            .await
            .unwrap()
            .status(),
        200,
        "reading is allowed"
    );
    let policy = h.get_json("/api/control/remote-policy").await;
    assert_eq!(policy["policy"], "view");
    assert_eq!(policy["viewOnlyAllows"], json!(["read", "stop"]));

    // The Mac itself is never limited by the remote policy.
    let me = h.get_json("/api/auth/me").await;
    assert_eq!(me["viewOnly"], false);
    assert_eq!(me["can"].as_array().unwrap().len(), 10);
    let (st, opened) = h.call(Method::POST, "/api/terminals", shell.clone()).await;
    assert_eq!(st, 200);
    h.call(
        Method::DELETE,
        &format!("/api/terminals/{}", opened["id"].as_str().unwrap()),
        Value::Null,
    )
    .await;

    // A device that signed in remotely stays remote, whatever Host it sends later.
    let code: Value = h
        .http
        .post(format!("{}/api/auth/code", h.base))
        .header(HOST, REMOTE_HOST)
        .header(ORIGIN, format!("https://{REMOTE_HOST}"))
        .json(&json!({"deviceName": "Phone"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let approved = request(
        &h.control,
        &ControlCmd::Approve {
            code: code["code"].as_str().unwrap().to_owned(),
        },
    )
    .await
    .unwrap();
    assert_eq!(approved["ok"], true);
    let poll = h
        .http
        .get(format!(
            "{}/api/auth/code/{}",
            h.base,
            code["id"].as_str().unwrap()
        ))
        .header(HOST, REMOTE_HOST)
        .send()
        .await
        .unwrap();
    let phone: Vec<String> = poll
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .map(|c| c.to_str().unwrap().split(';').next().unwrap().to_owned())
        .collect();
    let phone_csrf = phone
        .iter()
        .find_map(|c| c.strip_prefix("exui_csrf="))
        .unwrap()
        .to_owned();
    let r = h
        .http
        .post(format!("{}/api/terminals", h.base))
        .header(HOST, format!("localhost:{}", h.port))
        .header(ORIGIN, &h.origin)
        .header(COOKIE, phone.join("; "))
        .header("x-exui-csrf", phone_csrf)
        .json(&shell)
        .send()
        .await
        .unwrap();
    assert_eq!(
        r.status(),
        403,
        "Host: localhost doesn't make a phone local"
    );
    assert_eq!(code_of(r).await, "view_only");

    h.server.shutdown.notify_waiters();
    let _ = tokio::time::timeout(Duration::from_secs(30), h.server.handle).await;
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The doctor's compatibility verdict for an unrecorded Codex version.
async fn compat_check(h: &Harness) -> Value {
    let report = h.get_json("/api/system/doctor").await;
    report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "cli-version")
        .cloned()
        .expect("compatibility check present")
}

#[tokio::test(flavor = "multi_thread")]
async fn new_cli_versions_are_checked_automatically() {
    // A newer version that still answers like the recorded one: no warning.
    let mut h = start_with_env(&[("FAKE_CLAUDE_VERSION", "2.1.999")]).await;
    h.login().await;
    let check = compat_check(&h).await;
    assert_eq!(check["ok"], true, "{check}");
    assert!(
        check["detail"]
            .as_str()
            .unwrap()
            .contains("Checked 2.1.999 automatically"),
        "{check}"
    );
    // The verdict is remembered: the second report doesn't start another probe.
    let started = std::time::Instant::now();
    assert_eq!(compat_check(&h).await, check);
    assert!(started.elapsed() < Duration::from_secs(5));
    h.server.shutdown.notify_waiters();
    let _ = tokio::time::timeout(Duration::from_secs(30), h.server.handle).await;

    // A version whose hooks listing changed: named, so the user knows which page is affected.
    let mut h = start_with_env(&[
        ("FAKE_CLAUDE_VERSION", "2.1.998"),
        ("FAKE_CLAUDE_BREAK", "hooks"),
    ])
    .await;
    h.login().await;
    let check = compat_check(&h).await;
    assert_eq!(check["ok"], false, "{check}");
    assert_eq!(check["title"], "Some pages may not work");
    assert!(
        check["detail"].as_str().unwrap().contains("Hooks"),
        "{check}"
    );
    h.server.shutdown.notify_waiters();
    let _ = tokio::time::timeout(Duration::from_secs(30), h.server.handle).await;
}

/// Web Push: the key, subscribing (known push services only), the subscription per device.
#[tokio::test]
async fn push_subscriptions() {
    let mut h = start().await;
    h.login().await;
    let info = h.get_json("/api/push").await;
    let key = info["publicKey"].as_str().unwrap();
    assert_eq!(
        key.len(),
        87,
        "an uncompressed P-256 point, base64url: {key}"
    );
    assert_eq!(info["subscribed"], false);
    // The key stays the same across requests (it is generated once and stored).
    assert_eq!(h.get_json("/api/push").await["publicKey"], key);

    // A browser's subscription keys, made up for the test: a P-256 public key (65 bytes,
    // uncompressed) and a 16-byte auth secret.
    let (p256dh, auth) = browser_keys();
    let (p256dh, auth) = (p256dh.as_str(), auth.as_str());
    for endpoint in [
        "http://127.0.0.1:7700/api/sessions",
        "https://example.com/push",
        "https://web.push.apple.com.example.net/x",
    ] {
        let (st, _) = h
            .call(
                reqwest::Method::POST,
                "/api/push/subscription",
                json!({"endpoint": endpoint, "keys": {"p256dh": p256dh, "auth": auth}}),
            )
            .await;
        assert_eq!(st, 400, "must refuse {endpoint}");
    }
    let (st, _) = h
        .call(reqwest::Method::POST, "/api/push/subscription", json!({"endpoint": "https://web.push.apple.com/QGuQyavXutnMH", "keys": {"p256dh": p256dh, "auth": "short"}}))
        .await;
    assert_eq!(st, 400, "keys of the wrong size are refused");
    let (st, _) = h
        .call(reqwest::Method::POST, "/api/push/subscription", json!({"endpoint": "https://web.push.apple.com/QGuQyavXutnMH", "keys": {"p256dh": p256dh, "auth": auth}}))
        .await;
    assert_eq!(st, 204);
    assert_eq!(h.get_json("/api/push").await["subscribed"], true);
    let (st, _) = h
        .call(reqwest::Method::DELETE, "/api/push/subscription", json!({}))
        .await;
    assert_eq!(st, 204);
    assert_eq!(h.get_json("/api/push").await["subscribed"], false);
}

/// "Try N ways": worktrees per attempt, their changes, keeping one into the working tree.
#[tokio::test(flavor = "multi_thread")]
async fn try_several_ways() {
    use reqwest::Method;
    let mut h = start().await;
    h.login().await;
    let project = h.project.clone();
    let git = |args: &[&str]| {
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(args)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    };
    let start = |count: usize| json!({"cwd": project.display().to_string(), "text": "please write it", "count": count, "trustFolder": true});

    // Not a repository: refused, saying why.
    let (st, body) = h.call(Method::POST, "/api/attempts", start(2)).await;
    assert_eq!(st, 400, "{body}");
    assert!(
        body["error"]["message"].as_str().unwrap().contains("git"),
        "{body}"
    );
    git(&["init", "-q"]);
    std::fs::write(project.join("README.md"), "hi\n").unwrap();
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-qm",
        "init",
    ]);
    let (st, _) = h.call(Method::POST, "/api/attempts", start(5)).await;
    assert_eq!(st, 400, "at most 4 ways");

    let (st, group) = h.call(Method::POST, "/api/attempts", start(2)).await;
    assert_eq!(st, 200, "{group}");
    let id = group["id"].as_str().unwrap().to_owned();
    assert_eq!(group["attempts"].as_array().unwrap().len(), 2);
    assert_eq!(group["attempts"][1]["style"], "Minimal");

    // Each attempt edits its own copy (pre-approved there), so both show a change.
    wait_for("both attempts to write", async || {
        let g = h.get_json(&format!("/api/attempts/{id}")).await;
        g["attempts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["files"][0]["path"] == "fake-output.txt")
    })
    .await;
    let diff = h.get_json(&format!("/api/attempts/{id}/2/diff")).await;
    let diff = diff["diff"].as_str().unwrap();
    assert!(diff.contains("+Prefer the smallest change"), "{diff}");
    assert!(
        !project.join("fake-output.txt").exists(),
        "your tree is untouched until you keep one"
    );

    // Keep the second one once it's done: applied to the working tree, uncommitted.
    wait_for("attempt 2 to be kept", async || {
        h.call(
            Method::POST,
            &format!("/api/attempts/{id}/2/keep"),
            json!({}),
        )
        .await
        .0 == 204
    })
    .await;
    let kept = std::fs::read_to_string(project.join("fake-output.txt")).unwrap();
    assert!(kept.contains("Prefer the smallest change"), "{kept}");
    let g = h.get_json(&format!("/api/attempts/{id}")).await;
    assert_eq!(g["status"], "kept");
    assert_eq!(g["kept"], 2);
    for a in g["attempts"].as_array().unwrap() {
        assert!(
            !std::path::Path::new(a["worktree"].as_str().unwrap()).exists(),
            "{a}"
        );
    }
    let branches = std::process::Command::new("git")
        .arg("-C")
        .arg(&project)
        .args(["branch", "--list", "exui/*"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&branches.stdout).trim().is_empty());
    // Their sessions leave the sidebar (archived), since their folders are gone.
    let attempt_ids: Vec<String> = g["attempts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["sessionId"].as_str().unwrap().to_owned())
        .collect();
    wait_for("the attempts' sessions to be archived", async || {
        let archived = h.get_json("/api/sessions?archived=true").await;
        let ids: Vec<&str> = archived
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|s| s["sessionId"].as_str())
            .collect();
        attempt_ids.iter().all(|a| ids.contains(&a.as_str()))
    })
    .await;
    let listed = h.get_json("/api/sessions").await;
    assert!(
        listed
            .as_array()
            .unwrap()
            .iter()
            .all(|s| !attempt_ids.iter().any(|a| s["sessionId"] == a.as_str())),
        "not in the sidebar list: {listed}"
    );
    // Kept once: a second keep or a discard changes nothing.
    let (st, _) = h
        .call(
            Method::POST,
            &format!("/api/attempts/{id}/1/keep"),
            json!({}),
        )
        .await;
    assert_eq!(st, 409);
    let (st, _) = h
        .call(Method::DELETE, &format!("/api/attempts/{id}"), Value::Null)
        .await;
    assert_eq!(st, 204);
}

/// Fresh base64url subscription keys, as a browser would send them.
fn browser_keys() -> (String, String) {
    use base64::Engine as _;
    use ring::rand::{SecureRandom, SystemRandom};
    let rng = SystemRandom::new();
    let key =
        ring::agreement::EphemeralPrivateKey::generate(&ring::agreement::ECDH_P256, &rng).unwrap();
    let public = key.compute_public_key().unwrap();
    let mut auth = [0u8; 16];
    rng.fill(&mut auth).unwrap();
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    (b64.encode(public.as_ref()), b64.encode(auth))
}

#[tokio::test(flavor = "multi_thread")]
async fn codex_quota_requires_login_and_clears_connected_tabs_on_logout() {
    let mut h = start().await;
    let path = "/api/control/usage";
    assert_eq!(h.get(path).send().await.unwrap().status(), 401);
    h.login().await;
    let mut ws = h.ws().await;
    ws.until("hello", |v| v["type"] == "hello").await;
    let usage = h.get_json(path).await;
    assert_eq!(usage["rate_limits"]["primary"]["utilization"], 42);
    assert_eq!(usage, h.get_json(path).await);
    assert_eq!(
        h.post("/api/control/account/logout", json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    let cleared = ws.until("global usage", |v| v["type"] == "usage").await;
    assert_eq!(cleared["usage"]["rate_limits_available"], false);
    assert!(cleared["usage"]["observedAt"].as_i64() > usage["observedAt"].as_i64());
    drop(ws);
    h.server.shutdown.notify_waiters();
    let _ = tokio::time::timeout(Duration::from_secs(30), h.server.handle).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn project_team_memory_enforces_trust_consent_and_revision() {
    use reqwest::Method;
    let mut h = start().await;
    let cwd = h.project.display().to_string();
    let path = format!("/api/control/team-memory?project={}", urlencode(&cwd));
    assert_eq!(h.get(&path).send().await.unwrap().status(), 401);
    h.login().await;
    assert_eq!(h.get(&path).send().await.unwrap().status(), 403);
    assert_eq!(
        h.call(Method::POST, "/api/workspaces", json!({"path":cwd}))
            .await
            .0,
        200
    );
    assert_eq!(h.get(&path).send().await.unwrap().status(), 409);
    assert_eq!(
        h.call(
            Method::PATCH,
            "/api/workspaces",
            json!({"path":cwd,"trusted":true})
        )
        .await
        .0,
        204
    );
    let old = h.get_json(&path).await;
    let scope = old["scope"].as_str().unwrap();
    assert!(!scope.is_empty());
    assert_eq!(
        old,
        json!({"scope":scope,"chatgpt":false,"antigravity":false,"revision":0,"entries":[]})
    );
    std::fs::write(h.project.join("approved.rs"), "fn demo() {}").unwrap();
    let request = json!({"action":"preview","anchor":"approved.rs","expectedRevision":0});
    assert_eq!(h.call(Method::POST, &path, request.clone()).await.0, 409);
    assert_eq!(
        h.call(
            Method::POST,
            &format!("{path}&scope=other"),
            request.clone()
        )
        .await
        .0,
        409
    );
    let path = format!("{path}&scope={}", urlencode(scope));
    let (status, preview) = h.call(Method::POST, &path, request.clone()).await;
    assert_eq!(status, 200, "{preview}");
    assert_eq!(preview["text"], "fn demo() {}");
    let save = json!({"action":"save","text":"Approved feature","anchor":"approved.rs",
        "includeSource":true,"sourceDigest":preview["digest"],"expectedRevision":0});
    std::fs::write(h.project.join("approved.rs"), "fn changed() {}").unwrap();
    assert_eq!(h.call(Method::POST, &path, save.clone()).await.0, 400);
    std::fs::write(h.project.join("approved.rs"), "fn demo() {}").unwrap();
    let (status, saved) = h.call(Method::POST, &path, save.clone()).await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(saved["entries"][0]["status"], "current");
    assert_eq!(saved["entries"][0]["includeSource"], true);
    assert!(!saved.to_string().contains("fn demo"));
    assert_eq!(saved["revision"], 1);
    assert_eq!(h.get_json(&path).await, saved);
    assert_eq!(h.call(Method::POST, &path, save).await.0, 409);
    assert_eq!(
        h.call(
            Method::POST,
            &path,
            json!({"action":"policy","chatgpt":true,"antigravity":true,"expectedRevision":1})
        )
        .await
        .0,
        200
    );
    let current = h.get_json(&path).await;
    assert_eq!(current["chatgpt"], true);
    assert_eq!(current["antigravity"], true);
    assert_eq!(
        h.call(
            Method::POST,
            &path,
            json!({"action":"save","text":"x".repeat(32768),"expectedRevision":2})
        )
        .await
        .0,
        413
    );
    assert_eq!(
        h.call(
            Method::PUT,
            "/api/control/remote-policy",
            json!({"policy":"view"})
        )
        .await
        .0,
        204
    );
    assert_eq!(
        h.remote(Method::GET, &path, Value::Null)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        h.remote(Method::POST, &path, request)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    std::fs::remove_file(h.project.join("approved.rs")).unwrap();
    assert_eq!(h.get_json(&path).await["entries"][0]["status"], "stale");
    let delete = json!({"action":"delete","expectedRevision":2,"id":saved["entries"][0]["id"]});
    assert_eq!(h.call(Method::POST, &path, delete).await.0, 200);
    assert_eq!(h.get_json(&path).await["entries"], json!([]));
    assert_eq!(
        h.call(
            Method::PATCH,
            "/api/workspaces",
            json!({"path":cwd,"trusted":false})
        )
        .await
        .0,
        204
    );
    assert_eq!(h.get(&path).send().await.unwrap().status(), 409);
    h.server.shutdown.notify_waiters();
    let _ = tokio::time::timeout(Duration::from_secs(30), h.server.handle).await;
}
