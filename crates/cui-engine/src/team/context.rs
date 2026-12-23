//! Additional source material must come from the user's explicit @mentions.
//! Model output can never select a path. There is no recursive project upload.
use super::{TeamRun, clipped};
use serde_json::{Value, json};
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

const MAX_FILES: usize = 4;
const FILE_BYTES: u64 = 16 * 1024;
const REQUEST_BYTES: usize = 48 * 1024;

pub(super) fn source(cwd: &Path, name: &str) -> Option<String> {
    let rel = Path::new(name);
    if name.is_empty()
        || name.len() > 512
        || !super::memory::safe_text(name)
        || name.contains(char::is_control)
        || name.contains('\\')
        || rel.components().any(
            |part| !matches!(part,Component::Normal(s) if !s.as_encoded_bytes().starts_with(b".")),
        )
    {
        return None;
    }
    let lower = name.to_lowercase();
    if [
        "secret",
        "credential",
        "password",
        "private_key",
        "api_key",
        "access_token",
        "oauth",
        "id_rsa",
        "id_ed25519",
    ]
    .iter()
    .any(|s| lower.contains(s))
    {
        return None;
    }
    let ext = rel.extension()?.to_str()?.to_lowercase();
    if !matches!(
        ext.as_str(),
        "md" | "txt"
            | "rs"
            | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "mjs"
            | "css"
            | "scss"
            | "html"
            | "vue"
            | "svelte"
            | "py"
            | "go"
            | "java"
            | "swift"
            | "kt"
            | "rb"
            | "c"
            | "h"
            | "cpp"
            | "hpp"
            | "cs"
            | "sql"
            | "toml"
            | "json"
            | "yaml"
            | "yml"
            | "sh"
            | "php"
    ) {
        return None;
    }
    let path = cwd.join(rel);
    if path.canonicalize().ok()? != path || !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    // macOS O_NOFOLLOW_ANY rejects symlinks in any component, including a
    // directory swapped between the canonicalization and open.
    #[cfg(target_os = "macos")]
    let flags = libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK;
    #[cfg(not(target_os = "macos"))]
    let flags = libc::O_NOFOLLOW | libc::O_NONBLOCK;
    let file = File::options()
        .read(true)
        .custom_flags(flags)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.nlink() != 1 || meta.len() > FILE_BYTES {
        return None;
    }
    let mut body = String::new();
    file.take(FILE_BYTES + 1).read_to_string(&mut body).ok()?;
    if body.len() as u64 > FILE_BYTES || body.contains('\0') || body.contains("PRIVATE KEY-----") {
        return None;
    }
    super::memory::safe_text(&body).then_some(body)
}

