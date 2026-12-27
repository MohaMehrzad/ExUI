//! Short-lived, bounded Codex app-server probes. No conversation, prompt, turn, or
//! automatic approval is created. Only the OAuth flow holds a child past its reply.
mod oauth;
pub use oauth::LoginAccess;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::sync::{Semaphore, watch};
use tokio_util::codec::{FramedRead, LinesCodec};

use super::cli::{CliRunner, args};
use super::usage::UsageFeed;
use crate::claude::SessionManager;

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_LINE: usize = 32 * 1024 * 1024;
type Reader = FramedRead<ChildStdout, LinesCodec>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeKind {
    Config,
    Mcp,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum ProbeError {
    #[error("Codex couldn't start: {0}")]
    Start(String),
    #[error("{0}")]
    Cli(String),
    #[error("Codex does not support {0}.")]
    Unsupported(String),
    #[error("Invalid {0} response.")]
    InvalidShape(String),
    #[error("Codex didn't answer in time.")]
    Timeout,
    #[error("Codex stopped unexpectedly.")]
    Exited,
}

pub struct Connection {
    child: Child,
    input: ChildStdin,
    lines: Reader,
    next_id: u64,
    early_logins: Vec<Option<String>>,
}

impl Connection {
    async fn initialize(mut cmd: tokio::process::Command) -> Result<Self, ProbeError> {
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| ProbeError::Start(e.to_string()))?;
        let input = child.stdin.take().ok_or(ProbeError::Exited)?;
        let stdout = child.stdout.take().ok_or(ProbeError::Exited)?;
        let mut conn = Self {
            child,
            input,
            lines: FramedRead::new(stdout, LinesCodec::new_with_max_length(MAX_LINE)),
            next_id: 0,
            early_logins: Vec::new(),
        };
        conn.call(
            "initialize",
            json!({
                "clientInfo": {"name":"exui","version":env!("CARGO_PKG_VERSION")},
                "capabilities":{"experimentalApi":true}
            }),
        )
        .await?;
        conn.write(json!({"method":"initialized"})).await?;
        Ok(conn)
    }

    async fn write(&mut self, frame: Value) -> Result<(), ProbeError> {
        self.input
            .write_all(format!("{frame}\n").as_bytes())
            .await
            .map_err(|_| ProbeError::Exited)
    }

    async fn read(&mut self) -> Result<Value, ProbeError> {
        let line = self
            .lines
            .next()
            .await
            .ok_or(ProbeError::Exited)?
            .map_err(|_| ProbeError::Cli("Invalid or oversized Codex response.".into()))?;
        serde_json::from_str(&line).map_err(|_| ProbeError::Cli("Invalid Codex response.".into()))
    }

    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value, ProbeError> {
        self.next_id += 1;
        self.early_logins.clear();
        self.write(json!({"id":self.next_id,"method":method,"params":params}))
            .await?;
        loop {
            let frame = self.read().await?;
            if method == "mcpServer/oauth/login"
                && frame["method"] == "mcpServer/oauthLogin/completed"
                && frame["params"]["name"] == params["name"]
            {
                // The matching notification may precede the reply and be
                // followed by unrelated callbacks for the same server.
                let token = frame["params"]["loginId"].as_str();
                if token.is_some_and(|s| s.len() > 512) || self.early_logins.len() >= 64 {
                    return Err(ProbeError::InvalidShape(method.to_owned()));
                }
                self.early_logins.push(token.map(str::to_owned));
                continue;
            }
            if frame.get("method").is_some() {
                if let Some(id) = frame.get("id") {
                    self.write(json!({"id":id,"error":{"code":-32601,"message":"No interactive requests in a management probe"}})).await?;
                }
                continue;
            }
            if frame["id"] != self.next_id {
                continue;
            }
            if frame["error"]["code"] == -32601 {
                return Err(ProbeError::Unsupported(method.to_owned()));
            }
            if !frame["error"].is_null() {
                return Err(ProbeError::Cli(format!(
                    "Codex rejected {method} ({}).",
                    frame["error"]["code"]
                )));
            }
            return frame
                .get("result")
                .cloned()
                .ok_or_else(|| ProbeError::Cli(format!("Missing result from {method}.")));
        }
    }

    async fn list(&mut self, method: &str, mut params: Value) -> Result<Value, ProbeError> {
        let mut data = Vec::new();
        for _ in 0..100 {
            let page = self.call(method, params.clone()).await?;
            data.extend(
                page["data"]
                    .as_array()
                    .ok_or_else(|| ProbeError::InvalidShape(method.to_owned()))?
                    .iter()
                    .cloned(),
            );
            let Some(cursor) = page["nextCursor"].as_str().filter(|s| !s.is_empty()) else {
                return Ok(json!({"data":data}));
            };
            params["cursor"] = json!(cursor);
        }
        Err(ProbeError::Cli(format!("Too many pages from {method}.")))
    }

    async fn close(mut self) {
        drop(self.input);
        if tokio::time::timeout(Duration::from_secs(1), self.child.wait())
            .await
            .is_err()
        {
            let _ = self.child.kill().await;
        }
    }
}

