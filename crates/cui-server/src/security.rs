//! Request hardening. Anyone who reaches this server can run code on the Mac, so:
//! - Host allowlist (blocks DNS rebinding),
//! - same-origin check on WebSocket upgrades and mutating requests: the Origin's host *and port*
//!   must be this server (other localhost ports are the same *site*, so they get our cookies),
//! - Fetch Metadata: the API refuses requests a browser marks as from another origin,
//! - CSRF double-submit header on mutating API requests,
//! - security headers on every response.

use std::collections::HashSet;
use std::sync::{Arc, RwLock};

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::state::AppState;

/// Hostnames (without port) the server answers to.
#[derive(Clone)]
pub struct HostAllowlist {
    hosts: Arc<RwLock<HashSet<String>>>,
}

impl HostAllowlist {
    pub fn new(extra: impl IntoIterator<Item = String>) -> Self {
        let mut hosts: HashSet<String> = ["127.0.0.1", "localhost", "[::1]", "::1"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        hosts.extend(extra.into_iter().map(|h| h.to_ascii_lowercase()));
        Self {
            hosts: Arc::new(RwLock::new(hosts)),
        }
    }

    pub fn add(&self, host: &str) {
        self.hosts
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .insert(host.to_ascii_lowercase());
    }

    pub fn allows(&self, host: &str) -> bool {
        self.hosts
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .contains(&host.to_ascii_lowercase())
    }
}

/// `example.com:443` → `example.com`; `[::1]:7700` → `[::1]`.
pub fn hostname(host_header: &str) -> &str {
    if host_header.starts_with('[') {
        return host_header
            .split_inclusive(']')
            .next()
            .unwrap_or(host_header);
    }
    host_header
        .rsplit_once(':')
        .map(|(h, _)| h)
        .unwrap_or(host_header)
}

pub fn request_host(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(hostname)
}

pub fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1")
}

/// `host[:port]` (IPv6 in brackets) → (host, port).
fn split_authority(authority: &str) -> Option<(&str, Option<u16>)> {
    let host = hostname(authority);
    match &authority[host.len()..] {
        "" => Some((host, None)),
        rest => Some((host, Some(rest.strip_prefix(':')?.parse().ok()?))),
    }
}

/// `scheme://host[:port]` → (host, port, whether the port is the scheme's default).
fn parse_origin(origin: &str) -> Option<(&str, u16, bool)> {
    let (scheme, rest) = origin.split_once("://")?;
    let default_port = match scheme {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    let (host, port) = split_authority(rest.split('/').next().unwrap_or(rest))?;
    let port = port.unwrap_or(default_port);
    Some((host, port, port == default_port))
}

/// The page that sent `origin` is this server: an allowed host, and the same host and port the
/// request was sent to (`Host`). Without a port in `Host`, the scheme's default port.
pub fn same_origin(origin: &str, host_header: &str, allow: &HostAllowlist) -> bool {
    let (Some((o_host, o_port, o_default)), Some((h_host, h_port))) =
        (parse_origin(origin), split_authority(host_header))
    else {
        return false;
    };
    allow.allows(o_host)
        && o_host.eq_ignore_ascii_case(h_host)
        && h_port.map_or(o_default, |p| p == o_port)
}

/// `None`: no Origin header. `Some(false)`: present but not this server.
pub fn origin_allowed(headers: &HeaderMap, allow: &HostAllowlist) -> Option<bool> {
    let mut origins = headers.get_all(header::ORIGIN).iter();
    let first = origins.next()?;
    // Browsers send exactly one Origin; several means a crafted request.
    if origins.next().is_some() {
        return Some(false);
    }
    let Ok(origin) = first.to_str() else {
        return Some(false);
    };
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default();
    Some(same_origin(origin, host, allow))
}

/// The browser says another origin sent this request (`Sec-Fetch-Site`). Absent for non-browser
/// clients and older browsers; `none` for a URL the user opened directly.
pub fn fetched_by_another_origin(headers: &HeaderMap) -> bool {
    matches!(
        headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()),
        Some("same-site" | "cross-site")
    )
}

