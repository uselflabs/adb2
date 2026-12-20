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

/// Install the forwarding handlers (before the child is spawned). A signal that was ignored on
/// entry stays ignored, as for stock and for plain mode: `nohup adb2 --json ...` must survive
/// SIGHUP (the child inherits the ignore too).
pub fn prepare() {
    for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: querying the current disposition (null new action) and installing `on_signal`,
        // an `extern "C"` function that only does async-signal-safe work.
        unsafe {
            let mut old: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(sig, std::ptr::null(), &mut old) == 0
                && old.sa_sigaction == libc::SIG_IGN
            {
                continue;
            }
            libc::signal(sig, on_signal as *const () as libc::sighandler_t);
        }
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
        // SAFETY: plain kill(2) on the child we spawned (not yet waited for).
        unsafe { libc::kill(pid, n) };
    }
    Guard
}

/// The signal adb2 received, if any.
pub fn signal_received() -> Option<i32> {
    Some(SIGNAL.load(Ordering::SeqCst)).filter(|&n| n != 0)
}

/// Wait for the child to exit WITHOUT reaping it: until [`release`] its pid cannot be reused, so a
/// late `kill(2)` from the handler or a reader thread hits at worst a zombie.
pub fn wait_unreaped(child: &mut std::process::Child) {
    loop {
        // SAFETY: `info` is plain data the call fills; P_PID with a live child pid; WNOWAIT leaves
        // the zombie for `Child::wait`.
        let r = unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            libc::waitid(
                libc::P_PID,
                child.id() as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        if r == 0 || std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return;
        }
    }
}

/// Stop signalling the child, before it is reaped: the handler is told with signals blocked, so no
/// handler can run between reading the pid and the `kill`.
pub fn release() {
    // SAFETY: standard sigprocmask block / store / restore of this thread's mask.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        let mut old: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            libc::sigaddset(&mut set, sig);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, &mut old);
        CHILD.store(0, Ordering::SeqCst);
        libc::pthread_sigmask(libc::SIG_SETMASK, &old, std::ptr::null_mut());
    }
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

/// Ask the child to stop (a timeout): SIGTERM, which a child may handle or ignore.
pub fn terminate(h: KillHandle) {
    // SAFETY: plain kill(2); the pid belongs to a child that is not reaped while its watchdog runs.
    unsafe { libc::kill(h, libc::SIGTERM) };
}

/// Our own end after a bounded plain run: stock's exit code, or the same fatal signal (so the
/// parent shell sees what `exec` would have shown). A signal that dumps core is not re-raised
/// (no second core dump or crash report): it becomes the shell's 128 + signal.
pub fn exit_like(s: &std::process::ExitStatus) -> ExitCode {
    use std::os::unix::process::ExitStatusExt;
    if let Some(n) = s.signal() {
        if !s.core_dumped() {
            // SAFETY: restore the default action for `n`, unblock it, and raise it on ourselves;
            // plain libc calls on integers and a zeroed sigset_t.
            unsafe {
                libc::signal(n, libc::SIG_DFL);
                let mut set: libc::sigset_t = std::mem::zeroed();
                libc::sigemptyset(&mut set);
                libc::sigaddset(&mut set, n);
                libc::pthread_sigmask(libc::SIG_UNBLOCK, &set, std::ptr::null_mut());
                libc::raise(n);
            }
        }
        return ExitCode::from((128 + n) as u8);
    }
    ExitCode::from(s.code().unwrap_or(255) as u8)
}