#[derive(Clone)]
pub struct ProbeManager {
    pub(crate) cli: CliRunner,
    slots: Arc<Semaphore>,
    logins: oauth::Logins,
    login_slots: Arc<Semaphore>,
    usage: Arc<UsageFeed>,
    shutdown: watch::Sender<bool>,
    neutral_cwd: PathBuf,
}

impl ProbeManager {
    pub fn new(sessions: SessionManager, neutral_cwd: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&neutral_cwd);
        Self {
            usage: sessions.usage.clone(),
            cli: CliRunner::new(sessions),
            slots: Arc::new(Semaphore::new(4)),
            logins: oauth::Logins::default(),
            login_slots: Arc::new(Semaphore::new(oauth::MAX_LOGINS)),
            shutdown: watch::channel(false).0,
            neutral_cwd,
        }
    }

    pub fn neutral_cwd(&self) -> &Path {
        &self.neutral_cwd
    }
    pub fn cwd_for(&self, project: Option<&Path>) -> PathBuf {
        project
            .filter(|p| p.is_dir())
            .unwrap_or(&self.neutral_cwd)
            .to_owned()
    }

    async fn connect(&self, cwd: &Path, home: Option<&Path>) -> Result<Connection, ProbeError> {
        let mut cmd = self
            .cli
            .command(&args(["app-server", "--stdio"]), cwd)
            .map_err(|e| ProbeError::Start(e.to_string()))?;
        if let Some(path) = home {
            cmd.env("CODEX_HOME", path);
        }
        Connection::initialize(cmd).await
    }

    pub async fn rpc(
        &self,
        cwd: &Path,
        method: &str,
        params: Value,
        home: Option<&Path>,
    ) -> Result<Value, ProbeError> {
        if method == "mcpServer/oauth/login" {
            return self
                .start_login(cwd, LoginAccess::local(), String::new(), params, home)
                .await;
        }
        let mut cancelled = self.shutdown.subscribe();
        let work = async {
            let _permit = self
                .slots
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| ProbeError::Exited)?;
            let mut conn = self.connect(cwd, home).await?;
            let result = match method {
                "model/list" | "mcpServerStatus/list" => conn.list(method, params).await,
                _ => conn.call(method, params).await,
            };
            conn.close().await;
            result
        };
        tokio::select! {
            _=cancelled.wait_for(|stop| *stop)=>Err(ProbeError::Exited),
            result=tokio::time::timeout(TIMEOUT,work)=>result.map_err(|_|ProbeError::Timeout)?
        }
    }

    pub async fn request(
        &self,
        cwd: &Path,
        _kind: ProbeKind,
        subtype: &str,
        _body: Value,
    ) -> Result<Value, ProbeError> {
        let rpc = |method, params| self.rpc(cwd, method, params, None);
        Ok(match subtype {
            "get_settings" | "list_permission_rules" | "get_context_usage" => {
                let raw = rpc("config/read", json!({"includeLayers":true,"cwd":cwd})).await?;
                if !raw["config"].is_object() {
                    return Err(ProbeError::Cli("Missing Codex configuration.".into()));
                }
                let mut effective = raw["config"].clone();
                if let Some(map) = effective.as_object_mut() {
                    map.retain(|_, v| !v.is_null());
                }
                let sources: Vec<Value> = array(&raw["layers"])
                    .iter()
                    .filter(|l| l["disabledReason"].is_null())
                    .map(|layer| {
                        let source = match layer["name"]["type"].as_str() {
                            Some("user") => "userSettings",
                            Some("project") => "projectSettings",
                            Some("sessionFlags") => "session",
                            _ => "policySettings",
                        };
                        json!({"source":source,"settings":layer["config"]})
                    })
                    .collect();
                match subtype {
                    "list_permission_rules" => {
                        json!({"state":{"approvalPolicy":effective["approval_policy"],"sandboxMode":effective["sandbox_mode"]}})
                    }
                    "get_context_usage" => {
                        json!({"contextWindow":effective["model_context_window"],"model":effective["model"]})
                    }
                    _ => json!({"effective":effective,"sources":sources}),
                }
            }
            "get_hooks_listing" => {
                let raw = rpc("hooks/list", json!({"cwds":[cwd]})).await?;
                let hooks:Vec<_>=array(&raw["data"]).iter().flat_map(|entry|array(&entry["hooks"])).map(|h|json!({
                    "event":h["eventName"],"matcher":h["matcher"].as_str().unwrap_or(""),"source":h["source"],
                    "sourceLabel":h["sourcePath"],"type":h["handlerType"],"commandText":h["command"],
                    "displayText":h["command"].as_str().or_else(||h["tool"].as_str()).unwrap_or(""),
                    "timeout":h["timeoutSec"],"enabled":h["enabled"],"trustStatus":h["trustStatus"]
                })).collect();
                json!({"hooks":hooks,"events":[],"errors":raw["data"][0]["errors"],"warnings":raw["data"][0]["warnings"]})
            }
            "list_models" => {
                let list = rpc("model/list", json!({"limit":100})).await?;
                let mut catalog = json!({"models":models(&list)});
                if let Ok(settings) =
                    rpc("config/read", json!({"includeLayers":false,"cwd":cwd})).await
                    && let Some(model) = settings["config"]["model"].as_str()
                {
                    catalog["configuredModel"] = json!(model);
                }
                catalog
            }
            "get_status" => rpc("account/read", json!({"refreshToken":false})).await?,
            "get_usage" => {
                self.usage
                    .read(rpc(
                        "account/rateLimits/read",
                        json!({"excludeResetCreditDetails":true}),
                    ))
                    .await
            }
            "reload_skills" => {
                let response = rpc("skills/list", json!({"cwds":[cwd]})).await?;
                json!({"skills":response["data"][0]["skills"],"errors":response["data"][0]["errors"]})
            }
            _ => {
                return Err(ProbeError::Cli(
                    "Unsupported Codex management request.".into(),
                ));
            }
        })
    }

    pub async fn capabilities(&self, cwd: &Path) -> Result<Value, ProbeError> {
        let catalog = self
            .request(cwd, ProbeKind::Config, "list_models", json!({}))
            .await?;
        let skills = self
            .request(cwd, ProbeKind::Config, "reload_skills", json!({}))
            .await?;
        let commands: Vec<_> = array(&skills["skills"])
            .iter()
            .filter(|s| s["enabled"] == true)
            .map(|s| json!({"name":s["name"],"description":s["description"]}))
            .collect();
        Ok(json!({"models":catalog["models"],"commands":commands}))
    }

    pub fn subscribe_usage(&self) -> watch::Receiver<Value> {
        self.usage.subscribe()
    }

    pub fn clear_account_usage(&self) {
        self.usage.clear();
    }

    // Each config read creates a new process, so config changes never need a cache flush.
    pub async fn invalidate(&self, _cwd: Option<&Path>) {}
    pub async fn shutdown(&self) {
        self.slots.close();
        self.shutdown.send_replace(true);
        // Hold the callback slots through close/reap. A shutdown signal alone
        // does not establish that the children have exited.
        if let Ok(_all) = self
            .login_slots
            .acquire_many(oauth::MAX_LOGINS as u32)
            .await
        {
            self.login_slots.close();
        }
    }
}

pub(crate) fn array(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

pub(crate) fn models(v: &Value) -> Vec<Value> {
    array(&v["data"])
        .iter()
        .filter(|m| m["hidden"] != true && m["model"].is_string())
        .map(|m| {
            let efforts: Vec<_> = array(&m["supportedReasoningEfforts"])
                .iter()
                .filter_map(|e| e["reasoningEffort"].as_str())
                .filter(|e| crate::claude::valid_effort_id(e))
                .collect();
            json!({
                "value": m["model"], "resolvedModel": m["model"],
                "displayName": m["displayName"], "description": m["description"],
                "supportsEffort": !efforts.is_empty(), "supportedEffortLevels": efforts,
                "isDefault": m["isDefault"], "defaultReasoningEffort": m["defaultReasoningEffort"],
                "supportsFastMode": array(&m["serviceTiers"]).iter().any(|v| v["id"] == "fast")
            })
        })
        .collect()
}
