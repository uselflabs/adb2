//! The whole-run time budget of `--timeout <ms>` (ticket #31): one start instant for setup, native
//! streams and a stock run, so every stage spends what is left, never a fresh allowance.

use adb2_core::transport::Deadline;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
pub struct Budget {
    start: Instant,
    ms: u64,
}

impl Budget {
    /// `ms` is at most `u32::MAX` (checked when the option is parsed), so the sum cannot overflow.
    pub fn new(ms: u64, start: Instant) -> Self {
        Budget { start, ms }
    }

    pub fn end(&self) -> Instant {
        self.start + Duration::from_millis(self.ms)
    }

    pub fn deadline(&self) -> Deadline {
        Deadline::at(self.end())
    }

    pub fn expired(&self) -> bool {
        Instant::now() >= self.end()
    }

    /// The text of the plain-mode stderr line and of the envelope's `error.message`.
    pub fn message(&self) -> String {
        format!("timed out after {} ms", self.ms)
    }
}

/// Exit status of a plain-mode timeout: GNU `timeout`'s convention.
pub const EXIT_TIMEOUT: u8 = 124;

/// The no-progress limit on open streams (`--idle-timeout`, #124) and whether the user asked for
/// it (an explicit flag must not be silently ignored on a route that cannot enforce it).
#[derive(Debug, Clone, Copy, Default)]
pub struct Idle {
    pub limit: Option<Duration>,
    pub explicit: bool,
}

impl Idle {
    /// The server, with the limit applied to the streams it opens.
    pub fn apply(&self, s: adb2_core::transport::Server) -> adb2_core::transport::Server {
        match self.limit {
            Some(l) => s.with_idle_timeout(l),
            None => s,
        }
    }

    /// Text of both the plain stderr line and the JSON `error.message`, so the two never drift.
    pub fn message(ms: u64) -> String {
        format!("timed out: no data for {}", fmt_secs(ms))
    }

    /// The native path declined before the stream opened and stock would run without the limit.
    pub fn declined(why: &str) -> String {
        format!(
            "--idle-timeout cannot be enforced: the native path did not serve this command ({why}) and stock adb has no idle timer; use --timeout <ms> or --idle-timeout 0"
        )
    }

    /// `fallback_reason` when the JSON default limit was dropped by a pre-stream hand-over.
    pub const DEFAULT_DROPPED: &'static str = "the native path declined before the stream opened; stock adb ran it without the 60 s idle limit";

    /// Why a route that cannot enforce the limit refuses an explicit one (`0` is always accepted).
    pub const REFUSED: &'static str = "--idle-timeout bounds the native exec-out and shell streams only; this command cannot enforce it (stock adb, devices, agent and serve have no idle timer). Use --timeout <ms> to bound the whole run, or --idle-timeout 0";
}

fn fmt_secs(ms: u64) -> String {
    if ms.is_multiple_of(1000) {
        format!("{} s", ms / 1000)
    } else {
        format!("{ms} ms")
    }
}
