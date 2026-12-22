//! Run the stock adb for every command adb2 does not implement natively (ADR-0002 §2, ADR-0003).
//! Plain mode: same argv, same environment, no extra output, stock's exit status. On Unix that is
//! a real `exec`; on Windows there is no `exec`, so adb2 spawns stock with inherited stdio, waits,
//! and exits with the child's exit code (see `passthrough/windows.rs`).
//!
//! Lookup and recursion guard are shared by both hosts; only the platform primitives in `sys`
//! differ (executable test, file identity, PATH candidates, launch).
//!
//! Stock lookup:
//! - `$ADB2_STOCK_ADB` (empty = unset): a value that looks like a path (`sys::is_path_like`) is
//!   taken relative to the cwd; a bare name takes the first executable match along PATH. Being an
//!   explicit setting, there is no silent skip: if the match is adb2 itself, adb2 refuses with
//!   one stderr line.
//! - otherwise the first `adb` on PATH that we can execute and that is not adb2 itself (see
//!   `sys::file_id`). An empty PATH entry means the cwd (POSIX; skipped on Windows, see
//!   `passthrough/windows.rs`).
//! - otherwise the SDK's `platform-tools/adb` (non-interactive shells, agents, CI and IDE tasks
//!   often lack the PATH line of `~/.zshrc`; Android Studio does not touch PATH): `$ANDROID_HOME`,
//!   `$ANDROID_SDK_ROOT`, then the per-OS default SDK dir (`~/Library/Android/sdk` on macOS,
//!   `~/Android/Sdk` on Linux, `%LOCALAPPDATA%\Android\Sdk` on Windows). adb2 itself is skipped
//!   here too. The not-found error names every candidate tried.
//!
//! The launch target is always an absolute path. `ADB2_PASSTHROUGH_DEPTH` counts hops (missing or
//! garbage = 0) so a wrapper that re-runs adb2 stops at depth 5 instead of looping; stock adb
//! ignores the variable.

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[cfg(unix)]
#[path = "passthrough/unix.rs"]
mod sys;
#[cfg(windows)]
#[path = "passthrough/windows.rs"]
mod sys;

const STOCK_ENV: &str = "ADB2_STOCK_ADB";
const DEPTH_ENV: &str = "ADB2_PASSTHROUGH_DEPTH";
const MAX_DEPTH: u32 = 5;
/// After SIGTERM (a timeout) stock gets this long to go before it is killed outright.
const KILL_GRACE: std::time::Duration = std::time::Duration::from_millis(500);

fn fail(msg: String) -> ExitCode {
    let _ = writeln!(std::io::stderr(), "adb2: {msg}");
    ExitCode::from(1)
}

/// Absolute executable candidates named `name` along PATH, in order.
fn path_candidates(name: &OsStr) -> Vec<PathBuf> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let Some(path) = std::env::var_os("PATH") else {
        return Vec::new();
    };
    std::env::split_paths(&path)
        .filter(|d| sys::EMPTY_PATH_ENTRY_IS_CWD || !d.as_os_str().is_empty())
        .map(|d| if d.is_absolute() { d } else { cwd.join(d) })
        .flat_map(|d| {
            sys::candidate_names(name)
                .into_iter()
                .map(move |n| d.join(n))
        })
        .filter(|c| sys::can_execute(c))
        .collect()
}

