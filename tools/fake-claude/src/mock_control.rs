//! Isolated Codex app-server management responses for end-to-end testing.
use serde_json::{Value, json};
use std::io::BufRead;

pub fn run(args: &[String]) -> bool {
    let args_ref: Vec<_> = args.iter().map(String::as_str).collect();
    match args_ref.as_slice() {
        ["plugin", action @ ("add" | "remove"), ..] => {
            let mut alias = args.to_owned();
            alias[1] = if *action == "add" {
                "install".into()
            } else {
                "uninstall".into()
            };
            std::process::exit(super::manage::subcommand(&alias).unwrap_or(1))
        }
        ["execpolicy", "check", "--rules", "check.rules", ..] => {
            let rules = std::fs::read_to_string("check.rules").expect("candidate rules");
            if rules.contains("invalid") {
                std::process::exit(1);
            }
            super::emit(&json!({"matchedRules":[]}));
        }
        ["app-server", "--print-startup-config"] => {
            let text = config();
            let data: Value = toml_edit::de::from_str(&text).expect("valid test TOML");
            if let Some(i) = text.lines().position(|line| {
                line.contains("model_context_window") && !data["model_context_window"].is_number()
            }) {
                super::emit(&json!({"error":{"data":{"line":i+1}}}));
                std::process::exit(1);
            }
            super::emit(&json!({"appServerVersion":"0.179.0"}));
        }
        ["app-server", "--stdio"] => {
            let mut slow_exit = false;
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                let Ok(frame) = serde_json::from_str::<Value>(&line) else {
                    break;
                };
                let Some(id) = frame.get("id") else { continue };
                let payload = match frame["method"].as_str().unwrap_or_default() {
                    "initialize" => json!({"userAgent":"exui/0.179.0"}),
                    "config/read" => {
                        let config: Value =
                            toml_edit::de::from_str(&config()).expect("valid test TOML");
                        let mut effective = config.clone();
                        let mut layers = vec![json!({"name":{"type":"user"},"config":config})];
                        if let Ok(text) = std::fs::read_to_string(".codex/config.toml") {
                            let project: Value =
                                toml_edit::de::from_str(&text).expect("valid project TOML");
                            if let (Some(dst), Some(add)) =
                                (effective.as_object_mut(), project.as_object())
                            {
                                dst.extend(add.clone());
                            }
                            layers.push(json!({"name":{"type":"project"},"config":project}));
                        }
                        json!({"config":effective,"layers":layers})
                    }
                    "account/read"
                        if std::env::var("FAKE_CLAUDE_BREAK").as_deref()
                            == Ok("temporary-account") =>
                    {
                        let home = std::path::PathBuf::from(
                            std::env::var_os("CODEX_HOME").expect("sandbox CODEX_HOME"),
                        );
                        if !home.join("recovered").is_file() {
                            super::emit(
                                &json!({"id":id,"error":{"code":-32000,"message":"temporary failure"}}),
                            );
                            continue;
                        }
                        json!({"requiresOpenaiAuth":true})
                    }
                    "account/read" if !super::manage::logged_in() => {
                        json!({"account":null,"requiresOpenaiAuth":true})
                    }
                    "account/rateLimits/read" if !super::manage::logged_in() => {
                        json!({"rateLimits":null})
                    }
                    "account/read" => {
                        json!({"account":{"type":"chatgpt","planType":"plus"},"requiresOpenaiAuth":true})
                    }
                    "account/rateLimits/read" => {
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .expect("test clock after Unix epoch")
                            .as_secs();
                        // At this pace the short window runs out, but the weekly one resets first.
                        json!({"rateLimits":{
                            "limitId":"codex","planType":"plus",
                            "primary":{"usedPercent":42,"windowDurationMins":300,"resetsAt":now + 4 * 3600},
                            "secondary":{"usedPercent":35,"windowDurationMins":10080,"resetsAt":now + 2 * 86400}
                        }})
                    }
                    "model/list"
                        if std::env::var("FAKE_CLAUDE_BREAK").as_deref() == Ok("models") =>
                    {
                        json!({"models":[]})
                    }
                    "model/list" => {
                        let basic = ["low", "medium", "high"];
                        json!({"data": [
                            model("gpt-5", &basic),
                            model("gpt-5-mini", &basic),
                            model("gpt-5-codex", &basic),
                            model("gpt-6.3-astra", &["low", "medium", "high", "xhigh", "max", "ultra", "persistent"]),
                            model("gpt-6.2-sol", &["low", "medium", "high", "xhigh", "max", "ultra"]),
                            model("gpt-6-luna", &["low", "medium", "high", "xhigh", "max"]),
                        ]})
                    }
                    "hooks/list"
                        if std::env::var("FAKE_CLAUDE_BREAK").as_deref() == Ok("hooks") =>
                    {
                        json!({"hooks":[]})
                    }
                    "hooks/list" => json!({"data":[{"hooks":[],"warnings":[],"errors":[]}]}),
                    "skills/list" => json!({"data":[{"skills":[]}]}),
                    "mcpServer/oauth/login" => {
                        let name = &frame["params"]["name"];
                        slow_exit = name.as_str().is_some_and(|n| n.starts_with("slow-"));
                        let login = if name == "legacy" {
                            Value::Null
                        } else {
                            json!("sample-id")
                        };
                        if name == "early" {
                            super::emit(
                                &json!({"method":"mcpServer/oauthLogin/completed","params":{"name":name,"loginId":login,"success":true}}),
                            );
                            // A late frame from an older attempt can precede this reply too.
                            super::emit(
                                &json!({"method":"mcpServer/oauthLogin/completed","params":{"name":name,"loginId":"older","success":true}}),
                            );
                        }
                        let url = if name == "invalid-link" {
                            "file:///invalid".to_owned()
                        } else {
                            format!("https://example.invalid/{}", std::process::id())
                        };
                        super::emit(
                            &json!({"id":id,"result":{"authorizationUrl":url,"loginId":login}}),
                        );
                        // Neither an old callback nor another server should release this flow.
                        for (server, token) in [
                            (name.clone(), json!("different")),
                            (json!("other"), login.clone()),
                        ] {
                            if !login.is_null() {
                                super::emit(
                                    &json!({"method":"mcpServer/oauthLogin/completed","params":{"name":server,"loginId":token,"success":true}}),
                                );
                            }
                        }
                        if name == "completed" || name == "legacy" {
                            super::emit(
                                &json!({"method":"mcpServer/oauthLogin/completed","params":{"name":name,"loginId":login,"success":true}}),
                            );
                        }
                        continue;
                    }
                    "mcpServerStatus/list" => {
                        let cfg = config();
                        if cfg.contains("fail-now") {
                            json!({"data":[{"name":"broken","toolsError":"Could not start server"}]})
                        } else if cfg.contains("/bin/cat") {
                            json!({"data":[{"name":"echo","tools":{"read":{"name":"read"},"write":{"name":"write"}},"authStatus":"unsupported"}]})
                        } else {
                            json!({"data":[]})
                        }
                    }
                    "thread/archive" | "thread/unarchive" | "config/mcpServer/reload" => json!({}),
                    _ => {
                        super::emit(&json!({"id":id,"error":{"code":-32601}}));
                        continue;
                    }
                };
                super::emit(&json!({"id":id,"result":payload}));
            }
            if slow_exit {
                std::thread::sleep(std::time::Duration::from_millis(550));
            }
        }
        _ => return false,
    }
    true
}

fn model(name: &str, efforts: &[&str]) -> Value {
    let supported: Vec<_> = efforts
        .iter()
        .map(|v| json!({"reasoningEffort": v}))
        .collect();
    json!({
        "model": name,
        "displayName": name,
        "isDefault": name == "gpt-5",
        "supportedReasoningEfforts": supported,
    })
}

fn config() -> String {
    std::env::var_os("CODEX_HOME")
        .and_then(|dir| {
            std::fs::read_to_string(std::path::Path::new(&dir).join("config.toml")).ok()
        })
        .unwrap_or_default()
}
