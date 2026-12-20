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
