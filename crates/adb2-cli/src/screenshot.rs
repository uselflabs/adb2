//! `adb2 screenshot [-o FILE]` (#74): one PNG of the screen, by the fastest route that is exact.
//!
//! Default route (`auto`): the resident helper's capture op when the host has a record of one
//! (#169, [`crate::shot_helper`]), else the native route, else stock.
//!
//! Native route: `screencap | adb2-agent encode png-fast` in one `shell,v2` call
//! ([`adb2_core::screenshot`]), pixel-identical to stock's `screencap -p` (`docs/research/screen-ui.md`
//! section 2 B). Anything that is not certain falls back to the stock recipe
//! `exec-out screencap -p` and says why (`fallback_reason`): shell v2 missing, no agent for the
//! ABI, a root adbd, a frame format the encoder is not verified for, a cut-short `screencap`, extra
//! `screencap` flags. A screenshot only reads the device, so stock may run after a failed attempt
//! (the double-run rule of ADR-0004 point 2 concerns commands that change the device).
//!
//! Output is only ever a PNG that passed [`adb2_core::screenshot::check_png`], written to `-o`
//! through a temporary file and a rename (`/dev/null` is written directly; any other device, a pipe,
//! socket or directory is a usage error), so a failure never leaves a truncated file behind and
//! never loses the old one.
//! Plain mode of `exec-out screencap -p` itself is untouched: it stays stock's bytes (ADR-0003).
//! Every wait is bounded: `--timeout`, else [`DEFAULT_BUDGET_MS`] for the whole run.

use crate::budget::{Budget, EXIT_TIMEOUT};
use crate::json::{self, Kind};
use crate::opts::{self, Plan, Split};
use crate::route::Via;
use crate::shot_helper::{self, Host};
use adb2_core::agent::AgentError;
use adb2_core::agent::resident::StateDir;
use adb2_core::screenshot::{self, Shot, ShotError};
use adb2_core::transport::{Error, Server};
use std::ffi::{OsStr, OsString};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// The whole run when `--timeout` is not given: connect, a cold agent push, capture, encode.
const DEFAULT_BUDGET_MS: u64 = 30_000;

/// How long a cold call waits for the agent install after stock has delivered the shot. A push
/// that is already in its last moments (the agent is ~1 MB; the emulator and fast USB finish it
/// while stock is still encoding) completes inside this; anything slower would cost the caller
/// more than the next call saves, so it is abandoned (then remembered: see `SLOW_LINK_MEMORY`).
/// An inline install costs stock + this (also cut at `--timeout`) + the cleanup of an abandoned
/// push, which the run's `--timeout` deadline bounds. The exceptions wait for the install
/// instead: see [`Run::cold`].
const INSTALL_GRACE: Duration = Duration::from_millis(200);

/// How long an abandoned push is remembered: the next cold call for that device (and agent
/// build) then lets the install finish, so a slow link costs one slow call, not a loop.
const SLOW_LINK_MEMORY: Duration = Duration::from_secs(3600);

/// The hard deadline of the agent install in the detached process a cold call leaves behind (the
/// helper start after it has its own time: [`Run::helper`]). A push over a slow
/// USB link takes seconds, never half a minute; a helper that is still running then is stuck and
/// must not outlive its welcome on the user's machine. `ADB2_BG_DEADLINE_MS` overrides it (tests).
const HELPER_DEADLINE: Duration = Duration::from_secs(30);

/// `(capture, install)` deadlines of a run that ends at `end`. A capture owns the whole run: only
/// an install, which can leave a temporary file to remove, stops early (300 ms, at most a quarter
/// of what is left) so that cleanup still fits inside `--timeout`.
fn deadlines(end: Instant, now: Instant) -> (Instant, Instant) {
    let reserve = Duration::from_millis(300).min(end.saturating_duration_since(now) / 4);
    (end, end - reserve)
}

/// The helper's deadline: [`HELPER_DEADLINE`], or a shorter one from `ADB2_BG_DEADLINE_MS`. The
/// override exists so tests need not wait half a minute; it is read only in debug builds (the
/// ones `cargo test` runs) and can never lengthen the deadline, so a release binary has no way to
/// turn the hard limit off.
fn helper_total(env: Option<&str>) -> Duration {
    match env.and_then(|v| v.parse().ok()) {
        Some(ms) if cfg!(debug_assertions) => Duration::from_millis(ms).min(HELPER_DEADLINE),
        _ => HELPER_DEADLINE,
    }
}

/// How often a cold call may start a helper for one device: one per this window, so a helper that
/// keeps failing (no agent for the ABI, unauthorised device) is not respawned on every call. The
/// length of the resident agent's own start window (`resident::LOCK_WINDOW`).
const HELPER_RESPAWN: Duration = Duration::from_secs(30);

/// A host-side record that never expires by itself: it is cleared when the device stops matching.
const RECORD_FOREVER: Duration = Duration::from_secs(10 * 365 * 24 * 3600);

/// How long an agent that failed to execute (126/127) is skipped before the warm probe is tried
/// again. Not keyed by boot id: reading it is a device round trip, the very cost the skip saves,
/// and a reboot does not make a `noexec` mount or a wrong loader work. Same length as
/// `UNSUPPORTED_BACKOFF`, the resident agent's backoff for devices it cannot use.
const NOEXEC_BACKOFF: Duration = Duration::from_secs(600);

/// Stock's PNG, captured: a screenshot is a few MB (`screencap -p` of a 1080x2424 photo is 1.3 MB).
const STOCK_CAP: usize = 64 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
struct Args {
    /// A path is bytes, not text: kept as given all the way to the open call.
    output: Option<OsString>,
    /// Arguments that are not ours: they go to `screencap` as written, which only stock does.
    extra: Vec<OsString>,
}

const USAGE: &str = "usage: screenshot [-o FILE|-]  (other arguments go to `screencap -p` and force the stock route)";

/// Global options that `screencap` has no use for, so that after `screenshot` they can only be a
/// mistake. `-d` is left out on purpose: it is a real `screencap` option (screencap's getopt string is
/// `apjhd:`, `screencap.cpp:89-96,291`, android-17.0.0_r2; `-P` is not one, but nothing here
/// needs it).
fn is_global_option(w: &OsStr) -> bool {
    let b = w.as_encoded_bytes();
    [
        &b"--json"[..],
        b"--via",
        b"--timeout",
        b"--idle-timeout",
        b"-s",
    ]
    .iter()
    .any(|g| b == *g || (b.starts_with(g) && b.get(g.len()) == Some(&b'=')))
}

fn parse(rest: &[&OsStr]) -> Result<Args, String> {
    let mut a = Args {
        output: None,
        extra: Vec::new(),
    };
    let mut it = rest.iter();
    while let Some(&w) = it.next() {
        let given_twice = |name: &str| format!("{name} is given twice. {USAGE}");
        if w == "-o" || w == "--output" {
            if a.output.is_some() {
                return Err(given_twice(&w.to_string_lossy()));
            }
            let v = it
                .next()
                .ok_or_else(|| format!("{} needs a file name. {USAGE}", w.to_string_lossy()))?;
            a.output = Some((*v).to_owned());
        } else if let Some(v) = w.as_encoded_bytes().strip_prefix(b"--output=") {
            if a.output.is_some() {
                return Err(given_twice("--output"));
            }
            // SAFETY: `v` is what follows an ASCII prefix of an OsStr's encoded bytes, a split the
            // `OsStr::from_encoded_bytes_unchecked` contract allows.
            a.output = Some(unsafe { OsStr::from_encoded_bytes_unchecked(v) }.to_owned());
        } else if is_global_option(w) {
            return Err(format!(
                "'{}' is a global option: put it before `screenshot` (adb2 {} screenshot ...), or it would be passed to screencap. {USAGE}",
                w.to_string_lossy(),
                w.to_string_lossy()
            ));
        } else {
            a.extra.push(w.to_owned());
        }
    }
    if a.output.as_deref() == Some(OsStr::new("")) {
        return Err(format!("the output file name is empty. {USAGE}"));
    }
    Ok(a)
}