// The file picker JSON-quotes paths containing spaces or quotes. An invalid
// quoted mention must never be interpreted as a shorter, different filename.
fn mentions(mut text: &str) -> Vec<String> {
    let mut names = vec![];
    loop {
        text = text.trim_start();
        if text.is_empty() || names.len() > MAX_FILES {
            break;
        }
        let name = if text.starts_with("@\"") {
            let quoted = &text[1..];
            let mut parser = serde_json::Deserializer::from_str(quoted).into_iter::<String>();
            let Some(Ok(name)) = parser.next() else {
                break;
            };
            text = &quoted[parser.byte_offset()..];
            if !text.is_empty() && !text.starts_with(char::is_whitespace) {
                text = &text[text.find(char::is_whitespace).unwrap_or(text.len())..];
                continue;
            }
            name
        } else {
            let (word, tail) = text.split_at(text.find(char::is_whitespace).unwrap_or(text.len()));
            text = tail;
            let Some(name) = word.strip_prefix('@') else {
                continue;
            };
            name.to_owned()
        };
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

pub(super) async fn evidence(
    cwd: PathBuf,
    prompt: String,
    previous: Option<Value>,
    run: &mut TeamRun,
) -> Value {
    let mut files = vec![];
    if run.options.share_mentions {
        let (visible, rest) = prompt.split_at(prompt.floor_char_boundary(REQUEST_BYTES));
        // A clipped token could itself name an entirely different project
        // file. Preserve a mention at the limit only at a real boundary.
        let whole = if rest.is_empty() || rest.starts_with(char::is_whitespace) {
            visible
        } else {
            &visible[..visible.rfind(char::is_whitespace).unwrap_or(0)]
        };
        let names = mentions(whole);
        match tokio::task::spawn_blocking(move || {
            names
                .into_iter()
                .enumerate()
                .map(|(i, name)| {
                    let text = (i < MAX_FILES).then(|| source(&cwd, &name)).flatten();
                    (name, text)
                })
                .collect::<Vec<_>>()
        })
        .await
        {
            Ok(inputs) => {
                for (name, text) in inputs {
                    if let Some(body) = text {
                        run.shared_files.push(name.clone());
                        files.push(json!({"path":name,"text":body}));
                    } else {
                        run.warnings.push(format!("Skipped @{} (only four small, non-hidden project text files can be shared).",clipped(&name,120)));
                    }
                }
            }
            Err(_) => run
                .warnings
                .push("Mentioned files could not be read.".into()),
        }
    }
    if prompt.len() > REQUEST_BYTES {
        run.warnings.push("The team saw the first 48 KB of the request. The workspace session received the full message.".into());
    }
    json!({"request":clipped(&prompt,REQUEST_BYTES),"previousTeamTurn":previous,"files":files})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn clipping_request_never_changes_the_requested_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::write(root.join("report.md"), "unrequested").unwrap();
        for (prefix, suffix) in [
            ("@report.md", ".more.md"),
            ("@report.md", "α.md"),
            (r#"@"report.md""#, ".more.md"),
        ] {
            let mut run = TeamRun::new(
                super::super::TeamOptions {
                    share_mentions: true,
                    ..Default::default()
                },
                "executor".into(),
                "",
            );
            let pad = " ".repeat(REQUEST_BYTES - prefix.len());
            let p = evidence(
                root.clone(),
                format!("{pad}{prefix}{suffix}"),
                None,
                &mut run,
            )
            .await;
            assert_eq!(p["files"], json!([]));
            assert!(run.shared_files.is_empty());
            let intact =
                evidence(root.clone(), format!("{pad}{prefix} rest"), None, &mut run).await;
            assert_eq!(intact["files"][0]["path"], "report.md");
        }
    }

    #[tokio::test]
    async fn quoted_mention_never_shares_a_shorter_neighbor() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::write(root.join("report.md"), "unrequested").unwrap();
        fs::write(root.join("report.md copy.md"), "explicit").unwrap();
        let mut run = TeamRun::new(
            super::super::TeamOptions {
                lead: super::super::TeamLead::Astra,
                workers: vec![],
                limit: 2,
                share_mentions: true,
                ..Default::default()
            },
            "executor".into(),
            "",
        );
        let evidence = evidence(
            root,
            r#"Read @"report.md copy.md" again @"report.md copy.md""#.into(),
            None,
            &mut run,
        )
        .await;
        assert_eq!(
            evidence["files"],
            json!([{"path":"report.md copy.md","text":"explicit"}])
        );
        assert!(mentions(r#"@"report.md"more.md"#).is_empty());
    }
    #[test]
    fn restricts_file_context_to_small_explicit_project_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::write(root.join("safe.ts"), "const n=1").unwrap();
        fs::write(root.join(".env.ts"), "private").unwrap();
        fs::write(root.join("credentials.json"), "{}").unwrap();
        fs::write(root.join("large.ts"), vec![b'x'; FILE_BYTES as usize + 1]).unwrap();
        std::os::unix::fs::symlink(root.join("safe.ts"), root.join("link.ts")).unwrap();
        assert_eq!(source(&root, "safe.ts").as_deref(), Some("const n=1"));
        for path in [
            "large.ts",
            "link.ts",
            ".env.ts",
            "credentials.json",
            "../safe.ts",
            "/tmp/safe.ts",
            ".git/config.ts",
            "",
        ] {
            assert!(source(&root, path).is_none(), "{path}");
        }
        fs::hard_link(root.join("safe.ts"), root.join("other.ts")).unwrap();
        assert!(source(&root, "other.ts").is_none());
    }
}
