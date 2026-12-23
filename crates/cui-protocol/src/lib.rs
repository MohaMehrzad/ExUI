//! Normalized event contract shared by the session actor, browsers and offline fixtures.
//! The Codex app-server JSON-RPC translation lives in cui-engine/src/claude/codex.
//! See docs/PROTOCOL.md for the native transport and the legacy fixture boundary.

pub mod inbound;
pub mod outbound;
pub mod permission;

pub use inbound::{CliKind, CliLine, ResultInfo, SystemInit, parse_line, unrecognized};
pub use permission::PermissionDecision;