/// `Some(code)` when the command is `screenshot`. Under the name `adb` it never is (stock has no
/// such command and must answer it).
pub fn try_run(
    split: &Split,
    argv0: Option<&std::ffi::OsStr>,
    started: Instant,
) -> Option<ExitCode> {
    if opts::invoked_as_adb(argv0) || split.word()? != "screenshot" {
        return None;
    }
    let at = split.command?;
    let rest: Vec<&OsStr> = split.args[at + 1..]
        .iter()
        .map(OsString::as_os_str)
        .collect();
    if split.server_mode {
        return Some(usage(
            split,
            "'screenshot' does not take the global 'server' / 'fork-server' word",
        ));
    }
    if rest.first() == Some(&OsStr::new("--install-agent-background")) {
        let (install, start_helper) = match rest.get(1..) {
            Some([]) => (true, false),
            Some([w]) if *w == "--start-helper" => (true, true),
            Some([w]) if *w == "--start-helper-only" => (false, true),
            _ => return Some(usage(split, USAGE)),
        };
        let args = Args {
            output: None,
            extra: Vec::new(),
        };
        let run = Run {
            split,
            args: &args,
            budget: Budget::new(HELPER_DEADLINE.as_millis() as u64, started),
            started,
            serial: std::cell::OnceCell::new(),
            key: std::cell::OnceCell::new(),
            no_state: std::cell::Cell::new(false),
        };
        return Some(run.helper(install, start_helper));
    }
    let args = match parse(&rest) {
        Ok(a) => a,
        Err(m) => return Some(usage(split, &m)),
    };
    if split.via == Via::Native && !args.extra.is_empty() {
        return Some(usage(
            split,
            &format!(
                "--via native: screencap arguments ({}) have no native path; drop them or use --via stock",
                extras(&args.extra)
            ),
        ));
    }
    if split.via == Via::Agent && !args.extra.is_empty() {
        return Some(usage(
            split,
            &format!(
                "--via agent: screencap arguments ({}) have no helper path; drop them or use --via stock",
                extras(&args.extra)
            ),
        ));
    }
    if split.json && args.output.as_deref().is_none_or(|o| o == "-") {
        return Some(usage(
            split,
            "--json prints one envelope on stdout, so the PNG needs a file: screenshot -o FILE",
        ));
    }
    // `--json` owns stdout for its envelope: a file that is stdout (`/dev/stdout`, `/dev/fd/1`, a
    // symlink or the redirect target itself) would be overwritten by it or would corrupt it.
    if split.json
        && args
            .output
            .as_deref()
            .is_some_and(|o| names_stdout(Path::new(o), 1))
    {
        return Some(usage(
            split,
            "--json prints its envelope on stdout, so -o must not name stdout; give another file",
        ));
    }
    if let Some(o) = args.output.as_deref().filter(|o| *o != "-")
        && let Err(m) = check_target(Path::new(o))
    {
        return Some(usage(split, &m));
    }
    if refuses_tty(args.output.as_deref(), std::io::stdout().is_terminal()) {
        return Some(usage(
            split,
            "refusing to write a PNG to the terminal; use -o FILE or redirect stdout",
        ));
    }
    let run = Run {
        split,
        args: &args,
        budget: Budget::new(split.timeout_ms.unwrap_or(DEFAULT_BUDGET_MS), started),
        started,
        serial: std::cell::OnceCell::new(),
        key: std::cell::OnceCell::new(),
        no_state: std::cell::Cell::new(false),
    };
    Some(run.go())
}

/// The agent binary for a Rust target triple, from the agent folder.
fn agent_file(triple: &str) -> Option<Vec<u8>> {
    std::fs::read(crate::serve::agent_dir()?.join(format!("adb2-agent-{triple}"))).ok()
}

/// The PNG goes to stdout for no `-o` and for `-o -`.
fn refuses_tty(output: Option<&OsStr>, stdout_is_tty: bool) -> bool {
    stdout_is_tty && output.is_none_or(|o| o == "-")
}

fn extras(extra: &[OsString]) -> String {
    extra
        .iter()
        .map(|a| a.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `--json` owns stdout: does `-o path` name it? `/dev/null` is allowed even then (nothing is lost).
#[cfg(unix)]
fn names_stdout(path: &Path, fd: i32) -> bool {
    !is_dev_null(path) && is_same_file_as_fd(path, fd)
}
#[cfg(not(unix))]
fn names_stdout(_path: &Path, _fd: i32) -> bool {
    false
}

#[cfg(not(unix))]
fn is_dev_null(_path: &Path) -> bool {
    false
}

#[cfg(unix)]
fn is_dev_null(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(path), std::fs::metadata("/dev/null")) {
        (Ok(a), Ok(b)) => (a.dev(), a.ino()) == (b.dev(), b.ino()),
        _ => false,
    }
}

/// Does `path` (symlinks followed) name the same file as open descriptor `fd`: same device and
/// inode. A path that does not exist is a different file.
#[cfg(unix)]
fn is_same_file_as_fd(path: &Path, fd: i32) -> bool {
    use std::os::fd::FromRawFd;
    use std::os::unix::fs::MetadataExt;
    let Ok(target) = std::fs::metadata(path) else {
        return false;
    };
    // macOS stats `/dev/stdout` as a devfs node, not as the file behind descriptor 1, so the
    // device and inode below cannot see it there; the names of descriptor 1 are checked as well.
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if fd == 1
        && ["/dev/stdout", "/dev/fd/1", "/proc/self/fd/1"]
            .iter()
            .any(|n| resolved == Path::new(n) || path == Path::new(n))
    {
        return true;
    }
    // SAFETY: `fd` is open for the whole call and ManuallyDrop never closes it.
    let f = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
    f.metadata()
        .is_ok_and(|m| (m.dev(), m.ino()) == (target.dev(), target.ino()))
}

fn usage(split: &Split, msg: &str) -> ExitCode {
    if split.json {
        return crate::json_run::usage(split, msg);
    }
    let _ = writeln!(std::io::stderr(), "adb2: {msg}");
    ExitCode::from(2)
}

struct Run<'a> {
    split: &'a Split,
    args: &'a Args,
    budget: Budget,
    started: Instant,
    /// The one device behind the selector, resolved at most once.
    serial: std::cell::OnceCell<Option<String>>,
    key: std::cell::OnceCell<Option<(String, String)>>,
    /// The state directory cannot be written: no record can prove an install.
    no_state: std::cell::Cell<bool>,
}

/// A finished PNG and how it was made.
struct Done {
    png: Vec<u8>,
    width: u32,
    height: u32,
    via: &'static str,
    /// Native only: the agent had to be pushed first.
    pushed: Option<bool>,
    /// Cold default route only: the agent was installed while stock took this shot.
    installed: Option<bool>,
}

impl Done {
    /// From the resident helper's capture.
    fn agent(png: Vec<u8>, width: u32, height: u32) -> Self {
        Done {
            png,
            width,
            height,
            via: "agent",
            pushed: None,
            installed: None,
        }
    }
}

struct Failed {
    kind: Kind,
    message: String,
    /// A command's exit code, when one ran and ended non-zero (status 20).
    exit_code: Option<i32>,
    via: &'static str,
    /// Stock adb could not be started at all (not found, recursion guard), as opposed to running
    /// and failing.
    stock_unavailable: bool,
}

