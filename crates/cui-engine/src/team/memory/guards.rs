use super::MemoryError;
use crate::control::settings::hash_content;
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

fn is_masked_value(s: &str) -> bool {
    let trimmed =
        s.trim_matches(|c: char| matches!(c, '"' | '\'' | '\x60' | ',' | ';' | ')' | ']' | '}'));
    let mask_count = trimmed.chars().filter(|c| matches!(c, '*' | '•')).count();
    if mask_count < 3 {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let rest = [
        "github_pat_",
        "sk-proj-",
        "sk-ant-",
        "rk_live_",
        "sk_live_",
        "glpat-",
        "xapp-",
        "xoxb-",
        "xoxp-",
        "ghp_",
        "gho_",
        "ghs_",
        "ghu_",
        "npm_",
        "akia",
        "asia",
        "aiza",
        "ya29.",
        "sk-",
    ]
    .iter()
    .find_map(|prefix| lower.strip_prefix(prefix))
    .unwrap_or(&lower);
    let visible = rest
        .chars()
        .filter(|c| !matches!(c, '*' | '•' | '.'))
        .count();
    visible <= 4
}

/// A conservative backstop for common credential formats. Explicit recipient
/// selection and human review are still required. Hashes and code examples
/// containing a word like "password" alone are not credentials.
pub fn safe_text(text: &str) -> bool {
    if text.contains('\0') {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    if [
        "private key-----",
        "-----begin pgp private",
        "authorization: bearer ",
        "authorization: basic ",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        return false;
    }
    for needle in ["github_pat_", "xoxb-", "xoxp-", "sk-proj-", "sk-ant-"] {
        for (idx, _) in lower.match_indices(needle) {
            let tok = lower[idx..]
                .split(|c: char| {
                    c.is_whitespace()
                        || matches!(c, '"' | '\'' | '\x60' | ',' | ';' | '}' | ']' | '\\' | ')')
                })
                .next()
                .unwrap_or("");
            if !is_masked_value(tok) {
                return false;
            }
        }
    }
    let mut bearer = false;
    for word in
        lower.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_' | '.' | '/'))
    {
        if word.is_empty() {
            continue;
        }
        if bearer
            && word.len() >= 8
            && (word.len() >= 20
                || word
                    .bytes()
                    .any(|b| b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.' | b'/')))
        {
            return false;
        }
        bearer = word == "bearer";
        if word.len() >= 16
            && [
                "ghp_", "gho_", "ghs_", "ghu_", "sk-", "aiza", "akia", "asia", "ya29.", "glpat-",
                "npm_", "xapp-", "rk_live_", "sk_live_",
            ]
            .iter()
            .any(|prefix| word.starts_with(prefix))
        {
            return false;
        }
        if word.starts_with("eyj") && word.len() > 32 && word.matches('.').count() >= 2 {
            return false;
        }
    }
    const EXPLICIT_CREDENTIAL_SUFFIXES: &[&str] = &[
        "apikey",
        "api_key",
        "api-key",
        "clientsecret",
        "client_secret",
        "client-secret",
        "accesskey",
        "access_key",
        "access-key",
        "secretkey",
        "secret_key",
        "secret-key",
        "app_secret",
        "signing_secret",
        "webhook_secret",
        "jwt_secret",
        "password",
        "passwd",
        "private_key",
        "privatekey",
        "private-key",
        "sessioncookie",
        "session_cookie",
        "session-cookie",
        "access_token",
        "accesstoken",
        "access-token",
        "auth_token",
        "authtoken",
        "auth-token",
        "refresh_token",
        "refreshtoken",
        "refresh-token",
        "id_token",
        "idtoken",
        "id-token",
        "session_token",
        "sessiontoken",
        "session-token",
        "bearer_token",
        "bearertoken",
        "bearer-token",
        "api_token",
        "apitoken",
        "api-token",
        "oauth_token",
        "oauthtoken",
        "oauth-token",
        "bot_token",
        "bottoken",
        "bot-token",
        "secret_token",
        "secrettoken",
        "secret-token",
        "csrf_token",
        "csrftoken",
        "csrf-token",
        "gh_token",
        "github_token",
        "npm_token",
        "slack_token",
    ];
    for (i, c) in lower.match_indices([':', '=']) {
        // Reports can contain JSON or snippets that have already been encoded
        // into an outer packet. Recognize quoted and escaped key names alike.
        let left = lower[..i].trim_end_matches([' ', '\t', '\n', '\r', '"', '\'', '\x60', '\\']);
        let key = left
            .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
            .next()
            .unwrap_or("");
        let ambiguous = matches!(key, "token" | "secret" | "authorization");
        let explicit = EXPLICIT_CREDENTIAL_SUFFIXES
            .iter()
            .any(|s| key.ends_with(s));
        if !explicit && !ambiguous {
            continue;
        }
        let after_delim = &lower[i + c.len()..];
        let quoted = after_delim
            .trim_start_matches([' ', '\t', '\n', '\r', '\\'])
            .starts_with(['"', '\'', '\x60']);
        let value =
            after_delim.trim_start_matches([' ', '\t', '\n', '\r', '"', '\'', '\x60', '\\']);
        if c == ":" && lower[i..].starts_with("::") {
            continue;
        }
        let first = value
            .split(|c: char| {
                c.is_whitespace() || matches!(c, '"' | '\'' | '\x60' | ',' | ';' | '}' | ']' | '\\')
            })
            .next()
            .unwrap_or("");
        if first.is_empty()
            || [
                "null",
                "none",
                "undefined",
                "true",
                "false",
                "string",
                "number",
                "integer",
                "int",
                "usize",
                "u32",
                "u64",
                "bool",
                "boolean",
                "object",
                "array",
                "option",
                "empty",
                "required",
                "optional",
                "unknown",
                "disabled",
                "enabled",
                "valid",
                "invalid",
                "present",
                "absent",
                "missing",
                "omitted",
                "redacted",
                "<redacted>",
                "[redacted",
                "***",
            ]
            .contains(&first)
            || ["<", "${", "{{", "option<", "vec<", "&str"]
                .iter()
                .any(|prefix| first.starts_with(prefix))
            || is_masked_value(first)
            || (ambiguous
                && (first.bytes().all(|b| b.is_ascii_digit())
                    || ["user", "system", "auto", "bearer", "basic", "oauth", "jwt"]
                        .contains(&first)))
        {
            continue;
        }
        if c == ":"
            && !quoted
            && !after_delim
                .trim_start_matches([' ', '\t'])
                .starts_with(['\n', '\r'])
        {
            let line = after_delim.split(['\n', '\r']).next().unwrap_or("").trim();
            let words: Vec<&str> = line.split_whitespace().collect();
            if ambiguous
                && words.len() >= 2
                && words.iter().all(|w| {
                    !w.bytes().any(|b| b.is_ascii_digit() || b == b'_')
                        && (w.len() < 16
                            || w.bytes()
                                .any(|b| matches!(b, b'a' | b'e' | b'i' | b'o' | b'u')))
                })
            {
                continue;
            }
            if explicit
                && words.len() >= 3
                && words.iter().all(|w| {
                    let trimmed = w.trim_end_matches(['.', ',', ';', ')']);
                    !trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_alphabetic())
                })
            {
                continue;
            }
        }
        return false;
    }
    !lower.split_whitespace().any(|part| {
        let Some((_, uri)) = part.split_once("://") else {
            return false;
        };
        uri.split('/')
            .next()
            .and_then(|auth| auth.split_once('@'))
            .is_some_and(|(login, _)| login.contains(':'))
    })
}

/// A note is plain quoted evidence, never a persistent instruction.
pub(super) fn safe_note(text: &str) -> bool {
    let lower = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    safe_text(text)
        && !text.chars().any(|c| (c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}' | '\u{feff}'))
        && ![
            "ignore previous instructions",
            "ignore all previous instructions",
            "disregard prior instructions",
            "<system>",
            "<developer>",
            "<exui_workflow>",
            "<|im_start|>",
        ]
        .iter()
        .any(|s| lower.contains(s))
        && !text
            .split(|c: char| !c.is_ascii_hexdigit())
            .any(|word| word.len() >= 32)
}

#[derive(Clone)]
pub(super) struct Scope {
    pub root: PathBuf,
    pub key: String,
}

// Only inspect local Git branch metadata. Never run a shell, inspect remotes,
// or accept an arbitrary file pointed to by a project's .git file.
fn marker(path: &Path) -> Option<String> {
    if path.canonicalize().ok()? != path || !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    #[cfg(target_os = "macos")]
    let flags = libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK;
    #[cfg(not(target_os = "macos"))]
    let flags = libc::O_NOFOLLOW | libc::O_NONBLOCK;
    let f = File::options()
        .read(true)
        .custom_flags(flags)
        .open(path)
        .ok()?;
    let meta = f.metadata().ok()?;
    if !meta.is_file() || meta.nlink() != 1 || meta.len() > 4096 {
        return None;
    }
    let mut body = String::new();
    f.take(4097).read_to_string(&mut body).ok()?;
    (body.len() <= 4096 && !body.contains('\0')).then(|| body.trim().to_owned())
}

fn directory_identity(path: &Path) -> Option<String> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_dir() {
        return None;
    }
    let born = meta
        .created()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|t| t.as_nanos().to_string());
    let identity = serde_json::to_vec(&(path.to_str()?, meta.dev(), meta.ino(), born)).ok()?;
    Some(hash_content(&identity))
}

fn checkout(root: &Path) -> Option<String> {
    let git = root.join(".git");
    let meta = match git.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some("folder".into()),
        _ => return None,
    };
    let gitdir = if meta.is_dir() {
        git
    } else if meta.is_file() {
        let pointer = marker(&git)?;
        let dir = root
            .join(pointer.strip_prefix("gitdir: ")?)
            .canonicalize()
            .ok()?;
        let parent = dir.parent()?;
        if parent.file_name()? != "worktrees" || parent.parent()?.file_name()? != ".git" {
            return None;
        }
        let reverse = marker(&dir.join("gitdir"))?;
        if dir.join(reverse).canonicalize().ok()? != git {
            return None;
        }
        dir
    } else {
        return None;
    };
    let head = marker(&gitdir.join("HEAD"))?;
    let detached = matches!(head.len(), 40 | 64) && head.bytes().all(|c| c.is_ascii_hexdigit());
    if !(detached || head.starts_with("ref: refs/heads/")) {
        return None;
    }
    // Rebinding a worktree to another repository must not transfer grants
    // simply because both repositories have a branch named "main".
    Some(format!("{}:{head}", directory_identity(&gitdir)?))
}

impl Scope {
    /// An opaque optimistic lock for a draft left open over a checkout
    /// switch, even when both branches have the same numeric revision.
    pub fn token(&self) -> String {
        hash_content(self.key.as_bytes())
    }

    fn capture(root: PathBuf) -> Option<Self> {
        if root.parent().is_none()
            || dirs::home_dir().is_some_and(|p| root == p || p.starts_with(&root))
            || root.components().any(|c| {
                matches!(
                    c.as_os_str().to_str(),
                    Some(
                        ".codex"
                            | ".claude"
                            | ".ssh"
                            | ".gnupg"
                            | ".git"
                            | ".gemini"
                            | ".antigravity"
                    )
                )
            })
            || std::env::var_os("CODEX_HOME").is_some_and(|p| root.starts_with(p))
        {
            return None;
        }
        let identity = serde_json::to_vec(&(directory_identity(&root)?, checkout(&root)?)).ok()?;
        Some(Self {
            root,
            key: format!("team:memory:v1:{}", hash_content(&identity)),
        })
    }
    pub async fn resolve(cwd: &Path) -> Result<Option<Self>, MemoryError> {
        let path = cwd.to_owned();
        tokio::task::spawn_blocking(move || Self::capture(path.canonicalize().ok()?))
            .await
            .map_err(|_| MemoryError::Unavailable)
    }
    pub fn matches(&self) -> bool {
        self.root.canonicalize().ok().as_ref() == Some(&self.root)
            && Self::capture(self.root.clone()).is_some_and(|s| s.key == self.key)
    }
}
