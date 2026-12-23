//! The Next.js static export, embedded in the binary.
//!
//! - `/x` maps to `x.html` (or `x/index.html`); Next's `*.txt` RSC payloads are served so client
//!   navigation stays soft and the WebSocket survives.
//! - Every HTML page gets a strict CSP whose `script-src` lists the sha256 of that page's inline
//!   scripts (computed once at startup — Next's inline `__next_f` scripts differ per page).
//! - `/_next/static/*` is immutable; HTML, `.txt`, the service worker and manifest are no-cache.

use std::collections::HashMap;

use axum::body::Body;
#[cfg(debug_assertions)]
use axum::extract::FromRequestParts;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rust_embed::RustEmbed;
use sha2::{Digest, Sha256};

use crate::security::request_host;
use crate::state::AppState;

#[derive(RustEmbed)]
#[folder = "../../web/out"]
struct WebAssets;

pub struct StaticSite {
    /// `script-src` hash list per HTML file.
    script_hashes: HashMap<String, String>,
    pub build_id: String,
}

impl StaticSite {
    pub fn load() -> Self {
        let mut script_hashes = HashMap::new();
        let mut build = Sha256::new();
        let mut names: Vec<String> = WebAssets::iter().map(|p| p.into_owned()).collect();
        names.sort();
        for name in &names {
            if let Some(file) = WebAssets::get(name) {
                build.update(name.as_bytes());
                build.update(file.metadata.sha256_hash());
                if name.ends_with(".html") {
                    let html = String::from_utf8_lossy(&file.data);
                    let hashes: Vec<String> = inline_scripts(&html)
                        .into_iter()
                        .map(|s| {
                            format!("'sha256-{}'", STANDARD.encode(Sha256::digest(s.as_bytes())))
                        })
                        .collect();
                    script_hashes.insert(name.clone(), hashes.join(" "));
                }
            }
        }
        let digest = build.finalize();
        let build_id = digest.iter().take(6).map(|b| format!("{b:02x}")).collect();
        Self {
            script_hashes,
            build_id,
        }
    }

    fn csp(&self, file: &str, host: &str) -> String {
        let scripts = self
            .script_hashes
            .get(file)
            .map(String::as_str)
            .unwrap_or("");
        format!(
            "default-src 'self'; script-src 'self' {scripts}; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; \
             font-src 'self' data:; connect-src 'self' ws://{host} wss://{host}; worker-src 'self'; manifest-src 'self'; \
             media-src 'self' blob:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'"
        )
    }
}

/// Bodies of `<script>` elements without a `src` attribute.
pub fn inline_scripts(html: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find("<script") {
        let after = &rest[start + 7..];
        let Some(tag_end) = after.find('>') else {
            break;
        };
        let attrs = &after[..tag_end];
        let body_start = &after[tag_end + 1..];
        let Some(close) = body_start.find("</script>") else {
            break;
        };
        if !attrs.contains("src=") {
            out.push(&body_start[..close]);
        }
        rest = &body_start[close + 9..];
    }
    out
}

/// Candidate embedded files for a request path, most specific first.
fn candidates(path: &str) -> Vec<String> {
    let p = path.trim_start_matches('/');
    if p.is_empty() {
        return vec!["index.html".into()];
    }
    let p = p.trim_end_matches('/');
    let last = p.rsplit('/').next().unwrap_or(p);
    if last.contains('.') {
        vec![p.to_owned()]
    } else {
        vec![format!("{p}.html"), format!("{p}/index.html")]
    }
}

fn cache_control(file: &str) -> &'static str {
    if file.starts_with("_next/static/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    }
}

pub async fn serve(State(state): State<AppState>, req: Request) -> Response {
    #[cfg(debug_assertions)]
    if let Some(proxy) = state.dev_proxy.clone() {
        let (mut parts, body) = req.into_parts();
        if let Ok(ws) =
            axum::extract::ws::WebSocketUpgrade::from_request_parts(&mut parts, &state).await
        {
            return proxy.websocket(ws, parts.uri.clone());
        }
        return proxy.http(Request::from_parts(parts, body)).await;
    }
    let path = req.uri().path().to_owned();
    if path.starts_with("/api/") {
        return (
            StatusCode::NOT_FOUND,
            axum::Json(
                serde_json::json!({"error":{"code":"not_found","message":"No such endpoint."}}),
            ),
        )
            .into_response();
    }
    let host = request_host(req.headers())
        .unwrap_or("localhost")
        .to_owned();
    let port_host = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or(&host)
        .to_owned();
    let found = candidates(&path)
        .into_iter()
        .find_map(|name| WebAssets::get(&name).map(|f| (name, f)));
    let (name, file, status) = match found {
        Some((name, file)) => (name, file, StatusCode::OK),
        None => match WebAssets::get("404.html") {
            Some(f) => ("404.html".to_owned(), f, StatusCode::NOT_FOUND),
            None => return (StatusCode::NOT_FOUND, "Not found").into_response(),
        },
    };
    let mime = file.metadata.mimetype().to_owned();
    let mut resp = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, cache_control(&name))
        .body(Body::from(file.data.into_owned()))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    if name.ends_with(".html")
        && let Ok(v) = HeaderValue::from_str(&state.site.csp(&name, &port_host))
    {
        resp.headers_mut()
            .insert(header::CONTENT_SECURITY_POLICY, v);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_inline_scripts_only() {
        let html = r#"<script src="/a.js"></script><script>self.__next_f.push([1])</script><p>x</p><script type="module">b()</script>"#;
        assert_eq!(inline_scripts(html), vec!["self.__next_f.push([1])", "b()"]);
    }

    #[test]
    fn maps_paths() {
        assert_eq!(candidates("/"), vec!["index.html"]);
        assert_eq!(candidates("/s"), vec!["s.html", "s/index.html"]);
        assert_eq!(
            candidates("/settings/"),
            vec!["settings.html", "settings/index.html"]
        );
        assert_eq!(
            candidates("/_next/static/chunks/a.js"),
            vec!["_next/static/chunks/a.js"]
        );
        assert_eq!(candidates("/s.txt"), vec!["s.txt"]);
        assert_eq!(
            cache_control("_next/static/x.js"),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(cache_control("index.html"), "no-cache");
    }

    #[test]
    fn csp_hash_matches_browser_algorithm() {
        // Reference value: sha256 of `alert(1)` as computed by browsers' CSP hash matching.
        let h = STANDARD.encode(Sha256::digest(b"alert(1)"));
        assert_eq!(h, "bhHHL3z2vDgxUt0W3dWQOrprscmda2Y5pLsLg4GF+pI=");
    }
}
