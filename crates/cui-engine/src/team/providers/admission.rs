//! Fair per-transport limits. Both Google model families use the same CLI
//! account and share a cooldown when its quota pool cannot be identified.
use super::{Failure, FailureKind, Transport};
use anyhow::{Context, Result};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{Semaphore, SemaphorePermit};
use tokio::time::{Instant, sleep_until, timeout};

const PROVIDER_LIMIT: usize = 3;
const TOTAL_LIMIT: usize = 6;
const QUEUE_LIMIT: Duration = Duration::from_secs(1800);

pub(super) struct Pools {
    all: Semaphore,
    codex: Lane,
    google: Lane,
    prefer_acp_until: Mutex<Option<Instant>>,
}

struct Lane {
    leads: Semaphore,
    all: Semaphore,
    cooldown: Mutex<Cooldown>,
}

#[derive(Default)]
struct Cooldown {
    until: Option<Instant>,
    consecutive: u32,
}

impl Lane {
    const fn new() -> Self {
        Self {
            // Keep one slot per account free for leaf work, even across sessions.
            leads: Semaphore::const_new(PROVIDER_LIMIT - 1),
            all: Semaphore::const_new(PROVIDER_LIMIT),
            cooldown: Mutex::new(Cooldown {
                until: None,
                consecutive: 0,
            }),
        }
    }

    fn deadline(&self) -> Option<Instant> {
        self.cooldown
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .until
            .filter(|t| *t > Instant::now())
    }
}

pub(super) struct Admission<'a> {
    _lead: Option<SemaphorePermit<'a>>,
    _account: SemaphorePermit<'a>,
    _all: SemaphorePermit<'a>,
}

impl Pools {
    pub(super) const fn new() -> Self {
        Self {
            all: Semaphore::const_new(TOTAL_LIMIT),
            codex: Lane::new(),
            google: Lane::new(),
            prefer_acp_until: Mutex::new(None),
        }
    }

    pub(super) fn prefer_acp(&self) -> bool {
        self.prefer_acp_until
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some_and(|t| t > Instant::now())
    }

    pub(super) fn mark_acp_preferred(&self) {
        *self
            .prefer_acp_until
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(Instant::now() + Duration::from_secs(600));
    }

    pub(super) fn clear_acp_preferred(&self) {
        *self
            .prefer_acp_until
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
    }

    fn lane(&self, transport: Transport) -> &Lane {
        match transport {
            Transport::Codex => &self.codex,
            Transport::Antigravity => &self.google,
        }
    }

    pub(super) fn cooling(&self, transport: Transport) -> bool {
        self.lane(transport).deadline().is_some()
    }

    pub(super) async fn acquire(&self, transport: Transport, lead: bool) -> Result<Admission<'_>> {
        let lane = self.lane(transport);
        let end = Instant::now() + QUEUE_LIMIT;
        timeout(QUEUE_LIMIT, async {
            loop {
                if let Some(until) = lane.deadline() {
                    if until >= end {
                        return Err(Failure::cooling().into());
                    }
                    sleep_until(until).await;
                    continue;
                }
                let permit = Admission {
                    _lead: if lead {
                        Some(lane.leads.acquire().await?)
                    } else {
                        None
                    },
                    _account: lane.all.acquire().await?,
                    _all: self.all.acquire().await?,
                };
                // A peer may have received a 429 during admission. Never hold
                // permits through its retry delay or while waiting on another job.
                if lane.deadline().is_none() {
                    return Ok(permit);
                }
            }
        })
        .await
        .context("Timed out waiting for a free specialist.")?
    }

    pub(super) fn observe<T>(&self, transport: Transport, result: &Result<T>) {
        let lane = self.lane(transport);
        let mut state = lane.cooldown.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        match result {
            Ok(_) if state.until.is_none_or(|t| t <= now) => *state = Cooldown::default(),
            Err(error) => {
                let Some(failure) = error.downcast_ref::<Failure>() else {
                    return;
                };
                if failure.kind != FailureKind::RateLimited || failure.local_cooldown {
                    return;
                }
                // Multiple outstanding calls may fail in one burst. Count it
                // once, but always honor a longer delay from a subsequent reply.
                if state.until.is_none_or(|t| t <= now) {
                    state.consecutive = (state.consecutive + 1).min(6);
                }
                let jitter = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .subsec_millis()
                    % 500;
                let delay = failure
                    .retry_after
                    .unwrap_or_else(|| Duration::from_secs(1 << state.consecutive))
                    .max(Duration::from_secs(1))
                    + Duration::from_millis(u64::from(jitter));
                let next = now + delay;
                state.until = Some(state.until.map_or(next, |prev| prev.max(next)));
            }
            _ => {}
        }
    }
}
