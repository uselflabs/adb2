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

    /// Plain-mode stderr line for an expired limit.
    pub fn message(ms: u64) -> String {
        format!("timed out: no data for {}", fmt_secs(ms))
    }

    /// Why a route without a native stream refuses an explicit limit.
    pub const REFUSED: &'static str = "--idle-timeout bounds the native exec-out and shell streams only; this command runs through stock adb, which has no idle limit (use --timeout <ms> to bound the whole run)";
}

fn fmt_secs(ms: u64) -> String {
    if ms.is_multiple_of(1000) {
        format!("{} s", ms / 1000)
    } else {
        format!("{ms} ms")
    }
}
