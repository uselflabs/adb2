//! The resident agent from the CLI (ADR-0004 rule 4): a one-shot only connects, and when there is
//! no daemon it takes the native route and starts one in the background for the next call;
//! sessions (`serve`) may start it inline. `ADB2_RESIDENT=off|connect|auto` overrides.

use adb2_core::agent::resident::StateDir;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resident {
    /// Never look for a daemon.
    Off,
    /// A one-shot: connect only. `start_bg`: after the call, start a daemon in the background.
    OneShot { start_bg: bool },
    /// A session (`serve`): connect; `start_inline`: start one when there is none.
    Session { start_inline: bool },
}

impl Resident {
    fn env() -> Option<String> {
        std::env::var("ADB2_RESIDENT").ok()
    }

    pub fn for_oneshot() -> Self {
        match Self::env().as_deref() {
            Some("off") => Resident::Off,
            Some("connect") => Resident::OneShot { start_bg: false },
            _ => Resident::OneShot { start_bg: true },
        }
    }

    pub fn for_session() -> Self {
        match Self::env().as_deref() {
            Some("off") => Resident::Off,
            Some("auto") => Resident::Session { start_inline: true },
            _ => Resident::Session {
                start_inline: false,
            },
        }
    }
}

/// Set when a one-shot found no usable daemon: the process starts one after its output is out.
static WANT_START: AtomicBool = AtomicBool::new(false);

pub fn want_start() {
    WANT_START.store(true, Ordering::Relaxed);
}

pub fn start_wanted() -> bool {
    WANT_START.load(Ordering::Relaxed)
}

pub fn state_dir() -> Option<StateDir> {
    StateDir::from_env()
}

/// `(size, mtime ns)` of the host's agent file for `triple`: a stat, never a read of 1.5 MB.
pub fn bin_stat(triple: &str) -> Option<(u64, u128)> {
    let m =
        std::fs::metadata(crate::serve::agent_dir()?.join(format!("adb2-agent-{triple}"))).ok()?;
    let mtime = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some((m.len(), mtime))
}

/// A one-shot's lock window: no second background start for the same device inside it.
pub const LOCK_WINDOW: Duration = Duration::from_secs(30);

/// Start `adb2 <prefix> <selector> agent up --background` as a detached process with no stdio and
/// its own process group (a terminal's Ctrl-C does not reach it, and `$(adb2 ...)` does not wait
/// for it). The caller does not wait.
pub fn spawn_background_start(prefix: &[std::ffi::OsString], selector: &[String]) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut c = std::process::Command::new(exe);
    c.args(prefix)
        .args(selector)
        .args(["agent", "up", "--background"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut c, 0);
    let _ = c.spawn();
}
