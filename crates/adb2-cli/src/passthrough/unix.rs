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

/// Every signal whose default action ends the process, except SIGPIPE (the Rust runtime ignores
/// it) and SIGIO on macOS (discarded there): each is forwarded to stock, so none of them orphans
/// it. SIGKILL and SIGSTOP cannot be caught.
fn forwarded() -> Vec<libc::c_int> {
    #[allow(unused_mut)]
    let mut v = vec![
        libc::SIGINT,
        libc::SIGTERM,
        libc::SIGHUP,
        libc::SIGQUIT,
        libc::SIGUSR1,
        libc::SIGUSR2,
        libc::SIGALRM,
        libc::SIGVTALRM,
        libc::SIGPROF,
        libc::SIGXCPU,
        libc::SIGXFSZ,
    ];
    #[cfg(target_os = "macos")]
    v.push(libc::SIGEMT);
    #[cfg(any(target_os = "linux", target_os = "android"))]
    v.extend([libc::SIGIO, libc::SIGPWR, libc::SIGSTKFLT]);
    v
}

/// Signals whose default action dumps core or raises a crash report: a stock that dies of one is
/// not re-raised on adb2 (a second report under adb2's name); adb2 exits 128 + n instead.
fn is_core_signal(n: libc::c_int) -> bool {
    #[cfg(target_os = "macos")]
    if n == libc::SIGEMT {
        return true;
    }
    [
        libc::SIGQUIT,
        libc::SIGILL,
        libc::SIGTRAP,
        libc::SIGABRT,
        libc::SIGFPE,
        libc::SIGBUS,
        libc::SIGSEGV,
        libc::SIGSYS,
        libc::SIGXCPU,
        libc::SIGXFSZ,
    ]
    .contains(&n)
}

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
    for sig in forwarded() {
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

/// Undo [`prepare`]: what it caught gets its default action back (what was ignored still is).
pub fn restore() {
    for sig in forwarded() {
        // SAFETY: querying the current disposition and restoring the default one.
        unsafe {
            let mut old: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(sig, std::ptr::null(), &mut old) == 0
                && old.sa_sigaction == on_signal as *const () as libc::sighandler_t
            {
                libc::signal(sig, libc::SIG_DFL);
            }
        }
    }
}

/// What [`readable`] looks at.
pub type PipeId = std::os::fd::RawFd;

pub fn pipe_id(pipe: &impl std::os::fd::AsRawFd) -> PipeId {
    pipe.as_raw_fd()
}

/// Waits up to `wait` for a read that would not block: data, end of file or an error.
pub fn readable(fd: PipeId, wait: std::time::Duration) -> bool {
    let mut p = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        // SAFETY: one initialised pollfd, and the count says one.
        let r = unsafe { libc::poll(&mut p, 1, wait.as_millis() as libc::c_int) };
        if r >= 0 {
            return r > 0;
        }
        // a forwarded signal interrupts the wait; any other error is the read's to report
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return true;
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
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let r = unsafe {
            libc::waitid(
                libc::P_PID,
                child.id() as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        // macOS reports CLD_STOPPED / CLD_CONTINUED even without WSTOPPED / WCONTINUED
        if r == 0 && matches!(info.si_code, libc::CLD_STOPPED | libc::CLD_CONTINUED) {
            // consume that stop / continue report (it does not reap), then wait on
            let mut x: libc::siginfo_t = unsafe { std::mem::zeroed() };
            unsafe {
                libc::waitid(
                    libc::P_PID,
                    child.id() as libc::id_t,
                    &mut x,
                    libc::WSTOPPED | libc::WCONTINUED | libc::WNOHANG,
                )
            };
            continue;
        }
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
        for sig in forwarded() {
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
            return die_of(n);
        }
        return ExitCode::from((128 + n) as u8);
    }
    ExitCode::from(s.code().unwrap_or(255) as u8)
}

/// Die of signal `n` as plain passthrough does (unless it is a core-dump signal, which becomes
/// the shell's 128 + n instead of a second crash report). Returns only when `n` is not re-raised.
pub fn die_of(n: i32) -> ExitCode {
    if !is_core_signal(n) {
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
    ExitCode::from((128 + n) as u8)
}

/// The terminal settings of stdin, if it is a terminal.
pub struct Tty(Option<libc::termios>);

/// Nothing to restore.
pub fn no_tty() -> Tty {
    Tty(None)
}

pub fn save_tty() -> Tty {
    // SAFETY: tcgetattr into zeroed storage on fd 0; it fails with ENOTTY when stdin is no tty.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        Tty((libc::tcgetattr(0, &mut t) == 0).then_some(t))
    }
}

impl Tty {
    /// Put the saved settings back after stock was stopped mid-session (it restores only on a
    /// normal exit). Only if it is ours to do:
    ///
    /// - adb2 is in the terminal's foreground process group (a background job leaves the terminal
    ///   to whatever is in the foreground), and
    /// - the terminal is in exactly the state stock's `stdin_raw_init` leaves it in
    ///   (`cfmakeraw`, VMIN 1, VTIME 0; `commandline.cpp:277-289`), so a terminal that anyone else
    ///   changed is not touched.
    ///
    /// SIGTTOU is not ignored: in the foreground it cannot arise.
    pub fn restore(&self) {
        let Some(saved) = &self.0 else { return };
        // SAFETY: tcgetpgrp / getpgrp take no pointers; tcgetattr fills zeroed storage and
        // tcsetattr reads a termios we own, both on fd 0.
        unsafe {
            if libc::tcgetpgrp(0) != libc::getpgrp() {
                return;
            }
            let mut now: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(0, &mut now) != 0 || !termios_eq(&now, &stock_raw(saved)) {
                return;
            }
            libc::tcsetattr(0, libc::TCSAFLUSH, saved);
        }
    }
}

/// The settings stock's `stdin_raw_init` derives from `saved`.
fn stock_raw(saved: &libc::termios) -> libc::termios {
    let mut t = *saved;
    // SAFETY: cfmakeraw only edits the struct it is given.
    unsafe { libc::cfmakeraw(&mut t) };
    t.c_cc[libc::VTIME] = 0;
    t.c_cc[libc::VMIN] = 1;
    t
}

fn termios_eq(a: &libc::termios, b: &libc::termios) -> bool {
    a.c_iflag == b.c_iflag
        && a.c_oflag == b.c_oflag
        && a.c_cflag == b.c_cflag
        && a.c_lflag == b.c_lflag
        && a.c_cc == b.c_cc
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;
    use std::time::Duration;

    extern "C" fn nothing(_: libc::c_int) {}

    /// A signal that interrupts the wait says nothing about the pipe: reading then would block.
    #[test]
    fn an_interrupted_wait_is_not_readable() {
        let (reader, _writer) = std::io::pipe().unwrap();
        // SAFETY: a handler that does nothing, for a signal nothing else here uses.
        unsafe {
            let mut act: libc::sigaction = std::mem::zeroed();
            act.sa_sigaction = nothing as *const () as libc::sighandler_t;
            assert_eq!(
                libc::sigaction(libc::SIGUSR1, &act, std::ptr::null_mut()),
                0
            );
        }
        // SAFETY: the id of this thread, which outlives the one that signals it.
        let me = unsafe { libc::pthread_self() };
        let poke = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            // SAFETY: `me` is alive until it has joined this thread.
            unsafe { libc::pthread_kill(me, libc::SIGUSR1) };
        });
        assert!(!readable(reader.as_raw_fd(), Duration::from_millis(500)));
        poke.join().unwrap();
    }
}