impl Failed {
    fn new(kind: Kind, message: String, via: &'static str) -> Self {
        Failed {
            kind,
            message,
            exit_code: None,
            via,
            stock_unavailable: false,
        }
    }

    fn status(&self) -> u8 {
        if self.exit_code.is_some() {
            20
        } else {
            self.kind.exit()
        }
    }
}

/// How the background agent install ended.
enum Install {
    /// Installed and run once; whether a push was needed.
    Done(bool),
    /// On the device but the shell cannot run it.
    ExecFailed(String),
    /// The install ran into the run's deadline.
    TimedOut,
    Failed(String),
}

fn timed_out(e: &AgentError) -> bool {
    matches!(e, AgentError::Timeout) || matches!(e, AgentError::Transport(t) if t.is_timeout())
}

/// `ADB2_NO_BACKGROUND=1`: adb2 never installs the agent itself (no helper, no inline install);
/// the user installs it with `adb2 agent up`.
fn background_off() -> bool {
    std::env::var_os("ADB2_NO_BACKGROUND").is_some_and(|v| v == "1")
}

fn not_installed(why: &str) -> String {
    format!(
        "agent-not-installed: {why}; ADB2_NO_BACKGROUND is set, so adb2 does not install the agent; run `adb2 agent up` to install it; this shot by stock `exec-out screencap -p`"
    )
}

/// The record `screenshot` keeps that the agent is installed and runs on a device: key and flag.
fn install_key(server: std::net::SocketAddr, serial: &str) -> String {
    let files: Vec<String> = screenshot::load_bins(&agent_file)
        .iter()
        .map(|b| adb2_core::agent::remote_path(b))
        .collect();
    format!("{server:?}|{serial}|{}", files.join(","))
}

/// `adb2 agent up` deploys the same content-addressed file (`adb2_core::agent::deploy`) and runs
/// it, which is what the record claims: write it so the next `screenshot` is warm.
pub fn record_install(server: std::net::SocketAddr, serial: &str) {
    if let Some(d) = StateDir::from_env() {
        d.flag(&format!("installed|{}", install_key(server, serial)));
    }
}

/// What a host-side flag is about: the server, the device the server resolved the selector to
/// (never `Selector::Any` itself: two devices behind one server must not share a flag) and the
/// agent file names (content-addressed, so a new agent build starts clean). `None` when the
/// server cannot name one device; then nothing is flagged or skipped.
fn device_serial(srv: &Server, n: &opts::NativeShell) -> Option<String> {
    match &n.selector {
        adb2_proto::smart::Selector::Serial(s) => Some(s.clone()),
        sel => srv
            .serialno(sel)
            .ok()
            .filter(|s| !s.is_empty() && s != "unknown"),
    }
}

fn flag(key: &Option<String>, what: &str) {
    if let (Some(k), Some(d)) = (key, StateDir::from_env()) {
        d.flag(&format!("{what}|{k}"));
    }
}

fn unflag(key: &Option<String>, what: &str) {
    if let (Some(k), Some(d)) = (key, StateDir::from_env()) {
        d.unflag(&format!("{what}|{k}"));
    }
}

fn flagged(key: &Option<String>, what: &str, window: Duration) -> bool {
    matches!((key, StateDir::from_env()), (Some(k), Some(d)) if d.flagged_within(&format!("{what}|{k}"), window))
}

/// What the native attempt left to decide.
enum Native {
    /// The agent is not on the device (or not usable): this shot goes to stock while it is installed.
    NeedsAgent(String),
    Done(Done),
    /// The host has no record of this agent build on this device: no probe, stock takes the shot
    /// and a detached helper installs the agent (the serial it will be told).
    Unseen(String),
    /// The agent file is on the device but cannot be executed: stock takes the shot, no install.
    ExecFailed(String),
    /// Nothing usable came out of it; stock may take over, with this as the `fallback_reason`.
    Decline(String),
    Fail(Failed),
}