pub async fn guard(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let headers = req.headers();
    let Some(host) = request_host(headers) else {
        return (StatusCode::BAD_REQUEST, "missing Host").into_response();
    };
    if !state.hosts.allows(host) {
        tracing::warn!(host, path = %req.uri().path(), "rejected request for unknown host");
        return (StatusCode::MISDIRECTED_REQUEST, "unknown host").into_response();
    }
    // Other ports on localhost (any dev server) are the same site, so the browser sends them our
    // cookies: reading the API from there must fail too, not only writing to it.
    if req.uri().path().starts_with("/api/") && fetched_by_another_origin(headers) {
        return (StatusCode::FORBIDDEN, "cross-origin request blocked").into_response();
    }
    let is_ws = headers
        .get(header::UPGRADE)
        .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket"));
    let mutating = !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if is_ws || mutating {
        match origin_allowed(headers, &state.hosts) {
            Some(false) => {
                return (StatusCode::FORBIDDEN, "cross-origin request blocked").into_response();
            }
            None if is_ws => return (StatusCode::FORBIDDEN, "missing Origin").into_response(),
            _ => {}
        }
    }
    let mut resp = next.run(req).await;
    let h = resp.headers_mut();
    h.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    h.insert(
        "cross-origin-opener-policy",
        HeaderValue::from_static("same-origin"),
    );
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    h.insert(
        "permissions-policy",
        HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=(), usb=()"),
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hosts() {
        assert_eq!(hostname("localhost:7700"), "localhost");
        assert_eq!(hostname("[::1]:7700"), "[::1]");
        assert_eq!(hostname("mac.tail1234.ts.net"), "mac.tail1234.ts.net");
        assert_eq!(
            parse_origin("http://127.0.0.1:7700"),
            Some(("127.0.0.1", 7700, false))
        );
        assert_eq!(
            parse_origin("https://evil.example/path"),
            Some(("evil.example", 443, true))
        );
        assert_eq!(
            parse_origin("http://[::1]:7700"),
            Some(("[::1]", 7700, false))
        );
        assert_eq!(parse_origin("null"), None);
        assert_eq!(parse_origin("http://localhost:x"), None);
    }

    #[test]
    fn allowlist() {
        let a = HostAllowlist::new(["Mac.tail.ts.net".to_string()]);
        assert!(a.allows("localhost"));
        assert!(a.allows("mac.tail.ts.net"));
        assert!(!a.allows("attacker.example"));
        let mut h = HeaderMap::new();
        h.insert(header::HOST, HeaderValue::from_static("localhost:7700"));
        h.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://attacker.example"),
        );
        assert_eq!(origin_allowed(&h, &a), Some(false));
        h.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://localhost:7700"),
        );
        assert_eq!(origin_allowed(&h, &a), Some(true));
        h.insert(header::ORIGIN, HeaderValue::from_static("null"));
        assert_eq!(origin_allowed(&h, &a), Some(false));
        h.remove(header::ORIGIN);
        assert_eq!(origin_allowed(&h, &a), None);
    }

    #[test]
    fn other_ports_are_other_origins() {
        let a = HostAllowlist::new(["mac.tail.ts.net".to_string()]);
        // A dev server on another localhost port shares the site, not the origin.
        assert!(!same_origin("http://localhost:3000", "localhost:7700", &a));
        assert!(!same_origin("http://127.0.0.1:7700", "localhost:7700", &a));
        assert!(same_origin("http://localhost:7700", "localhost:7700", &a));
        assert!(same_origin("http://[::1]:7700", "[::1]:7700", &a));
        // Tailscale Serve: https on 443, Host without a port.
        assert!(same_origin(
            "https://mac.tail.ts.net",
            "mac.tail.ts.net",
            &a
        ));
        assert!(!same_origin(
            "https://mac.tail.ts.net:8443",
            "mac.tail.ts.net",
            &a
        ));
        // Not allowlisted, even if Host agrees.
        assert!(!same_origin("http://evil.example", "evil.example", &a));
    }

    #[test]
    fn fetch_metadata() {
        let mut h = HeaderMap::new();
        assert!(!fetched_by_another_origin(&h));
        for (value, blocked) in [
            ("same-origin", false),
            ("none", false),
            ("same-site", true),
            ("cross-site", true),
        ] {
            h.insert("sec-fetch-site", HeaderValue::from_static(value));
            assert_eq!(fetched_by_another_origin(&h), blocked, "{value}");
        }
    }
}