fn depth() -> u32 {
    std::env::var(DEPTH_ENV)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// The SDK `platform-tools/adb` locations to try after PATH, in order, with the label of each
/// source (an unset variable is listed too, so the error says what was looked at). `env` reads
/// the environment, so a test can pass a fake one.
fn sdk_candidates(env: &dyn Fn(&str) -> Option<OsString>) -> Vec<(String, Option<PathBuf>)> {
    // a relative root is taken relative to the cwd, like `path_candidates` does
    let cwd = std::env::current_dir().unwrap_or_default();
    let tool = |root: PathBuf| cwd.join(root).join("platform-tools").join("adb");
    let from_var = |name: &str| (format!("${name}"), env(name).filter(|v| !v.is_empty()));
    let mut v: Vec<(String, Option<PathBuf>)> = ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
        .iter()
        .map(|n| {
            let (label, val) = from_var(n);
            (label, val.map(|r| tool(PathBuf::from(r))))
        })
        .collect();
    let default = if cfg!(windows) {
        env("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(|d| PathBuf::from(d).join("Android").join("Sdk"))
    } else {
        env("HOME").filter(|v| !v.is_empty()).map(|h| {
            let h = PathBuf::from(h);
            if cfg!(target_os = "macos") {
                h.join("Library").join("Android").join("sdk")
            } else {
                h.join("Android").join("Sdk")
            }
        })
    };
    v.push((
        if cfg!(windows) {
            "%LOCALAPPDATA%\\Android\\Sdk"
        } else if cfg!(target_os = "macos") {
            "~/Library/Android/sdk"
        } else {
            "~/Android/Sdk"
        }
        .to_string(),
        default.map(tool),
    ));
    v
}

/// `me` is None if adb2 cannot identify its own executable; then only the depth counter guards.
fn same_file(p: &Path, me: &Option<sys::FileId>) -> bool {
    me.is_some() && sys::file_id(p) == *me
}

/// Find the stock adb, or the one-line reason there is none.
fn resolve_stock_via(me: &Option<sys::FileId>) -> Result<(PathBuf, &'static str), String> {
    match std::env::var_os(STOCK_ENV).filter(|p| !p.is_empty()) {
        Some(v) => {
            let cands = if sys::is_path_like(&v) {
                let p = std::env::current_dir().unwrap_or_default().join(&v);
                sys::candidate_names(p.as_os_str())
                    .into_iter()
                    .map(PathBuf::from)
                    .collect()
            } else {
                path_candidates(&v)
            };
            match cands.into_iter().find(|c| sys::can_execute(c)) {
                Some(c) if same_file(&c, me) => Err(format!(
                    "${STOCK_ENV}={} points at adb2 itself",
                    v.to_string_lossy()
                )),
                Some(c) => Ok((c, "env")),
                None => Err(format!(
                    "${STOCK_ENV}={} is not an executable file",
                    v.to_string_lossy()
                )),
            }
        }
        None => {
            if let Some(c) = path_candidates(OsStr::new("adb"))
                .into_iter()
                .find(|c| !same_file(c, me))
            {
                return Ok((c, "path"));
            }
            let mut tried = vec![format!("${STOCK_ENV} (unset)"), "PATH (no adb)".to_string()];
            for (i, (label, path)) in sdk_candidates(&|k| std::env::var_os(k))
                .into_iter()
                .enumerate()
            {
                let Some(base) = path else {
                    tried.push(format!("{label} (unset)"));
                    continue;
                };
                let found = sys::candidate_names(base.as_os_str())
                    .into_iter()
                    .map(PathBuf::from)
                    .find(|c| sys::can_execute(c) && !same_file(c, me));
                match found {
                    Some(c) => {
                        return Ok((c, ["android_home", "android_sdk_root", "default_sdk"][i]));
                    }
                    None => {
                        let is_me = sys::candidate_names(base.as_os_str())
                            .into_iter()
                            .map(PathBuf::from)
                            .any(|c| sys::can_execute(&c) && same_file(&c, me));
                        let note = if is_me {
                            " (skipped: is adb2 itself)"
                        } else {
                            ""
                        };
                        tried.push(format!("{}{note}", base.display()));
                    }
                }
            }
            Err(format!(
                "stock adb not found; tried {}; set ${STOCK_ENV} to its path",
                tried.join(", ")
            ))
        }
    }
}

/// Locate stock and the next hop count, or the one-line reason adb2 cannot hand over.
fn prepare() -> Result<(PathBuf, &'static str, u32), String> {
    let depth = depth();
    if depth >= MAX_DEPTH {
        let hint = if std::env::var_os(STOCK_ENV).is_some() {
            format!("check that ${STOCK_ENV} is not a wrapper that runs adb2")
        } else {
            format!("set ${STOCK_ENV} to the stock adb")
        };
        return Err(format!(
            "adb2 re-ran itself {depth} times (a wrapper, or a copy of adb2 named adb on PATH or in an SDK platform-tools dir?); {hint}"
        ));
    }
    let me = std::env::current_exe().ok().and_then(|p| sys::file_id(&p));
    resolve_stock_via(&me).map(|(stock, via)| (stock, via, depth + 1))
}

/// Hand over to stock adb. Unix: replaces this process, only returns on failure. Windows: runs
/// stock to completion and exits with its code.
pub fn exec_stock(args: &[OsString]) -> ExitCode {
    match prepare() {
        Ok((stock, _, depth)) => sys::launch(&stock, args, depth),
        Err(msg) => fail(msg),
    }
}

/// Stops a stock child at `end`: SIGTERM, then (Windows: the same, there is no gentler way) a kill
/// after [`KILL_GRACE`] if it is still there. Uses the same `alive` protocol as the output pump, so
/// the pid it signals is never a recycled one. Dropping it (the child exited) cancels the timer.
struct Watchdog {
    fired: std::sync::Arc<std::sync::atomic::AtomicBool>,
    _stop: std::sync::mpsc::Sender<()>,
}

impl Watchdog {
    fn start(
        end: std::time::Instant,
        kill: sys::KillHandle,
        alive: std::sync::Arc<std::sync::Mutex<bool>>,
    ) -> Watchdog {
        use std::sync::atomic::Ordering::SeqCst;
        use std::sync::mpsc::RecvTimeoutError::Timeout;
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let fired = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = fired.clone();
        std::thread::spawn(move || {
            let left = end.saturating_duration_since(std::time::Instant::now());
            if !matches!(rx.recv_timeout(left), Err(Timeout)) {
                return;
            }
            {
                let alive = alive.lock().unwrap();
                if !*alive {
                    return;
                }
                flag.store(true, SeqCst);
                sys::terminate(kill);
            }
            if matches!(rx.recv_timeout(KILL_GRACE), Err(Timeout)) {
                // the guard stays held across the kill: the main thread clears `alive` under it
                // before it reaps, so the pid is never a recycled one
                let alive = alive.lock().unwrap();
                if *alive {
                    sys::kill(kill);
                }
            }
        });
        Watchdog { fired, _stop: tx }
    }

    fn fired(&self) -> bool {
        self.fired.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// Plain mode when adb2 has to outlive stock: run it with inherited stdio like the Unix `exec`
/// does (same argv and environment, stdin/stdout/stderr untouched, signals forwarded, stock's exit
/// status, or its fatal signal, becomes ours), but as a child. With a `budget` (`--timeout`), when
/// it runs out stock is stopped and the result is `adb2: timed out after <ms> ms`, exit 124.
///
/// `keep` is dropped once stock is gone and before adb2 ends, however it ends: re-raising a signal,
/// or `exit` on Windows, runs no destructor afterwards.
///
/// `raws_tty`: stock will put the terminal in raw mode (an interactive `shell`), so adb2 saves the
/// terminal state and puts it back if the timeout stops stock. For any other plan adb2 never touches it.
pub fn run_child<K>(
    args: &[OsString],
    budget: Option<crate::budget::Budget>,
    raws_tty: bool,
    keep: K,
) -> ExitCode {
    use std::sync::{Arc, Mutex};
    let (stock, _, depth) = match prepare() {
        Ok(x) => x,
        Err(msg) => return fail(msg),
    };
    sys::prepare();
    // stock puts an interactive terminal in raw mode and restores it only on a normal exit
    let tty = if raws_tty {
        sys::save_tty()
    } else {
        sys::no_tty()
    };
    let mut child = match std::process::Command::new(&stock)
        .args(args)
        .env(DEPTH_ENV, depth.to_string())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return fail(format!("cannot run {}: {e}", stock.display())),
    };
    let _guard = sys::track(&child);
    let alive = Arc::new(Mutex::new(true));
    let dog = budget.map(|b| {
        let dog = Watchdog::start(b.end(), sys::kill_handle(&child), alive.clone());
        (b, dog)
    });
    sys::wait_unreaped(&mut child);
    *alive.lock().unwrap() = false;
    sys::release();
    let status = child.wait();
    drop(keep);
    if let Some((budget, dog)) = &dog
        && dog.fired()
    {
        tty.restore();
        // a closed or broken stderr must not turn the timeout into a panic (`eprintln!` would)
        let _ = writeln!(std::io::stderr(), "adb2: {}", budget.message());
        return ExitCode::from(crate::budget::EXIT_TIMEOUT);
    }
    match status {
        Ok(s) => sys::exit_like(&s),
        Err(e) => fail(format!("cannot wait for {}: {e}", stock.display())),
    }
}

/// Start catching the signals that are forwarded to stock, before there is something on disk that
/// dying by one would leave behind. [`run_child`] and [`run_captured`] pass a pending one on.
pub fn forward_signals() {
    sys::prepare();
}

/// Undo [`forward_signals`] where no child follows: an `exec` would lose a signal that a handler
/// of ours had recorded. From here on one acts by itself again; one caught before is returned.
pub fn restore_signals() -> Option<i32> {
    sys::restore();
    sys::signal_received()
}

/// What a captured stock run produced (JSON mode, ADR-0003).
pub struct Captured {
    /// Stock's exit status; 128 + signal when it was killed by one (Unix), 255 otherwise unknown.
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// The signal adb2 itself received and forwarded to stock, if any.
    pub signal: Option<i32>,
    /// The signal that killed stock itself (Unix) when adb2 did not send it: not set after
    /// `over_cap` or `timed_out` (adb2's own kill), and `signal` is only what adb2 received.
    pub died_of: Option<i32>,
    /// More than `cap` bytes came out: stock was killed and the output is not kept.
    pub over_cap: bool,
    /// The budget ran out and stock was stopped; the output is what it had written by then.
    pub timed_out: bool,
    /// The budget ran out after stock had exited, with a pipe still open: more may have followed.
    pub cut: bool,
    /// The stock adb that was started and the candidate that found it (`env`, `path`, ...).
    pub stock: PathBuf,
    pub via: &'static str,
}

/// Once a captured `install` has exited, how long a pipe may stay empty before it is left. Only
/// `install`: behind another command a slow writer may still be at work, and would lose its output
/// or die of SIGPIPE. A process stock started can hold the pipe open long after: `inc-server` keeps stderr (it closes only stdin and
/// stdout, `client/incremental_server.cpp:740-741`, android-17.0.0_r2). Leaving it gives that
/// process EPIPE, not a signal: the stock client ignores SIGPIPE (`client/commandline.cpp:1557`).
const DRAIN_IDLE: std::time::Duration = std::time::Duration::from_millis(200);

/// Read one pipe into a buffer shared with the main thread, counting every byte against `cap`
/// (encoded size, see [`weight`]). Past the cap it kills the child, if it is still alive, and
/// stops. Sends `()` on `done` when it ends.
#[allow(clippy::too_many_arguments)]
fn pump(
    mut pipe: impl std::io::Read + Send + 'static,
    id: sys::PipeId,
    leave_when_idle: bool,
    buf: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    total: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    over: std::sync::Arc<std::sync::atomic::AtomicBool>,
    alive: std::sync::Arc<std::sync::Mutex<bool>>,
    cap: usize,
    kill: sys::KillHandle,
    done: std::sync::mpsc::Sender<()>,
) {
    use std::sync::atomic::Ordering::SeqCst;
    std::thread::spawn(move || {
        let mut chunk = vec![0u8; 64 * 1024];
        let mut quiet: Option<std::time::Instant> = None;
        loop {
            // Only an empty pipe ends the drain, so nothing stock wrote is left in it however
            // late this thread runs. `alive` is cleared once stock has exited.
            if leave_when_idle && !sys::readable(id, std::time::Duration::from_millis(20)) {
                if !*alive.lock().unwrap()
                    && quiet.get_or_insert_with(std::time::Instant::now).elapsed() >= DRAIN_IDLE
                {
                    break;
                }
                continue;
            }
            quiet = None;
            let n = match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            if total.fetch_add(crate::json::weigh(&chunk[..n]), SeqCst)
                + crate::json::weigh(&chunk[..n])
                > cap * 3
            {
                over.store(true, SeqCst);
                // the lock is held across the kill: the main thread clears `alive` (under the
                // same lock) before it reaps, so the pid is never a recycled one
                if *alive.lock().unwrap() {
                    sys::kill(kill);
                }
                break;
            }
            buf.lock().unwrap().extend_from_slice(&chunk[..n]);
        }
        let _ = done.send(());
    });
}

/// Run stock with stdout and stderr captured (at most `cap` bytes of encoded output in total),
/// stdin inherited, same argv and environment as a plain hand-over. Blocks until stock exits and
/// both pipes close. SIGINT/SIGTERM/SIGHUP (Unix) are forwarded to stock, so it is never orphaned;
/// a signal that arrives while waiting for the pipes to close (a grandchild holding them) ends the
/// wait after a short grace period.
///
/// With `end`, stock is stopped at that instant (SIGTERM, then a kill after 500 ms) and
/// [`Captured::timed_out`] is set; what it wrote until then is kept.
pub fn run_captured(
    args: &[OsString],
    cap: usize,
    end: Option<std::time::Instant>,
) -> Result<Captured, String> {
    use std::process::Stdio;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    };
    use std::time::{Duration, Instant};
    let install = {
        let split = crate::opts::split_json(args, &|_| None, None);
        split.command.is_some_and(|i| split.args[i] == "install")
    };
    let (stock, via, depth) = prepare()?;
    sys::prepare();
    let mut child = std::process::Command::new(&stock)
        .args(args)
        .env(DEPTH_ENV, depth.to_string())
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run {}: {e}", stock.display()))?;
    let _guard = sys::track(&child);
    let kill = sys::kill_handle(&child);
    let (out_buf, err_buf) = (
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let (total, over) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicBool::new(false)),
    );
    let alive = Arc::new(Mutex::new(true));
    let (tx, rx) = std::sync::mpsc::channel();
    let (stdout, stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let ids = (sys::pipe_id(&stdout), sys::pipe_id(&stderr));
    for (pipe, id, buf) in [
        (
            Box::new(stdout) as Box<dyn std::io::Read + Send>,
            ids.0,
            &out_buf,
        ),
        (Box::new(stderr), ids.1, &err_buf),
    ] {
        pump(
            pipe,
            id,
            install,
            buf.clone(),
            total.clone(),
            over.clone(),
            alive.clone(),
            cap,
            kill,
            tx.clone(),
        );
    }
    drop(tx);
    let dog = end.map(|end| Watchdog::start(end, kill, alive.clone()));
    // exit without reaping, then make the pid unreachable for signals and kills, then reap
    sys::wait_unreaped(&mut child);
    *alive.lock().unwrap() = false;
    sys::release();
    let status = child
        .wait()
        .map_err(|e| format!("cannot wait for {}: {e}", stock.display()))?;
    // wait for both readers; a signal or the end of the budget gets a grace period, not a hang
    let mut pending = 2;
    let timed_out = dog.as_ref().is_some_and(Watchdog::fired);
    let mut deadline: Option<Instant> = None;
    let mut cut = false;
    while pending > 0 {
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(()) => pending -= 1,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // `end` too: a process that keeps writing is never idle, and the watchdog is
                // done once stock has exited
                if timed_out
                    || sys::signal_received().is_some()
                    || end.is_some_and(|e| Instant::now() >= e)
                {
                    let d = *deadline.get_or_insert(Instant::now() + Duration::from_millis(200));
                    if Instant::now() >= d {
                        cut = end.is_some_and(|e| Instant::now() >= e);
                        break;
                    }
                }
            }
        }
    }
    let signal = sys::signal_received();
    #[cfg(unix)]
    let died_of = {
        use std::os::unix::process::ExitStatusExt;
        status.signal()
    };
    #[cfg(not(unix))]
    let died_of: Option<i32> = None;
    let sig_exit = died_of.map(|s| 128 + s);
    let over_cap = over.load(SeqCst);
    let died_of = died_of.filter(|_| !over_cap && !timed_out);
    let take = |b: &Arc<Mutex<Vec<u8>>>| std::mem::take(&mut *b.lock().unwrap());
    Ok(Captured {
        code: status.code().or(sig_exit).unwrap_or(255),
        stdout: take(&out_buf),
        stderr: take(&err_buf),
        signal,
        died_of,
        over_cap,
        timed_out,
        cut,
        stock,
        via,
    })
}

/// Plain mode: die of the signal adb2 received, as passthrough does (`cli-contract.md`, exit codes).
pub fn die_of_signal(n: i32) -> std::process::ExitCode {
    sys::die_of(n)
}

#[cfg(all(test, unix))]
mod tests {
    /// A handler left behind would record a signal that the following `exec` then loses.
    #[test]
    fn restoring_gives_the_forwarded_signals_back_their_default_action() {
        let now = || {
            [libc::SIGINT, libc::SIGTERM, libc::SIGHUP].map(|sig| {
                // SAFETY: only queries the current disposition.
                unsafe {
                    let mut old: libc::sigaction = std::mem::zeroed();
                    assert_eq!(libc::sigaction(sig, std::ptr::null(), &mut old), 0);
                    old.sa_sigaction
                }
            })
        };
        let before = now();
        super::forward_signals();
        assert_ne!(now(), before);
        assert_eq!(super::restore_signals(), None);
        assert_eq!(now(), before);
    }
}