impl Run<'_> {
    fn serial(&self, srv: &Server, n: &opts::NativeShell) -> Option<String> {
        self.serial.get_or_init(|| device_serial(srv, n)).clone()
    }

    fn device_key(&self, srv: &Server, n: &opts::NativeShell) -> Option<(String, String)> {
        self.key
            .get_or_init(|| {
                let serial = self.serial(srv, n)?;
                let key = install_key(n.server, &serial);
                Some((serial, key))
            })
            .clone()
    }

    /// What the host remembers about this device's helper; `None` where no device or no state
    /// directory can be named.
    fn helper_host(&self) -> Option<(opts::NativeShell, Host)> {
        let n = self.device().ok()?;
        let server = Server::new(n.server).with_deadline(self.budget.deadline());
        let host = Host::new(n.server, &self.serial(&server, &n)?)?;
        Some((n, host))
    }

    /// `--via agent`: the helper or an error.
    fn agent(&self) -> Result<Done, Failed> {
        let fail = |k, m: String| Failed::new(k, m, "agent");
        let n = self
            .device()
            .map_err(|why| fail(Kind::Usage, format!("--via agent: {why}")))?;
        let host = self.helper_host();
        match shot_helper::explicit(
            n.server,
            &n.selector,
            host.as_ref().map(|h| &h.1),
            self.budget.end(),
        ) {
            Ok((png, width, height)) => Ok(Done::agent(png, width, height)),
            Err(shot_helper::ExplicitError::Device(m)) => Err(fail(
                json::classify_fail(&m),
                String::from_utf8_lossy(&m).into_owned(),
            )),
            Err(shot_helper::ExplicitError::Timeout) => {
                Err(fail(Kind::Timeout, self.budget.message()))
            }
            Err(shot_helper::ExplicitError::Other(m)) => Err(fail(Kind::Server, m)),
        }
    }

    fn go(&self) -> ExitCode {
        // the default route only: a recorded helper first, else today's route, after which a
        // detached step may start one
        let mut host = None;
        let mut helper_reason = None;
        if self.split.via == Via::Auto && self.args.extra.is_empty() {
            host = self.helper_host();
            if let Some((n, h)) = &host {
                match shot_helper::warm(h, &n.selector, self.budget.end()) {
                    shot_helper::Warm::Png(png, width, height) => {
                        crate::via::note("agent");
                        return self.deliver(Done::agent(png, width, height), None).0;
                    }
                    shot_helper::Warm::Failed(why) => helper_reason = Some(why),
                    shot_helper::Warm::NoRecord => h.note_shot(),
                }
            }
        }
        let mut helper: Option<String> = None;
        let (res, reason) = match self.split.via {
            Via::Agent => (self.agent(), None),
            Via::Stock => (self.stock(), Some("--via stock".to_owned())),
            _ if !self.args.extra.is_empty() => (
                self.stock(),
                Some(format!(
                    "screencap arguments ({}) have no native path; ran stock `exec-out screencap -p`",
                    extras(&self.args.extra)
                )),
            ),
            via => match self.native() {
                Native::Done(d) => (Ok(d), None),
                Native::Fail(f) => (Err(f), None),
                Native::NeedsAgent(why) if background_off() => (
                    self.stock().map(|mut d| {
                        d.installed = Some(false);
                        d
                    }),
                    Some(not_installed(&why)),
                ),
                Native::NeedsAgent(why) => self.cold(&why),
                Native::Unseen(_) if background_off() => (
                    self.stock().map(|mut d| {
                        d.installed = Some(false);
                        d
                    }),
                    Some(not_installed("no record of an installed agent")),
                ),
                Native::Unseen(serial) => {
                    let shot = self.stock();
                    if shot.as_ref().is_err_and(|f| f.stock_unavailable) {
                        // no stock to serve the shot: the install is the way to one
                        self.cold("no record of an installed agent")
                    } else {
                        if shot.is_ok() {
                            helper = Some(serial);
                        }
                        (
                            shot.map(|mut d| {
                                d.installed = Some(false);
                                d
                            }),
                            Some(
                                "agent-installing-background: no record of an installed agent; this shot by stock `exec-out screencap -p`, the agent lands within ~0.5 s of the call (measured on A04)"
                                    .to_owned(),
                            ),
                        )
                    }
                }
                Native::ExecFailed(why) if via == Via::Native => (
                    Err(Failed::new(
                        Kind::Server,
                        format!("--via native: {why}; not handed to stock"),
                        "native",
                    )),
                    None,
                ),
                Native::ExecFailed(why) => (
                    self.stock().map(|mut d| {
                        d.installed = Some(false);
                        d
                    }),
                    Some(format!(
                        "agent-exec-failed: {why}; ran stock `exec-out screencap -p`"
                    )),
                ),
                Native::Decline(why) if via == Via::Native => (
                    Err(Failed::new(
                        Kind::Server,
                        format!("--via native: {why}; not handed to stock"),
                        "native",
                    )),
                    None,
                ),
                Native::Decline(why) => (
                    self.stock(),
                    Some(format!(
                        "native route declined ({why}); ran stock `exec-out screencap -p`"
                    )),
                ),
            },
        };
        // the route's own reason stays first: the contract names them by how they start
        let reason = match (reason, helper_reason) {
            (Some(r), Some(h)) => Some(format!("{r}; {h}")),
            (r, h) => r.or(h),
        };
        let (code, delivered) = match res {
            Ok(d) => {
                crate::via::note(d.via);
                self.deliver(d, reason.as_deref())
            }
            Err(f) => {
                crate::via::note(f.via);
                (self.fail(&f, reason.as_deref()), false)
            }
        };
        let start = host
            .filter(|(_, h)| delivered && !background_off() && h.wants_start())
            .and_then(|(n, h)| {
                h.note_shot();
                let server = Server::new(n.server).with_deadline(self.budget.deadline());
                self.serial(&server, &n)
            });
        // the agent is installed behind the caller's back only where it always was: after a shot
        // with no install record. Every other route has dealt with the agent itself.
        let (install, start_helper) = (helper.is_some(), start.is_some());
        if let Some(serial) = helper.or(start) {
            self.spawn_helper(&serial, install, start_helper);
        }
        code
    }

    /// After the shot is out: leave a detached `screenshot --install-agent-background` for this
    /// device (the resident agent's own background pattern: `resident::detach`, its own process
    /// group, stdio closed). At most one start per [`HELPER_RESPAWN`] per device and agent build,
    /// counted apart for a start without the agent install, which must not put off one with it.
    fn spawn_helper(&self, serial: &str, install: bool, start_helper: bool) {
        let dev = self
            .device()
            .ok()
            .and_then(|n| self.device_key(&Server::new(n.server), &n));
        let key = dev.map(|d| d.1);
        let window = if install { "bgspawn" } else { "shotspawn" };
        if flagged(&key, window, HELPER_RESPAWN) {
            return;
        }
        flag(&key, window);
        let mut tail = vec!["screenshot", "--install-agent-background"];
        if start_helper {
            tail.push(if install {
                "--start-helper"
            } else {
                "--start-helper-only"
            });
        }
        crate::resident::spawn_background(
            &self.split.args[..self.split.command.unwrap_or(0)],
            &["-s".to_owned(), serial.to_owned()],
            &tail,
        );
    }

    /// The detached process: (`install`) install the agent, then (`start_helper`) wait for a pause in the
    /// shots and bring up the capture helper. One at a time per device (the resident agent's
    /// per-device start lock), a hard deadline for all of it, no output, no device setting
    /// touched. Neither step's outcome stops the other.
    fn helper(&self, install: bool, start_helper: bool) -> ExitCode {
        let Ok(n) = self.device() else {
            return ExitCode::SUCCESS;
        };
        let (Some(state), adb2_proto::smart::Selector::Serial(serial)) =
            (StateDir::from_env(), &n.selector)
        else {
            return ExitCode::SUCCESS;
        };
        let Some(_one_at_a_time) = state.try_install_guard(serial) else {
            return ExitCode::SUCCESS;
        };
        let bg = std::env::var("ADB2_BG_DEADLINE_MS")
            .ok()
            .filter(|_| cfg!(debug_assertions));
        let agent_total = helper_total(bg.as_deref());
        let total = if start_helper && bg.is_none() {
            agent_total + shot_helper::START_DELAY_MAX + shot_helper::START_STEP
        } else {
            agent_total
        };
        let end = Instant::now() + total;
        // every device operation below has its own deadline; this is for anything that does not
        std::thread::spawn(move || {
            std::thread::sleep(total);
            std::process::exit(0);
        });
        if install {
            self.install_in_background(&n, Instant::now() + agent_total);
        }
        if start_helper
            && !background_off()
            && let Some(host) = Host::new(n.server, serial)
        {
            shot_helper::wait_for_quiet(
                shot_helper::start_delay(),
                shot_helper::START_DELAY_MAX,
                std::thread::sleep,
                |window| host.shot_within(window),
            );
            let step = end.min(Instant::now() + shot_helper::START_STEP);
            shot_helper::prove(&host, &n.selector, step);
        }
        ExitCode::SUCCESS
    }

    /// Install the agent, run it once, then write the install record. It stops quietly when the
    /// server or the device is gone, after removing its own temporary file.
    fn install_in_background(&self, n: &opts::NativeShell, end: Instant) {
        let total = end.saturating_duration_since(Instant::now());
        let by = adb2_core::transport::Deadline::at(end - (total / 5).min(Duration::from_secs(2)));
        let srv = Server::new(n.server).with_deadline(adb2_core::transport::Deadline::at(end));
        let key = self.device_key(&srv, n).map(|d| d.1);
        if flagged(&key, "installed", RECORD_FOREVER) {
            return;
        }
        let pushing = std::sync::atomic::AtomicBool::new(false);
        match screenshot::install_agent_tracked(&srv, &n.selector, &agent_file, by, &pushing) {
            Ok((path, _)) => match screenshot::verify_agent_runs(&srv, &n.selector, &path, by) {
                Ok(()) => flag(&key, "installed"),
                Err(ShotError::AgentExec { .. }) => flag(&key, "noexec"),
                Err(_) => {}
            },
            Err(_) if pushing.load(std::sync::atomic::Ordering::SeqCst) => {
                screenshot::remove_own_parts(
                    &Server::new(n.server),
                    &n.selector,
                    adb2_core::transport::Deadline::at(end),
                );
            }
            Err(_) => {}
        }
    }

    fn device(&self) -> Result<opts::NativeShell, String> {
        let mut probe: Vec<OsString> = self.split.args[..self.split.command.unwrap_or(0)].to_vec();
        probe.extend(["shell".into(), "true".into()]);
        match opts::plan(&probe, &|k| std::env::var_os(k)) {
            Plan::Shell(n) => Ok(n),
            Plan::Decline(why) => Err(format!("these global arguments have no native path: {why}")),
            _ => unreachable!("a `shell true` plan is a shell plan or a decline"),
        }
    }

    fn native(&self) -> Native {
        let n = match self.device() {
            Ok(n) => n,
            Err(why) => return Native::Decline(why),
        };
        let server = Server::new(n.server).with_deadline(self.budget.deadline());
        let dev = self.device_key(&server, &n);
        let key = dev.as_ref().map(|d| d.1.clone());
        if self.split.via != Via::Native
            && let Some((serial, _)) = &dev
            && !flagged(&key, "installed", RECORD_FOREVER)
        {
            // the background install proves itself by a record: without a writable state
            // directory it never could, so probe and install inline as before
            if StateDir::from_env().is_some_and(|d| d.writable()) {
                return Native::Unseen(serial.clone());
            }
            self.no_state.set(true);
        }
        if self.split.via != Via::Native && flagged(&key, "noexec", NOEXEC_BACKOFF) {
            return Native::ExecFailed(
                "the agent could not be executed on an earlier call; not probed again for 10 minutes"
                    .into(),
            );
        }
        let installing = std::sync::atomic::AtomicBool::new(false);
        let r = if self.split.via == Via::Native {
            // may not use stock: install the agent first when it is missing, then shoot
            screenshot::capture_png_tracked(
                &server,
                &n.selector,
                &agent_file,
                adb2_core::transport::Deadline::at(deadlines(self.budget.end(), Instant::now()).0),
                self.install_deadline(),
                &installing,
            )
        } else {
            screenshot::capture_warm(
                &server,
                &n.selector,
                &screenshot::load_bins(&agent_file),
                self.budget.deadline(),
            )
        };
        match r {
            Ok(Shot {
                png,
                width,
                height,
                pushed,
                ..
            }) => {
                if !flagged(&key, "installed", RECORD_FOREVER) {
                    flag(&key, "installed");
                }
                Native::Done(Done {
                    png,
                    width,
                    height,
                    via: "native",
                    pushed: Some(pushed),
                    installed: None,
                })
            }
            Err(ShotError::AgentMissing { exit, stderr }) => {
                // a record that the device no longer matches (wiped, reflashed): forget it
                unflag(&key, "installed");
                Native::NeedsAgent(format!(
                    "agent not usable on the device (exit {exit}{})",
                    if stderr.trim().is_empty() {
                        String::new()
                    } else {
                        format!(": {}", stderr.trim())
                    }
                ))
            }
            Err(e @ ShotError::AgentExec { .. }) => {
                flag(&key, "noexec");
                Native::ExecFailed(e.to_string())
            }
            Err(e) => {
                if installing.load(std::sync::atomic::Ordering::SeqCst) {
                    self.cleanup_parts(&n);
                }
                self.classify(e)
            }
        }
    }

    /// The inline install. Entry paths: a recorded agent that the device no longer has (probe
    /// miss, and not opted out); no writable state directory (every call probes, a miss lands
    /// here); stock cannot run at all. (With a writable state directory and no record, a call
    /// sends no probe and leaves the install to a detached helper, see [`Run::helper`];
    /// `ADB2_NO_BACKGROUND=1` never gets here.)
    ///
    /// Stock takes this shot while a second connection installs the agent. Once stock has
    /// delivered, the install gets [`INSTALL_GRACE`] more (never past `--timeout`); a push still
    /// running is then abandoned (the process exit closes its connection), the temporary file it
    /// may have left is removed by a command that is itself cut at `--timeout`, and the
    /// abandonment is remembered. Cost: stock + [`INSTALL_GRACE`] + that cleanup, which
    /// `--timeout`'s deadline bounds. Three cases wait for the install instead, bounded by
    /// `--timeout` minus a reserve for that cleanup: stock cannot run at all (the install is the
    /// only way to a shot), no writable state directory (nothing could remember an abandoned push,
    /// so every probe miss completes), and the next inline call after an abandoned push (a slow
    /// link then costs one slow call, not a loop; if that call's `--timeout` is too short for the
    /// push, the flag is kept and `fallback_reason` says `agent-install-timeout`).
    ///
    /// Limit: with no writable state directory and a push slower than `--timeout`, every call
    /// waits up to `--timeout` (there is nowhere to remember the failure). Remedies: a writable
    /// state directory, or `ADB2_NO_BACKGROUND=1` plus `adb2 agent up`.
    fn cold(&self, why: &str) -> (Result<Done, Failed>, Option<String>) {
        let Ok(n) = self.device() else {
            return (
                self.stock(),
                Some(format!("native route declined ({why}); ran stock")),
            );
        };
        let install_by = self.install_deadline();
        let (addr, sel, end) = (n.server, n.selector.clone(), self.budget.deadline());
        let (tx, rx) = std::sync::mpsc::channel();
        let pushing = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let pushing_in = pushing.clone();
        let key = self
            .device_key(&Server::new(addr).with_deadline(self.budget.deadline()), &n)
            .map(|d| d.1);
        // no writable state directory means no slow-link memory, so every probe miss completes
        let remembered = flagged(&key, "slowpush", SLOW_LINK_MEMORY);
        let slow = remembered || self.no_state.get();
        std::thread::spawn(move || {
            let srv = Server::new(addr);
            let r =
                screenshot::install_agent_tracked(&srv, &sel, &agent_file, install_by, &pushing_in);
            let out = match r {
                Ok((path, pushed)) => {
                    match screenshot::verify_agent_runs(&srv, &sel, &path, install_by) {
                        Ok(()) => Install::Done(pushed),
                        Err(e @ ShotError::AgentExec { .. }) => Install::ExecFailed(e.to_string()),
                        Err(ShotError::Agent(e)) if timed_out(&e) => Install::TimedOut,
                        Err(e) => Install::Failed(e.to_string()),
                    }
                }
                Err(e) => {
                    if pushing_in.load(std::sync::atomic::Ordering::SeqCst) {
                        screenshot::remove_own_parts(&srv, &sel, end);
                    }
                    if timed_out(&e) {
                        Install::TimedOut
                    } else {
                        Install::Failed(e.to_string())
                    }
                }
            };
            let _ = tx.send(out);
        });
        let shot = self.stock();
        let stock_down = shot.as_ref().is_err_and(|f| f.stock_unavailable);
        let waited = if stock_down || slow {
            rx.recv().ok()
        } else {
            let left = self.budget.end().saturating_duration_since(Instant::now());
            rx.recv_timeout(INSTALL_GRACE.min(left)).ok()
        };
        let mut reason = format!(
            "{}: {why}; this shot by stock `exec-out screencap -p`",
            if self.no_state.get() {
                "agent-installing-complete"
            } else if slow {
                "agent-installing-slow-link"
            } else {
                "agent-installing"
            }
        );
        if self.no_state.get() {
            reason.push_str("; no writable adb2 state directory, so no background helper and no slow-link memory: the install runs to completion after this shot");
        }
        let mut installed = false;
        let mut pushed = false;
        match waited {
            Some(Install::Done(p)) => {
                (installed, pushed) = (true, p);
                if remembered {
                    unflag(&key, "slowpush");
                }
                flag(&key, "installed");
            }
            Some(Install::TimedOut) => {
                reason = format!(
                    "agent-install-timeout: the install did not finish within --timeout; this shot by stock `exec-out screencap -p`{}",
                    if remembered {
                        " (the slow-link flag is kept: the next call tries the same way)"
                    } else {
                        ""
                    }
                );
            }
            Some(Install::ExecFailed(e)) => {
                flag(&key, "noexec");
                reason =
                    format!("agent-exec-failed: {e}; this shot by stock `exec-out screencap -p`");
            }
            Some(Install::Failed(e)) => reason.push_str(&format!("; agent install failed: {e}")),
            None if stock_down => reason.push_str("; the install thread ended without an answer"),
            None => {
                if pushing.load(std::sync::atomic::Ordering::SeqCst) {
                    self.cleanup_parts(&n);
                }
                flag(&key, "slowpush");
                reason.push_str(&format!(
                    "; agent install abandoned: not finished {} ms after the stock shot (the next call that installs inline lets it finish)",
                    INSTALL_GRACE.as_millis()
                ));
            }
        }
        if stock_down
            && installed
            && let Native::Done(mut d) = self.native()
        {
            d.pushed = Some(pushed);
            return (
                Ok(d),
                Some(format!(
                    "agent-installing: {why}; stock adb could not run, so the shot was taken natively after the install"
                )),
            );
        }
        let shot = shot.map(|mut d| {
            d.installed = Some(installed);
            d
        });
        (shot, Some(reason))
    }

    /// When an install must be finished: `--timeout` minus a short reserve (300 ms, at most a
    /// quarter of what is left) in which [`Run::cleanup_parts`] can still run inside the budget.
    fn install_deadline(&self) -> adb2_core::transport::Deadline {
        adb2_core::transport::Deadline::at(deadlines(self.budget.end(), Instant::now()).1)
    }

    /// Remove this process's temporary push files after an install was cut off or abandoned: one
    /// device command, cut at `--timeout` like everything else, and run only when this call
    /// started a push that did not finish.
    fn cleanup_parts(&self, n: &opts::NativeShell) {
        screenshot::remove_own_parts(&Server::new(n.server), &n.selector, self.budget.deadline());
    }

    fn classify(&self, e: ShotError) -> Native {
        let timed_out = |e: &Error| e.is_timeout();
        let timeout = || Native::Fail(Failed::new(Kind::Timeout, self.budget.message(), "native"));
        match e {
            ShotError::Agent(AgentError::Timeout) => timeout(),
            ShotError::Agent(AgentError::Transport(t)) if timed_out(&t) => timeout(),
            // the server named the problem (no such serial, several devices): JSON reports it
            // typed; plain declines, so stock runs, and its error is reported as `adb2: <message>`
            // with exit 1 (stock's own text and status are not passed through)
            ShotError::Agent(AgentError::Transport(Error::Fail(m))) if self.split.json => {
                Native::Fail(Failed::new(
                    json::classify_fail(&m),
                    String::from_utf8_lossy(&m).into_owned(),
                    "native",
                ))
            }
            other => Native::Decline(other.to_string()),
        }
    }

    /// `exec-out screencap -p [extra]` through stock, validated like the native result.
    #[cfg(any(unix, windows))]
    fn stock(&self) -> Result<Done, Failed> {
        let fail = |k, m: String| Failed::new(k, m, "stock-adb");
        let mut argv: Vec<OsString> = self.split.args[..self.split.command.unwrap_or(0)].to_vec();
        argv.extend(["exec-out".into(), "screencap".into(), "-p".into()]);
        argv.extend(self.args.extra.iter().cloned());
        let c = crate::passthrough::run_captured(&argv, STOCK_CAP, Some(self.budget.end()))
            .map_err(|m| {
                let mut f = fail(Kind::StockAdb, m);
                f.stock_unavailable = true;
                f
            })?;
        if c.timed_out {
            return Err(fail(Kind::Timeout, self.budget.message()));
        }
        if let Some(sig) = c.signal {
            return Err(fail(
                Kind::Interrupted,
                format!("interrupted by signal {sig}"),
            ));
        }
        if c.over_cap {
            return Err(fail(
                Kind::OutputLimit,
                "stock printed more than the screenshot cap".into(),
            ));
        }
        if let Some(n) = c.died_of {
            return Err(fail(
                Kind::StockAdb,
                format!("stock adb was killed by signal {n}"),
            ));
        }
        if c.code != 0 {
            let stderr = String::from_utf8_lossy(&c.stderr).trim_end().to_owned();
            let (kind, message) =
                json::classify_stock_stderr(&c.stderr).unwrap_or((Kind::Server, stderr.clone()));
            let mut f = fail(kind, message);
            // a device-selection error is typed; any other failure is stock's own status
            if kind == Kind::Server {
                f.exit_code = Some(c.code);
            }
            return Err(f);
        }
        match screenshot::check_png(&c.stdout) {
            Ok((width, height)) => Ok(Done {
                png: c.stdout,
                width,
                height,
                via: "stock-adb",
                pushed: None,
                installed: None,
            }),
            // `exec-out` has no exit status: a failed `screencap` shows up as text on stdout
            Err(why) => {
                let text = String::from_utf8_lossy(&c.stdout[..c.stdout.len().min(300)]);
                Err(fail(
                    Kind::Protocol,
                    format!(
                        "stock `exec-out screencap -p` produced no PNG ({why}): {}",
                        text.trim()
                    ),
                ))
            }
        }
    }

    #[cfg(not(any(unix, windows)))]
    fn stock(&self) -> Result<Done, Failed> {
        Err(Failed::new(
            Kind::StockAdb,
            "passthrough is not supported on this platform".into(),
            "stock-adb",
        ))
    }

    /// The exit code, and whether the PNG reached its target.
    fn deliver(&self, d: Done, reason: Option<&str>) -> (ExitCode, bool) {
        let target = self.args.output.as_deref().filter(|o| *o != "-");
        let written = match target {
            Some(path) => write_output(Path::new(path), &d.png),
            None => std::io::stdout()
                .lock()
                .write_all(&d.png)
                .and_then(|()| std::io::stdout().flush()),
        };
        if let Err(e) = written {
            let what = target.map_or("stdout".to_owned(), |p| {
                format!("'{}'", p.to_string_lossy())
            });
            let f = Failed::new(Kind::Server, format!("cannot write {what}: {e}"), d.via);
            return (self.fail(&f, reason), false);
        }
        if self.split.json {
            let mut s = self.head(true, Some(d.via), reason);
            s.push_str(&format!(
                ",\"path\":{},\"bytes\":{},\"width\":{},\"height\":{},\"format\":\"png\"",
                // display only: the file was written under its exact bytes
                json::string(&target.map_or("-".into(), |p| p.to_string_lossy())),
                d.png.len(),
                d.width,
                d.height
            ));
            if let Some(p) = d.pushed {
                s.push_str(&format!(",\"encoder\":\"png-fast\",\"agent_pushed\":{p}"));
            }
            if let Some(i) = d.installed {
                s.push_str(&format!(",\"agent_installed\":{i}"));
            }
            return (self.tail(s, 0), true);
        }
        (ExitCode::SUCCESS, true)
    }

    fn head(&self, ok: bool, via: Option<&str>, reason: Option<&str>) -> String {
        let mut s = format!("{{\"schema\":1,\"op\":\"screenshot\",\"ok\":{ok}");
        if let Some(v) = via {
            s.push_str(&format!(",\"via\":{}", json::string(v)));
        }
        if let Some(r) = reason {
            s.push_str(&format!(",\"fallback_reason\":{}", json::string(r)));
        }
        if let Some(serial) = &self.split.serial {
            s.push_str(&format!(",\"serial\":{}", json::string(serial)));
        }
        if let Some(id) = self.split.transport_id {
            s.push_str(&format!(",\"transport_id\":{id}"));
        }
        s
    }

    fn tail(&self, mut s: String, status: u8) -> ExitCode {
        s.push_str(&format!(
            ",\"status\":{status},\"duration_ms\":{}}}\n",
            self.started.elapsed().as_millis()
        ));
        let _ = std::io::stdout().write_all(s.as_bytes());
        ExitCode::from(status)
    }

    fn fail(&self, f: &Failed, reason: Option<&str>) -> ExitCode {
        if self.split.json {
            let mut s = self.head(false, Some(f.via), reason);
            s.push_str(&format!(
                ",\"error\":{{\"kind\":{},\"message\":{}}}",
                json::string(f.kind.name()),
                json::string(&f.message)
            ));
            if let Some(c) = f.exit_code {
                s.push_str(&format!(",\"exit_code\":{c}"));
            }
            return self.tail(s, f.status());
        }
        let _ = writeln!(std::io::stderr(), "adb2: {}", f.message);
        match f.kind {
            Kind::Usage => ExitCode::from(2),
            Kind::Timeout => ExitCode::from(EXIT_TIMEOUT),
            _ => ExitCode::from(1),
        }
    }
}

