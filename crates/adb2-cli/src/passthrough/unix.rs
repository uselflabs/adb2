//! Unix primitives for passthrough: `access(2)`, (dev, inode) identity, real `exec`.

use std::ffi::{CString, OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode};

use super::{DEPTH_ENV, fail};

/// An empty PATH entry means the cwd (POSIX).
pub const EMPTY_PATH_ENTRY_IS_CWD: bool = true;

/// Same device and inode: symlinks and hardlinks to adb2 match, a plain copy does not (and is
/// therefore a valid hop).
pub type FileId = (u64, u64);

pub fn file_id(p: &Path) -> Option<FileId> {
    p.metadata().ok().map(|m| (m.dev(), m.ino()))
}

/// True if this process may execute the regular file `p` (what `sh` checks).
pub fn can_execute(p: &Path) -> bool {
    let Ok(c) = CString::new(p.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `c` is a valid NUL-terminated C string that outlives the call; `access` only reads it.
    p.metadata().is_ok_and(|m| m.is_file()) && unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0
}

/// A `$ADB2_STOCK_ADB` value with a `/` is a path; anything else is a name looked up on PATH.
pub fn is_path_like(v: &OsStr) -> bool {
    v.as_bytes().contains(&b'/')
}

/// File names to try for `name` inside one directory: exactly `name`.
pub fn candidate_names(name: &OsStr) -> Vec<OsString> {
    vec![name.to_owned()]
}

/// Replace this process with stock adb. Only returns on failure.
pub fn launch(stock: &Path, args: &[OsString], depth: u32) -> ExitCode {
    let err = Command::new(stock)
        .args(args)
        .env(DEPTH_ENV, depth.to_string())
        .exec();
    fail(format!("cannot exec {}: {err}", stock.display()))
}

// --- captured runs (JSON mode): forward signals to the child --------------------------------------

use std::sync::atomic::{AtomicI32, Ordering};

static CHILD: AtomicI32 = AtomicI32::new(0);
static SIGNAL: AtomicI32 = AtomicI32::new(0);

/// Async-signal-safe: an atomic store and `kill(2)`.
extern "C" fn on_signal(n: libc::c_int) {
    SIGNAL.store(n, Ordering::SeqCst);
    let pid = CHILD.load(Ordering::SeqCst);
    if pid > 0 {
        // SAFETY: kill(2) is async-signal-safe and takes plain integers.
        unsafe { libc::kill(pid, n) };
    }
}

/// Install the forwarding handlers (before the child is spawned).
pub fn prepare() {
    for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: `on_signal` is an `extern "C"` function that only does async-signal-safe work.
        unsafe { libc::signal(sig, on_signal as *const () as libc::sighandler_t) };
    }
}

/// Keeps the child registered as the signal target; the registration ends with the process.
pub struct Guard;

pub fn track(child: &std::process::Child) -> Guard {
    let pid = child.id() as i32;
    CHILD.store(pid, Ordering::SeqCst);
    // a signal that arrived between spawn and now
    let n = SIGNAL.load(Ordering::SeqCst);
    if n != 0 {
        // SAFETY: plain kill(2) on the child we spawned.
        unsafe { libc::kill(pid, n) };
    }
    Guard
}

/// The signal adb2 received, if any.
pub fn signal_received() -> Option<i32> {
    Some(SIGNAL.load(Ordering::SeqCst)).filter(|&n| n != 0)
}

/// Something a reader thread can use to kill the child.
pub type KillHandle = i32;

pub fn kill_handle(child: &std::process::Child) -> KillHandle {
    child.id() as i32
}

pub fn kill(h: KillHandle) {
    // SAFETY: plain kill(2); the pid belongs to a child that is not reaped before its readers end.
    unsafe { libc::kill(h, libc::SIGKILL) };
}
