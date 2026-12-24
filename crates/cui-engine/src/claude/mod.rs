//! Live Codex and native Antigravity sessions over ExUI's normalized event stream.

pub(crate) mod agy;
mod codex;
pub(crate) mod continuity;
mod rewind;

pub mod drift;
pub mod manager;
pub mod session;
pub mod types;

pub use manager::{SessionManager, StartError, StartSpec, Target};
pub use session::{LiveSession, SessionError, Subscription};
pub use types::*;