/// Only a regular file (existing or new, also through a symlink or a dangling one) or `/dev/null`
/// can be `-o`. Any other character device (a tty can block a write past the budget), a pipe, a
/// socket, a directory or a block device is a usage error, so no device work starts for a target
/// that could block or never work. A path that does not exist (or is a dangling link) is a new
/// regular file. This is an early answer only: [`write_output`] checks what it actually opened.
fn check_target(path: &Path) -> Result<(), String> {
    let Ok(m) = std::fs::metadata(path) else {
        return Ok(());
    };
    if m.is_file() || is_dev_null(path) {
        return Ok(());
    }
    Err(format!(
        "-o {}: only a regular file or /dev/null can be written; any other device, a pipe, a socket or a directory cannot",
        path.display()
    ))
}

/// Write `bytes` to `path`. A regular file is replaced whole or not at all: a new file with a random
/// short name in the same directory (`O_CREAT|O_EXCL|O_NOFOLLOW`, so a planted symlink is never
/// followed), then a rename onto the target. A symlink is resolved first, a dangling one to the
/// path it points at, so the link stays a link and its target is created. A failure, including a
/// directory where the temporary file cannot be made and a file that is not writable (shell `>`
/// refuses that too), leaves the old file as it was and nothing partial. The replacement gets the
/// old file's permission bits; it is a new inode, so hard links to the old file are not updated
/// (as with every rename-based writer). `/dev/null` is written directly.
///
/// Every open is non-blocking and close-on-exec, and what was opened is checked with `fstat` on
/// the descriptor itself: the earlier [`check_target`] is not trusted, so a target swapped for a
/// FIFO in between fails at once instead of hanging. That checked descriptor is the one written
/// only for `/dev/null`; a regular file's bytes go to the `O_EXCL` temporary file's descriptor
/// (itself `fstat`-checked) and reach the target by the rename.
#[cfg(unix)]
fn write_output(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let target = resolve(path)?;
    let mut mode = None;
    match open_nonblocking(&target, false) {
        Ok(f) => match kind_of(&f)? {
            OpenKind::DevNull => return blocking(f)?.write_all(bytes),
            OpenKind::Regular(m) => mode = Some(m),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let dir = match target.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let (tmp, mut f) = create_temp(dir)?;
    let r = (|| {
        if let Some(m) = mode {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(m & 0o7777))?;
        }
        f.write_all(bytes)?;
        drop(f);
        std::fs::rename(&tmp, &target)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

#[cfg(unix)]
enum OpenKind {
    DevNull,
    Regular(u32),
}

/// What the open descriptor is. Anything but a regular file or `/dev/null` is `InvalidInput`.
#[cfg(unix)]
fn kind_of(f: &std::fs::File) -> std::io::Result<OpenKind> {
    use std::os::unix::fs::MetadataExt;
    let m = f.metadata()?;
    if m.is_file() {
        return Ok(OpenKind::Regular(m.mode()));
    }
    if let Ok(n) = std::fs::metadata("/dev/null")
        && (n.dev(), n.ino()) == (m.dev(), m.ino())
    {
        return Ok(OpenKind::DevNull);
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "the target is not a regular file or /dev/null",
    ))
}

#[cfg(unix)]
fn open_nonblocking(path: &Path, create_new: bool) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut o = std::fs::OpenOptions::new();
    o.write(true);
    if create_new {
        o.create_new(true).mode(0o666);
    }
    // std adds O_CLOEXEC itself; O_NOFOLLOW only matters for a file we create (the target's own
    // symlinks are resolved before this call, so the last component is never one)
    o.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
}

/// Back to blocking mode, after `fstat` said a write cannot stall on it.
#[cfg(unix)]
fn blocking(f: std::fs::File) -> std::io::Result<std::fs::File> {
    use std::os::fd::AsRawFd;
    let fd = f.as_raw_fd();
    // SAFETY: fd is the open descriptor owned by `f`.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    // SAFETY: as above.
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(f)
}

/// Other hosts: a temporary file next to the target and a rename (no descriptor-level checks).
#[cfg(not(unix))]
fn write_output(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let target = resolve(path)?;
    let tmp = target.with_file_name(temp_name());
    let r = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, &target));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// `.adb2-` and 8 random hex digits: short (no `ENAMETOOLONG` for a long target) and not derived
/// from the target. `RandomState` is seeded from the OS per process and per instance.
fn temp_name() -> OsString {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u32(std::process::id());
    OsString::from(format!(".adb2-{:08x}", h.finish() as u32))
}

#[cfg(unix)]
fn create_temp(dir: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    for _ in 0..16 {
        let p = dir.join(temp_name());
        match open_nonblocking(&p, true) {
            Ok(f) => {
                // a file we just created: regular by construction, checked all the same
                kind_of(&f)?;
                return Ok((p, f));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("no free temporary file name"))
}

/// `path` with symlinks followed, also when the last one dangles (its target need not exist yet).
fn resolve(path: &Path) -> std::io::Result<PathBuf> {
    let mut p = path.to_owned();
    for _ in 0..40 {
        match std::fs::symlink_metadata(&p) {
            Ok(m) if m.file_type().is_symlink() => {
                let to = std::fs::read_link(&p)?;
                p = match p.parent() {
                    Some(d) if to.is_relative() => d.join(to),
                    _ => to,
                };
            }
            _ => return Ok(p),
        }
    }
    Err(std::io::Error::other("too many levels of symbolic links"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_capture_keeps_the_whole_run_and_only_the_install_gives_up_a_reserve() {
        use super::deadlines;
        use std::time::{Duration, Instant};
        let now = Instant::now();
        let end = now + Duration::from_secs(3);
        assert_eq!(deadlines(end, now), (end, end - Duration::from_millis(300)));
        // short runs: the reserve is a quarter of what is left
        let end = now + Duration::from_millis(400);
        assert_eq!(deadlines(end, now), (end, end - Duration::from_millis(100)));
    }

    #[test]
    fn the_helper_deadline_can_only_be_shortened() {
        use super::{HELPER_DEADLINE, helper_total};
        use std::time::Duration;
        assert_eq!(helper_total(None), HELPER_DEADLINE);
        assert_eq!(helper_total(Some("junk")), HELPER_DEADLINE);
        assert_eq!(helper_total(Some("86400000")), HELPER_DEADLINE);
        if cfg!(debug_assertions) {
            assert_eq!(helper_total(Some("1500")), Duration::from_millis(1500));
        } else {
            assert_eq!(helper_total(Some("1500")), HELPER_DEADLINE);
        }
    }

    use super::*;
    use std::ffi::OsStr;
    use std::path::PathBuf;

    /// `OpenOptions::custom_flags(O_NONBLOCK)` under a name that reads well in a test.
    #[cfg(unix)]
    trait NonblockOpen {
        fn custom_flags_nonblock(&mut self) -> &mut Self;
    }
    #[cfg(unix)]
    impl NonblockOpen for std::fs::OpenOptions {
        fn custom_flags_nonblock(&mut self) -> &mut Self {
            use std::os::unix::fs::OpenOptionsExt;
            self.custom_flags(libc::O_NONBLOCK)
        }
    }

    fn p(r: &[&str]) -> Result<Args, String> {
        let v: Vec<&OsStr> = r.iter().map(OsStr::new).collect();
        parse(&v)
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("adb2-shot-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn output_flag_forms() {
        let o = |r: &[&str]| p(r).unwrap().output;
        assert_eq!(o(&[]), None);
        for r in [
            &["-o", "x.png"][..],
            &["--output", "x.png"],
            &["--output=x.png"],
        ] {
            assert_eq!(o(r).as_deref(), Some(OsStr::new("x.png")));
        }
        assert_eq!(o(&["-o", "-"]).as_deref(), Some(OsStr::new("-")));
    }

    #[test]
    fn anything_else_is_a_screencap_argument() {
        let a = p(&["-d", "4619827259835644672", "-o", "x.png"]).unwrap();
        assert_eq!(a.extra, ["-d", "4619827259835644672"]);
        assert_eq!(a.output.as_deref(), Some(OsStr::new("x.png")));
        assert_eq!(p(&["/sdcard/a.png"]).unwrap().extra, ["/sdcard/a.png"]);
    }

    #[test]
    fn malformed_output_flags_are_usage_errors() {
        for r in [
            &["-o"][..],
            &["-o", "a", "-o", "b"],
            &["--output="],
            &["-o", ""],
        ] {
            assert!(p(r).is_err(), "{r:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_non_utf8_file_name_is_kept_byte_for_byte() {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        let name = OsStr::from_bytes(b"x\xff.png");
        let a = parse(&[OsStr::new("-o"), name]).unwrap();
        assert_eq!(a.output.as_deref(), Some(name));
        let eq = [b"--output=".as_slice(), b"y\xfe.png"].concat();
        let a = parse(&[OsStr::from_bytes(&eq)]).unwrap();
        assert_eq!(a.output.unwrap().into_vec(), b"y\xfe.png");
        let dir = scratch("nonutf8");
        let f = dir.join(name);
        match write_output(&f, b"png") {
            // APFS refuses names that are not valid UTF-8 (EILSEQ); nothing to write there
            Err(e) if e.raw_os_error() == Some(libc::EILSEQ) => {}
            r => {
                r.unwrap();
                assert_eq!(std::fs::read(&f).unwrap(), b"png");
            }
        }
    }

    #[test]
    fn a_terminal_is_refused_for_stdout_in_both_spellings() {
        let t = |o: Option<&str>, tty| refuses_tty(o.map(OsStr::new), tty);
        assert!(t(None, true));
        assert!(t(Some("-"), true));
        assert!(!t(Some("a.png"), true));
        assert!(!t(None, false));
        assert!(!t(Some("-"), false));
    }

    #[test]
    fn a_failed_write_leaves_no_file_and_no_temp() {
        let dir = scratch("fail");
        let ok = dir.join("a.png");
        write_output(&ok, b"png").unwrap();
        assert_eq!(std::fs::read(&ok).unwrap(), b"png");
        assert!(write_output(&dir.join("no-such-dir/b.png"), b"png").is_err());
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["a.png"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_dangling_symlink_is_written_through_like_shell_redirection() {
        let dir = scratch("dangling");
        let link = dir.join("link.png");
        std::os::unix::fs::symlink(dir.join("new.png"), &link).unwrap();
        write_output(&link, b"png").unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read(dir.join("new.png")).unwrap(), b"png");
        // the target's directory does not exist: `>` fails, so does this
        let bad = dir.join("bad.png");
        std::os::unix::fs::symlink(dir.join("nodir/x.png"), &bad).unwrap();
        assert!(write_output(&bad, b"png").is_err());
        assert!(
            std::fs::symlink_metadata(&bad)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_replacement_never_loses_or_truncates_the_old_file() {
        use std::os::unix::fs::PermissionsExt;
        // SAFETY: geteuid has no preconditions. Root ignores modes: nothing to show.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let dir = scratch("keep-old");
        // a read-only directory: the temporary file cannot be made
        let f = dir.join("a.png");
        std::fs::write(&f, b"old-old").unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let r = write_output(&f, b"png");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(r.is_err());
        assert_eq!(std::fs::read(&f).unwrap(), b"old-old");
        // a read-only file: refused, as `>` does, though the directory would allow a rename
        let ro = dir.join("ro.png");
        std::fs::write(&ro, b"old").unwrap();
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o444)).unwrap();
        assert!(write_output(&ro, b"png").is_err());
        assert_eq!(std::fs::read(&ro).unwrap(), b"old");
    }

    #[cfg(unix)]
    #[test]
    fn the_temporary_name_is_short_random_and_not_derived_from_the_target() {
        let (a, b) = (temp_name(), temp_name());
        assert_ne!(a, b);
        let a = a.to_str().unwrap();
        assert!(a.starts_with(".adb2-") && a.len() == 14, "{a}");
        // a target at the file-name limit still works: a target-suffixed name would not fit
        let dir = scratch("long-name");
        let f = dir.join("n".repeat(250));
        write_output(&f, b"png").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"png");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_replaced_file_keeps_its_permission_bits() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("mode");
        let f = dir.join("a.png");
        std::fs::write(&f, b"old").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o640)).unwrap();
        write_output(&f, b"png").unwrap();
        let m = std::fs::metadata(&f).unwrap().permissions().mode() & 0o7777;
        assert_eq!(m, 0o640);
        assert_eq!(std::fs::read(&f).unwrap(), b"png");
    }

    #[cfg(unix)]
    #[test]
    fn a_target_swapped_for_a_fifo_is_refused_without_blocking() {
        let dir = scratch("swap");
        let fifo = dir.join("pipe");
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        // SAFETY: c is a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        // no reader: a non-blocking open fails at once
        assert!(write_output(&fifo, b"png").is_err());
        // a reader: the open succeeds, and fstat of the open descriptor refuses it
        let _reader = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags_nonblock()
            .open(&fifo)
            .unwrap();
        let e = write_output(&fifo, b"png").unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput, "{e}");
    }

    #[cfg(unix)]
    #[test]
    fn dev_null_is_the_only_character_device() {
        check_target(Path::new("/dev/null")).unwrap();
        for dev in ["/dev/zero", "/dev/tty", "/dev/random"] {
            if Path::new(dev).exists() {
                assert!(check_target(Path::new(dev)).is_err(), "{dev}");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn only_regular_files_and_character_devices_are_targets() {
        let dir = scratch("kinds");
        let fifo = dir.join("pipe");
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        // SAFETY: c is a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert!(check_target(&fifo).is_err());
        assert!(check_target(&dir).is_err());
        let sock = dir.join("sock");
        let _l = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        assert!(check_target(&sock).is_err());
        let link = dir.join("to-fifo");
        std::os::unix::fs::symlink(&fifo, &link).unwrap();
        assert!(check_target(&link).is_err());
        let reg = dir.join("a.png");
        std::fs::write(&reg, b"x").unwrap();
        for ok in [
            Path::new("/dev/null"),
            &reg,
            &dir.join("new.png"),
            &dir.join("dangling-target-missing"),
        ] {
            check_target(ok).unwrap();
        }
        write_output(Path::new("/dev/null"), b"png").unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dev_null_is_the_one_stdout_target_that_json_allows() {
        use std::os::unix::io::AsRawFd;
        let null = std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/null")
            .unwrap();
        assert!(!names_stdout(Path::new("/dev/null"), null.as_raw_fd()));
        let dir = scratch("null-stdout");
        let f = dir.join("out");
        let file = std::fs::File::create(&f).unwrap();
        assert!(names_stdout(&f, file.as_raw_fd()));
    }

    #[cfg(unix)]
    #[test]
    fn the_stdout_file_is_recognised_by_device_and_inode() {
        use std::os::unix::io::AsRawFd;
        let dir = scratch("stdout-id");
        let f = dir.join("out");
        let file = std::fs::File::create(&f).unwrap();
        let link = dir.join("link");
        std::os::unix::fs::symlink(&f, &link).unwrap();
        let other = dir.join("other");
        std::fs::write(&other, b"").unwrap();
        let fd = file.as_raw_fd();
        assert!(is_same_file_as_fd(&f, fd));
        assert!(is_same_file_as_fd(&link, fd));
        assert!(!is_same_file_as_fd(&other, fd));
        assert!(!is_same_file_as_fd(&dir.join("missing"), fd));
    }
}
