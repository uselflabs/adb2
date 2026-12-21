//! `uiautomator` through `shell` / `exec-out` while OUR UI helper holds the UiAutomation slot
//! (ticket #73, slice 2). Stock `uiautomator dump` is killed (exit 137) while the helper is
//! connected, so a command that names `uiautomator` first probes (connect only) for a helper of
//! this host on the selected device, and if there is one:
//!
//! - the exact forms `uiautomator dump`, `uiautomator dump <abs path>` and `... /dev/tty` are served
//!   by the helper, with stock's stdout, stderr, exit status and file side effect (fixtures:
//!   `crates/adb2-core/tests/fixtures/ui/stock-dump`);
//! - any other mention of `uiautomator` releases our slot first and then runs unchanged.
//!
//! The probe costs a few ms against about 930 ms for a stock `uiautomator` run, so it does not
//! depend on any record: a helper that an adb2 without this feature started is found too. A
//! host-side marker (one file per adb server and device selector in the state directory, see
//! [`marker_note`], written by every helper-served request with the expiry of the helper's ui idle
//! TTL) gates only a `shell` with no command, where a probe on every interactive session would
//! cost too much. It is a hint: a stale entry expires by itself (expired files are deleted when
//! met) or, at the first "no helper" answer, is dropped for the selector spelling that asked only.
//! Any other command never looks at the marker.

use crate::opts::{self, Split};
use crate::route::Via;
use adb2_core::agent::ui_helper::{CallError, ConnectError, Miss, UiSession};
use adb2_core::transport::{Deadline, Server};
use adb2_proto::smart::Selector;
use adb2_proto::ui::ERR_NOT_IDLE;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// Where stock's `dump` writes without a path: `Environment.getLegacyExternalStorageDirectory()`
/// + `window_dump.xml` (`DumpCommand.java`, android-17.0.0_r2); the printed path in the fixtures.
pub const DEFAULT_PATH: &str = "/sdcard/window_dump.xml";

/// The ui idle TTL the helper runs with when nobody asked for another (`UiHelper.ttlMs`).
pub const DEFAULT_TTL_SECS: u64 = 120;
/// The helper's watchdog sleeps up to 1 s past the TTL before it disconnects.
const SLACK_SECS: u64 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Form {
    /// `uiautomator dump` (the default path) or `uiautomator dump <path>`.
    File(String),
    /// `uiautomator dump /dev/tty`.
    Tty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cmd {
    Dump(Form),
    /// Names `uiautomator` in any other way, or is a dump of a form the helper cannot reproduce
    /// exactly (for instance with a non-UTF-8 argument).
    Other,
    /// A `shell` with no command: the device shell runs what arrives on stdin, which may start
    /// `uiautomator`. Only this form depends on the marker: a probe for every interactive shell would cost too much.
    NoCommand,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Pass,
    Serve(Form),
    Release,
}

/// A character that needs no quoting for the device shell. `exec-out` quotes every argument after
/// the first without exception (`escape_arg`, `adb_utils.cpp:79-100`, called at
/// `client/commandline.cpp:1820`, android-17.0.0_r2) and the device shell strips the quotes again,
/// so for these characters the quoted and the plain command are the same remote command.
fn plain(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '+' | '-')
}

/// A path whose meaning is the same to the shell, to stock's `File` and to the helper: absolute,
/// plain characters and canonical text (stock prints `File.getAbsolutePath()`, which collapses
/// `//`, so the raw argument would be echoed wrongly, and `//dev/tty` would slip past the `/dev`
/// check): no empty, `.` or `..` segment, no trailing `/`. Device nodes, `/proc` and `/sys` name the
/// caller's own streams (`/dev/stdout`), which the helper's process does not share, so they are
/// never served (`/dev/tty` itself is the separate [`Form::Tty`]). Links the text cannot show are
/// refused by the helper (`not_servable`).
fn servable_path(p: &str) -> bool {
    p.starts_with('/')
        && p.chars().all(plain)
        && p[1..].split('/').all(|c| !matches!(c, "" | "." | ".."))
        && !["/dev", "/proc", "/sys"]
            .iter()
            .any(|d| p == *d || p.starts_with(&format!("{d}/")))
}

/// Whether `rest` (the arguments after `shell` / `exec-out`) is a `uiautomator` command, and if
/// so whether it is exactly one of the forms the helper reproduces. The remote command is the
/// arguments joined by single spaces (`shell`, `client/commandline.cpp:797`, android-17.0.0_r2); `exec-out` joins the same way
/// but quotes every argument after the first (`:1815-1821`, same tag), so a later argument with a character
/// that would be quoted is a different command and is not the exact form.
pub fn classify(word: &str, rest: &[&str]) -> Option<Cmd> {
    if !matches!(word, "shell" | "exec-out") {
        return None;
    }
    // no command, as stock's own getopt reads the options (`-e none`, `-x`, `--`, `''`): a session
    // whose lines may start `uiautomator` (a script on stdin, a person)
    if word == "shell" {
        match crate::refuse::shell_session(rest) {
            crate::refuse::Session::Rejected => return None,
            crate::refuse::Session::Stdin => return Some(Cmd::NoCommand),
            crate::refuse::Session::Command => {}
        }
    }
    let joined = rest.join(" ");
    // loose on purpose: a false hit costs one probe (a few ms, `overhead.json`), and a release only
    // when a helper answers it
    let mentions = joined
        .split(|c: char| !(plain(c)))
        .any(|t| t == "uiautomator" || t.ends_with("/uiautomator"));
    if !mentions {
        return None;
    }
    let quoted_later = word == "exec-out" && rest.iter().skip(1).any(|a| !a.chars().all(plain));
    if quoted_later || rest.first().is_none_or(|a| a.starts_with('-')) {
        return Some(Cmd::Other);
    }
    let words: Vec<&str> = joined.split(' ').collect();
    Some(match words.as_slice() {
        ["uiautomator", "dump"] => Cmd::Dump(Form::File(DEFAULT_PATH.to_owned())),
        ["uiautomator", "dump", "/dev/tty"] => Cmd::Dump(Form::Tty),
        ["uiautomator", "dump", p] if servable_path(p) => Cmd::Dump(Form::File((*p).to_owned())),
        _ => Cmd::Other,
    })
}

/// A command that names `uiautomator` always gets the connect-only probe (a few ms against about
/// 930 ms for a stock `uiautomator` run): the marker is not asked, so a helper started by an adb2
/// that keeps no marker is found too. `live` (the marker) gates only the no-command `shell`, where
/// a probe for every interactive session would cost too much. Never with `--via stock`.
pub fn decide(cmd: Option<&Cmd>, via_stock: bool, live: impl FnOnce() -> bool) -> Action {
    let Some(cmd) = cmd else {
        return Action::Pass;
    };
    if via_stock {
        return Action::Pass;
    }
    match cmd {
        Cmd::Dump(f) => Action::Serve(f.clone()),
        Cmd::Other => Action::Release,
        Cmd::NoCommand if live() => Action::Release,
        Cmd::NoCommand => Action::Pass,
    }
}

/// What stock's run would have produced.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Served {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub code: u8,
}

/// Stock's output for a dump the helper made. `xml`: the dump (only the tty form prints it);
/// `None`: the helper said not idle, which stock reports as an error line and exit status 0
/// (`DumpCommand.java`, android-17.0.0_r2: the `TimeoutException` branch returns). `shell` keeps stderr apart (shell
/// protocol v2), `exec-out` is a raw `exec:` stream with one channel for both. The message keeps
/// stock's typo. With no controlling terminal (`shell` here never has a pty) stock's write to
/// `/dev/tty` fails inside the dumper and is swallowed, so only the message is left
/// (fixture `shell-tty`); on `exec-out` the XML reaches the stream (fixture `exec-out-tty`).
pub fn compose(word: &str, form: &Form, xml: Option<&[u8]>) -> Served {
    let mut s = Served::default();
    let Some(xml) = xml else {
        let line = b"ERROR: could not get idle state.\n";
        if word == "exec-out" {
            s.stdout.extend_from_slice(line);
        } else {
            s.stderr.extend_from_slice(line);
        }
        return s;
    };
    let shown = match form {
        Form::File(p) => p.as_str(),
        Form::Tty => {
            if word == "exec-out" {
                s.stdout.extend_from_slice(xml);
            }
            "/dev/tty"
        }
    };
    s.stdout
        .extend_from_slice(format!("UI hierchary dumped to: {shown}\n").as_bytes());
    s
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Stock's own wait (`waitForIdle(1000, 10000)`), and so the helper's idle for these forms.
const IDLE_MS: u32 = 1000;
/// Without `--timeout` a run still ends: a dump waits at most 10 s for idle.
const NO_BUDGET: Duration = Duration::from_secs(40);

/// The most one probe may take, whatever the budget: stock's `uiautomator` run costs about 930 ms,
/// so a probe that stalls this long is already a visible loss.
const PROBE_CAP: Duration = Duration::from_millis(300);

/// When the probe must give up: a quarter of what `--timeout` leaves, at most [`PROBE_CAP`]. The
/// probe is an addition stock does not make, so it must never use the time the command itself
/// needs (it shared the caller's deadline once, and `--timeout 280` turned a call stock completes
/// into rc 124).
fn probe_end(now: Instant, end: Instant) -> Instant {
    now + PROBE_CAP.min(end.saturating_duration_since(now) / 4)
}

/// What the router needs from a connected helper (a fake in the tests).
pub trait Helper {
    fn dump(&mut self) -> Result<Vec<u8>, CallError>;
    /// `None`: the path is not a valid request path.
    fn dump_file(&mut self, path: &str) -> Option<Result<(), CallError>>;
    /// How long the helper says it keeps the slot after its latest dump reply (its ui idle TTL).
    fn slot_ttl_ms(&self) -> Option<u32>;
    /// True when the helper answered the release: the slot is free.
    fn release(&mut self) -> bool;
}

pub enum Conn {
    Up(Box<dyn Helper>),
    /// No socket, or a close before the greeting: no helper of this host on that device.
    Gone,
    /// Anything else (busy, a squatter, transport trouble): nothing can be asked of a helper.
    Failed,
}

pub struct Req<'a> {
    pub word: &'a str,
    pub rest: &'a [&'a str],
    pub via_stock: bool,
    /// Some argument is not valid UTF-8 (the arguments were parsed with each invalid byte as
    /// `\x01`, see `refuse::byte_exact`): no exact form is served.
    pub non_utf8: bool,
    /// False in `--json`: its envelope is stock's, so a live helper is only released.
    pub serve_ok: bool,
    /// Whether a served `shell` may skip reading stdin: stock's `shell` forwards it to the command.
    /// Asked only when it matters.
    pub stdin_ok: &'a dyn Fn() -> bool,
    /// The state directory's marker files.
    pub dir: &'a Path,
    pub addr: &'a str,
    pub key: &'a str,
    /// Unix seconds, read when needed: the marker's expiry counts from the end of the helper's
    /// reply (its ui clock starts when the request ends), not from the start of this command.
    pub clock: &'a dyn Fn() -> u64,
}

#[derive(Default)]
pub struct Outcome {
    /// Stock's output, made by the helper. `None`: run the command as before.
    pub served: Option<Served>,
    /// Route-log lines, in order.
    pub notes: Vec<&'static str>,
}

/// The decision and its effects, apart from the real connection. `connect` is called for a
/// `uiautomator` command, and for a no-command `shell` only with a live marker; never with
/// `--via stock`.
pub fn route(req: &Req, connect: &mut dyn FnMut() -> Conn) -> Outcome {
    let mut out = Outcome::default();
    let cmd = match classify(req.word, req.rest) {
        Some(Cmd::Dump(_)) if req.non_utf8 => Some(Cmd::Other),
        c => c,
    };
    let action = decide(cmd.as_ref(), req.via_stock, || {
        marker_lookup(req.dir, req.addr, (req.clock)())
    });
    if action == Action::Pass {
        return out;
    }
    let mut helper = match connect() {
        Conn::Up(h) => h,
        Conn::Gone => {
            marker_forget(req.dir, req.addr, req.key);
            return out;
        }
        Conn::Failed => return out,
    };
    let release = |mut h: Box<dyn Helper>, out: &mut Outcome| {
        if h.release() {
            marker_forget(req.dir, req.addr, req.key);
            out.notes.push("ui-release");
        } else {
            // the helper may still hold the slot: the marker stays
            out.notes.push("ui-release-failed");
        }
    };
    let form = match action {
        Action::Serve(f) if req.serve_ok && (req.word != "shell" || (req.stdin_ok)()) => f,
        _ => {
            release(helper, &mut out);
            return out;
        }
    };
    let dumped = match &form {
        Form::File(p) => helper.dump_file(p).map(|r| r.map(|()| Vec::new())),
        Form::Tty => Some(helper.dump()),
    };
    let xml = match dumped {
        Some(Ok(xml)) => Some(xml),
        Some(Err(CallError::Ui(e))) if e.code == ERR_NOT_IDLE => None,
        // no root, not servable, a helper error of its own, a foreign owner, a timeout: stock
        // decides what the user sees, and it needs the slot free
        _ => {
            release(helper, &mut out);
            return out;
        }
    };
    marker_note(
        req.dir,
        req.addr,
        req.key,
        helper.slot_ttl_ms().map(|ms| u64::from(ms).div_ceil(1000)),
        (req.clock)(),
    );
    out.served = Some(compose(req.word, &form, xml.as_deref()));
    out.notes.push("ui-helper");
    out
}

struct Live(UiSession, Deadline);

impl Helper for Live {
    fn dump(&mut self) -> Result<Vec<u8>, CallError> {
        self.0.dump(IDLE_MS, None, self.1)
    }
    fn dump_file(&mut self, path: &str) -> Option<Result<(), CallError>> {
        self.0.dump_file(IDLE_MS, path, self.1)
    }
    fn slot_ttl_ms(&self) -> Option<u32> {
        self.0.slot_ttl_ms()
    }
    fn release(&mut self) -> bool {
        self.0.release(self.1).is_ok()
    }
}

/// A helper of another jar (an older adb2): its replies may not have the format this client reads,
/// so nothing is asked of it but a release; the route then runs stock.
struct Stale(UiSession, Deadline);

impl Helper for Stale {
    fn dump(&mut self) -> Result<Vec<u8>, CallError> {
        Err(stale())
    }
    fn dump_file(&mut self, _: &str) -> Option<Result<(), CallError>> {
        Some(Err(stale()))
    }
    fn slot_ttl_ms(&self) -> Option<u32> {
        None
    }
    fn release(&mut self) -> bool {
        self.0.release(self.1).is_ok()
    }
}

fn stale() -> CallError {
    CallError::Ui(adb2_proto::ui::UiError {
        code: adb2_proto::ui::ERR_OTHER,
        message: "the helper runs another jar".into(),
    })
}

/// Some argument is not valid UTF-8: the command cannot be the exact form of anything.
fn any_non_utf8(args: &[std::ffi::OsString]) -> bool {
    args.iter().any(|a| a.to_str().is_none())
}

enum Adopt {
    Live,
    Stale,
}

/// A helper of another jar (an older adb2) is only ever released: its replies do not have the
/// format this client reads.
fn adopt(runs_this_jar: bool) -> Adopt {
    if runs_this_jar {
        Adopt::Live
    } else {
        Adopt::Stale
    }
}

/// Stock's `shell` copies its stdin to the command; a served dump has no command to give it to, so
/// it may only be served when there is nothing to copy that stock would consume: a terminal, or
/// `/dev/null`. Never reads stdin.
fn stdin_is_tty_or_null() -> bool {
    fd_is_tty_or_null(0)
}

#[cfg(unix)]
fn fd_is_tty_or_null(fd: i32) -> bool {
    // SAFETY: isatty and fstat only look at the descriptor; the stat buffers are plain-old-data
    // out parameters; the path is a NUL-terminated literal.
    unsafe {
        if libc::isatty(fd) == 1 {
            return true;
        }
        let (mut a, mut b): (libc::stat, libc::stat) = (std::mem::zeroed(), std::mem::zeroed());
        libc::fstat(fd, &mut a) == 0
            && libc::stat(c"/dev/null".as_ptr(), &mut b) == 0
            && a.st_rdev == b.st_rdev
            && a.st_ino == b.st_ino
            && (a.st_mode & libc::S_IFMT) == libc::S_IFCHR
    }
}

#[cfg(not(unix))]
fn fd_is_tty_or_null(_fd: i32) -> bool {
    false
}

pub fn selector_key(sel: &Selector) -> String {
    match sel {
        Selector::Serial(s) => format!("s:{}", s.replace(char::is_whitespace, "_")),
        Selector::TransportId(n) => format!("t:{n}"),
        Selector::Usb => "usb".into(),
        Selector::Local => "local".into(),
        Selector::Any => "any".into(),
    }
}

/// `Some(code)` when the helper served the command (`serve_ok`; JSON mode asks for releases only,
/// its envelope is stock's). `None`: run the command as before, with our slot released first when
/// that was needed. Never starts a helper. Touches the device only for a command that names
/// `uiautomator` (a connect-only probe) and, with a live marker, for a no-command `shell`.
pub fn try_run(split: &Split, serve_ok: bool, started: Instant) -> Option<ExitCode> {
    if split.via == Via::Stock || split.server_mode {
        return None;
    }
    let word = split.args.get(split.command?)?.to_str()?;
    if !matches!(word, "shell" | "exec-out") {
        return None;
    }
    let parsed: Vec<std::borrow::Cow<str>> = split
        .args
        .iter()
        .map(|a| crate::refuse::byte_exact(a).into())
        .collect();
    let non_utf8 = any_non_utf8(&split.args);
    let args: Vec<&str> = parsed.iter().map(|a| &**a).collect();
    let g = opts::parse_globals(&args, &|k| std::env::var_os(k)).ok()?;
    // everything else costs nothing more than this parse
    classify(word, g.rest)?;
    let addr = g.server.ok()?;
    let addr_s = addr.to_string();
    let key = selector_key(&g.selector);
    let state = crate::resident::state_dir()?;
    let dir = marker_dir(&state.secret_path());
    let end = split.timeout_ms.map_or_else(
        || Instant::now() + NO_BUDGET,
        |ms| crate::budget::Budget::new(ms, started).end(),
    );
    let dl = Deadline::at(end);
    let req = Req {
        word,
        rest: g.rest,
        via_stock: false,
        non_utf8,
        serve_ok,
        stdin_ok: &stdin_is_tty_or_null,
        dir: &dir,
        addr: &addr_s,
        key: &key,
        clock: &unix_now,
    };
    let mut connect = || {
        let Ok(secret) = state.secret_existing() else {
            return Conn::Failed;
        };
        let probe = Deadline::at(probe_end(Instant::now(), end));
        match UiSession::connect(&Server::new(addr), &g.selector, &secret, probe) {
            Ok(s) => match adopt(s.runs_jar(crate::ui::JAR)) {
                Adopt::Live => Conn::Up(Box::new(Live(s, dl))),
                Adopt::Stale => Conn::Up(Box::new(Stale(s, dl))),
            },
            Err(ConnectError::Miss(Miss::NoSocket(_) | Miss::Gone(_))) => Conn::Gone,
            Err(_) => Conn::Failed,
        }
    };
    let out = route(&req, &mut connect);
    for n in &out.notes {
        crate::via::note(n);
    }
    let served = out.served?;
    // a closed or broken pipe ends stock's copy loop silently too
    let _ = std::io::stdout().write_all(&served.stdout);
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().write_all(&served.stderr);
    Some(ExitCode::from(served.code))
}

/// The marker: one small file per (adb server, device selector) in the state directory, so no
/// update reads or writes another key's file and writers never share a read-modify-write.
/// `ui-live.<fnv(addr)>.<fnv(key)>`, content `addr key expiry ttl`. A hint only.
pub fn marker_dir(secret_path: &Path) -> PathBuf {
    secret_path
        .parent()
        .map_or_else(PathBuf::new, Path::to_path_buf)
}

fn fnv(s: &str) -> String {
    let h = s.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{h:016x}")
}

fn entry_prefix(addr: &str) -> String {
    format!("ui-live.{}.", fnv(addr))
}

struct Line {
    addr: String,
    expiry: u64,
    ttl: u64,
}

fn read_line(path: &Path) -> Option<Line> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut f = text.trim_end().split(' ');
    let (addr, _key) = (f.next()?, f.next()?);
    let line = Line {
        addr: addr.to_owned(),
        expiry: f.next()?.parse().ok()?,
        ttl: f.next()?.parse().ok()?,
    };
    f.next().is_none().then_some(line)
}

/// Whether some device behind `addr` has a helper that has not passed its TTL. Any key counts:
/// the passthrough's selector may spell the device differently from the `ui dump` that wrote it,
/// and the connect that follows is what says whether this device has one. Expired entries met on
/// the way are deleted (best effort).
pub fn marker_lookup(dir: &Path, addr: &str, now: u64) -> bool {
    live_entries(dir, addr, now).next().is_some()
}

fn live_entries<'a>(dir: &Path, addr: &'a str, now: u64) -> impl Iterator<Item = Line> + 'a {
    let prefix = entry_prefix(addr);
    let found: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
        .map(|e| e.path())
        .collect();
    let mut live = Vec::new();
    for path in found {
        let seen = file_id(&path);
        match read_line(&path) {
            Some(l) if l.addr == addr && l.expiry < now => prune_if_unchanged(&path, seen),
            Some(l) if l.addr == addr => live.push(l),
            _ => {}
        }
    }
    live.into_iter()
}

/// (inode, mtime) of an entry file: what it was when it was read.
fn file_id(path: &Path) -> Option<(u64, std::time::SystemTime)> {
    let m = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    let ino = std::os::unix::fs::MetadataExt::ino(&m);
    #[cfg(not(unix))]
    let ino = m.len();
    Some((ino, m.modified().ok()?))
}

/// Delete an expired entry unless the file at that name is no longer the one that was read (a
/// `marker_note` renamed a fresh entry over it meanwhile). Best effort: a rename between this
/// check and the unlink can still be lost, and a lost entry only costs one missed release.
fn prune_if_unchanged(path: &Path, seen: Option<(u64, std::time::SystemTime)>) {
    if seen.is_some() && file_id(path) == seen {
        let _ = std::fs::remove_file(path);
    }
}

fn entry_path(dir: &Path, addr: &str, key: &str) -> PathBuf {
    dir.join(format!("{}{}", entry_prefix(addr), fnv(key)))
}

/// The helper served a ui request for (`addr`, `key`) at `now`: its slot is held until its ui idle
/// TTL has passed. `ttl` is what the helper reported in its reply (the authority, whatever selector
/// spelling the request used). Only a reply without one (an error answer) falls back, to the longest
/// TTL any live entry of this server has, else the default. Atomic (temp file, rename in the same directory);
/// best effort, the marker is a hint.
pub fn marker_note(dir: &Path, addr: &str, key: &str, ttl: Option<u64>, now: u64) {
    let path = entry_path(dir, addr, key);
    let prev = read_line(&path).filter(|l| l.expiry >= now);
    let ttl = ttl
        .or_else(|| live_entries(dir, addr, now).map(|l| l.ttl).max())
        .unwrap_or(DEFAULT_TTL_SECS);
    let expiry = now + ttl + SLACK_SECS;
    if prev.is_some_and(|l| l.expiry == expiry && l.ttl == ttl) {
        return;
    }
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = dir.join(format!(
        ".ui-live.tmp.{}.{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let text = format!("{addr} {key} {expiry} {ttl}\n");
    if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// The helper of (`addr`, `key`) is gone (no socket, or released): drop that entry only.
pub fn marker_forget(dir: &Path, addr: &str, key: &str) {
    let _ = std::fs::remove_file(entry_path(dir, addr, key));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dump(f: Form) -> Option<Cmd> {
        Some(Cmd::Dump(f))
    }
    fn file(p: &str) -> Form {
        Form::File(p.into())
    }

    #[test]
    fn the_exact_dump_forms_are_recognised_for_shell_and_exec_out() {
        for w in ["shell", "exec-out"] {
            assert_eq!(
                classify(w, &["uiautomator", "dump"]),
                dump(file(DEFAULT_PATH))
            );
            assert_eq!(
                classify(w, &["uiautomator", "dump", "/sdcard/x.xml"]),
                dump(file("/sdcard/x.xml"))
            );
            assert_eq!(
                classify(w, &["uiautomator", "dump", "/dev/tty"]),
                dump(Form::Tty)
            );
            // one argument holding the whole command is the same remote command
            assert_eq!(
                classify(w, &["uiautomator dump /sdcard/x.xml"]),
                dump(file("/sdcard/x.xml"))
            );
        }
    }

    #[test]
    fn anything_not_exactly_a_dump_that_mentions_uiautomator_is_other() {
        for rest in [
            vec!["uiautomator", "dump", "--compressed"],
            vec!["uiautomator", "dump", "--windows", "/sdcard/x.xml"],
            vec!["uiautomator", "dump", "/sdcard/x.xml", "--compressed"],
            vec!["uiautomator", "dump", "x.xml"],
            vec!["uiautomator", "dump", "/dev/stdout"],
            vec!["uiautomator", "dump", "/dev/null"],
            vec!["uiautomator", "dump", "/proc/self/fd/1"],
            vec!["uiautomator", "dump", "/sdcard/a b.xml"],
            vec!["uiautomator", "dump", "/sdcard/$HOME.xml"],
            vec!["uiautomator", "dump", "/sdcard/x.xml;", "id"],
            vec!["uiautomator", "dump", "-"],
            vec!["uiautomator", "events"],
            vec!["uiautomator", "runtest", "a.jar"],
            vec!["uiautomator"],
            vec!["/system/bin/uiautomator", "dump"],
            vec![
                "uiautomator",
                "dump",
                "&&",
                "cat",
                "/sdcard/window_dump.xml",
            ],
            vec!["sh", "-c", "uiautomator dump"],
            vec!["-n", "uiautomator", "dump"],
            vec!["uiautomator", "dump", "/sdcard/../data/x.xml"],
            // File collapses these, so the raw text would be echoed wrongly or slip past /dev
            vec!["uiautomator", "dump", "//sdcard/x.xml"],
            vec!["uiautomator", "dump", "/sdcard//x.xml"],
            vec!["uiautomator", "dump", "/./sdcard/x.xml"],
            vec!["uiautomator", "dump", "/sdcard/./x.xml"],
            vec!["uiautomator", "dump", "/sdcard/."],
            vec!["uiautomator", "dump", "//dev/tty"],
            vec!["uiautomator", "dump", "/./dev/tty"],
            vec!["uiautomator", "dump", "/dev//tty"],
            vec!["uiautomator", "dump", "//proc/self/fd/1"],
            vec!["uiautomator", "dump", "/dev"],
            vec!["uiautomator", "dump", "/sdcard/"],
        ] {
            assert_eq!(classify("shell", &rest), Some(Cmd::Other), "{rest:?}");
        }
    }

    #[test]
    fn commands_that_do_not_name_uiautomator_are_not_ours() {
        for rest in [
            vec!["ls"],
            vec!["echo", "uiautomatorx"],
            vec!["getprop"],
            vec!["dumpsys", "activity"],
        ] {
            assert_eq!(classify("shell", &rest), None, "{rest:?}");
        }
        assert_eq!(classify("push", &["uiautomator"]), None);
    }

    #[test]
    fn an_exec_out_argument_that_stock_would_quote_is_not_the_exact_form() {
        // `adb exec-out uiautomator "dump /sdcard/x.xml"` sends 'dump /sdcard/x.xml' quoted
        // (client/commandline.cpp:1815-1821): a different remote command
        assert_eq!(
            classify("exec-out", &["uiautomator", "dump /sdcard/x.xml"]),
            Some(Cmd::Other)
        );
        assert_eq!(
            classify("shell", &["uiautomator", "dump /sdcard/x.xml"]),
            dump(file("/sdcard/x.xml"))
        );
    }

    #[test]
    fn route_decisions() {
        let live = || true;
        let dead = || false;
        let d = Cmd::Dump(file("/sdcard/x.xml"));
        assert_eq!(
            decide(Some(&d), false, live),
            Action::Serve(file("/sdcard/x.xml"))
        );
        assert_eq!(
            decide(Some(&Cmd::Dump(Form::Tty)), false, live),
            Action::Serve(Form::Tty)
        );
        assert_eq!(decide(Some(&Cmd::Other), false, live), Action::Release);
        // a command that names uiautomator is probed whether or not a marker exists
        assert_eq!(
            decide(Some(&d), false, || panic!("no marker lookup")),
            Action::Serve(file("/sdcard/x.xml"))
        );
        assert_eq!(
            decide(Some(&Cmd::Other), false, || panic!("no marker lookup")),
            Action::Release
        );
        // the no-command shell is the one form the marker gates
        assert_eq!(decide(Some(&Cmd::NoCommand), false, live), Action::Release);
        assert_eq!(decide(Some(&Cmd::NoCommand), false, dead), Action::Pass);
        // --via stock is the pure passthrough, even with a helper alive
        assert_eq!(decide(Some(&d), true, live), Action::Pass);
        assert_eq!(decide(Some(&Cmd::Other), true, live), Action::Pass);
        assert_eq!(decide(Some(&Cmd::NoCommand), true, live), Action::Pass);
        // not a uiautomator command: the marker is never read
        assert_eq!(
            decide(None, false, || panic!("the marker must not be read")),
            Action::Pass
        );
    }

    #[test]
    fn composed_output_matches_the_stock_fixtures() {
        let fx = |n: &str, f: &str| {
            std::fs::read(format!(
                "{}/../adb2-core/tests/fixtures/ui/stock-dump/{n}/{f}",
                env!("CARGO_MANIFEST_DIR")
            ))
            .unwrap()
        };
        let xml = fx("shell-file", "file.xml");
        for n in ["shell", "exec-out"] {
            let s = compose(n, &file("/sdcard/x.xml"), Some(&xml[..]));
            assert_eq!(s.stdout, fx(&format!("{n}-file"), "stdout"), "{n}-file");
            assert_eq!(s.stderr, fx(&format!("{n}-file"), "stderr"));
            assert_eq!(s.code, 0);
            let s = compose(n, &file(DEFAULT_PATH), Some(&xml[..]));
            assert_eq!(s.stdout, fx(&format!("{n}-nopath"), "stdout"), "{n}-nopath");
            // the tty fixtures are separate runs: exec-out's stream carries its own dump
            let tail = b"UI hierchary dumped to: /dev/tty\n";
            let tty_out = fx(&format!("{n}-tty"), "stdout");
            let tty_xml = tty_out.strip_suffix(&tail[..]).unwrap();
            let s = compose(n, &Form::Tty, Some(tty_xml));
            assert_eq!(s.stdout, tty_out, "{n}-tty");
            assert_eq!(s.stderr, fx(&format!("{n}-tty"), "stderr"));
        }
    }

    #[test]
    fn not_idle_is_stocks_error_line_and_status_zero() {
        let want = b"ERROR: could not get idle state.\n".to_vec();
        let s = compose("shell", &file("/sdcard/x.xml"), None);
        assert_eq!((s.stdout, s.stderr, s.code), (vec![], want.clone(), 0));
        // the raw exec: service has one stream for both
        let s = compose("exec-out", &Form::Tty, None);
        assert_eq!((s.stdout, s.stderr, s.code), (want, vec![], 0));
    }

    // --- marker -----------------------------------------------------------------------------

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("adb2-uilive-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    const A: &str = "127.0.0.1:5140";

    #[test]
    fn the_marker_is_a_hint_that_expires_and_is_dropped_per_device() {
        let d = tmpdir("hint");
        assert!(!marker_lookup(&d, A, 100), "no entry");
        marker_note(&d, A, "s:one", None, 100);
        let until = 100 + DEFAULT_TTL_SECS + SLACK_SECS;
        assert!(marker_lookup(&d, A, until));
        assert!(!marker_lookup(&d, A, until + 1));
        assert!(!marker_lookup(&d, "127.0.0.1:5037", 100), "another server");
        // an explicit TTL is remembered by a later request that gives none
        marker_note(&d, A, "s:one", Some(600), 200);
        marker_note(&d, A, "s:one", None, 300);
        assert!(marker_lookup(&d, A, 300 + 600 + SLACK_SECS));
        assert!(!marker_lookup(&d, A, 300 + 600 + SLACK_SECS + 1));
        // two devices behind one server: forgetting one leaves the other
        marker_note(&d, A, "s:two", Some(600), 300);
        marker_forget(&d, A, "s:one");
        assert!(marker_lookup(&d, A, 400), "s:two is still there");
        marker_forget(&d, A, "s:two");
        assert!(!marker_lookup(&d, A, 400));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn garbage_entries_are_no_hit() {
        let d = tmpdir("junk");
        marker_note(&d, A, "k", None, 1);
        let f = std::fs::read_dir(&d)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        for junk in ["x\n", "127.0.0.1:5140 k abc 1\n", "127.0.0.1:5140\n", ""] {
            std::fs::write(&f, junk).unwrap();
            assert!(!marker_lookup(&d, A, 1), "{junk:?}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn eight_concurrent_writers_lose_no_entry() {
        for round in 0..20 {
            let d = tmpdir("race");
            let handles: Vec<_> = (0..8)
                .map(|i| {
                    let d = d.clone();
                    std::thread::spawn(move || {
                        // one server, one key each, plus one key every thread writes
                        marker_note(&d, A, &format!("s:{i}"), None, 100);
                        marker_note(&d, A, "shared", None, 100);
                    })
                })
                .collect();
            for h in handles {
                h.join().unwrap();
            }
            // each key's own file, not just "some entry is live" (the shared key would hide a loss)
            for k in (0..8)
                .map(|i| format!("s:{i}"))
                .chain(["shared".to_owned()])
            {
                let line = read_line(&entry_path(&d, A, &k));
                assert!(line.is_some(), "round {round}: the entry of {k} is missing");
            }
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn expired_entries_are_deleted_when_met() {
        let d = tmpdir("expire");
        marker_note(&d, A, "s:old", Some(5), 100);
        let f = entry_path(&d, A, "s:old");
        assert!(f.exists());
        assert!(!marker_lookup(&d, A, 100 + 5 + SLACK_SECS + 1));
        assert!(!f.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn stdin_is_served_only_for_a_terminal_or_dev_null() {
        use std::os::fd::AsRawFd;
        let null = std::fs::File::open("/dev/null").unwrap();
        assert!(fd_is_tty_or_null(null.as_raw_fd()));
        let f = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        assert!(!fd_is_tty_or_null(f.as_raw_fd()), "a regular file");
        let mut fds = [0i32; 2];
        // SAFETY: pipe fills two descriptors we close below.
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        assert!(!fd_is_tty_or_null(fds[0]), "a pipe");
        // SAFETY: closing the descriptors just opened.
        unsafe {
            libc::close(fds[0]);
            libc::close(fds[1]);
        }
        assert!(!fd_is_tty_or_null(-1), "a closed descriptor");
    }

    // --- route: the decisions with a fake helper ---------------------------------------------

    #[derive(Clone, Default)]
    struct Script {
        dump: Option<&'static str>, // Err code of the dump, None = ok
        release_ok: bool,
        ttl_ms: Option<u32>,
        /// seconds the dump takes (an idle wait)
        takes_s: u64,
    }
    type Calls = std::rc::Rc<std::cell::RefCell<Vec<&'static str>>>;
    type Clock = std::rc::Rc<std::cell::Cell<u64>>;
    struct Fake(Script, Calls, Clock);
    impl Helper for Fake {
        fn dump(&mut self) -> Result<Vec<u8>, CallError> {
            self.1.borrow_mut().push("dump");
            self.2.set(self.2.get() + self.0.takes_s);
            self.err().map_or(Ok(b"<xml/>".to_vec()), Err)
        }
        fn dump_file(&mut self, _p: &str) -> Option<Result<(), CallError>> {
            self.1.borrow_mut().push("dump_file");
            self.2.set(self.2.get() + self.0.takes_s);
            Some(self.err().map_or(Ok(()), Err))
        }
        fn slot_ttl_ms(&self) -> Option<u32> {
            self.0.ttl_ms
        }
        fn release(&mut self) -> bool {
            self.1.borrow_mut().push("release");
            self.0.release_ok
        }
    }
    impl Fake {
        fn err(&self) -> Option<CallError> {
            self.0
                .dump
                .map(|c| CallError::Ui(adb2_proto::ui::parse_error(format!("{c}\nm").as_bytes())))
        }
    }

    struct World {
        dir: PathBuf,
        calls: std::rc::Rc<std::cell::RefCell<Vec<&'static str>>>,
        connects: std::cell::Cell<u32>,
        clock: Clock,
        non_utf8: std::cell::Cell<bool>,
        fail: std::cell::Cell<bool>,
    }
    impl World {
        fn new(tag: &str, seeded: &[&str]) -> World {
            let dir = tmpdir(tag);
            for k in seeded {
                marker_note(&dir, A, k, None, 1000);
            }
            World {
                dir,
                calls: Default::default(),
                connects: 0.into(),
                clock: std::rc::Rc::new(std::cell::Cell::new(1000)),
                non_utf8: false.into(),
                fail: false.into(),
            }
        }
        #[allow(clippy::too_many_arguments)]
        fn go(
            &self,
            word: &str,
            rest: &[&str],
            via_stock: bool,
            serve_ok: bool,
            stdin_ok: bool,
            key: &str,
            conn: Option<Script>, // None: Gone
        ) -> Outcome {
            let stdin = move || stdin_ok;
            let req = Req {
                word,
                rest,
                via_stock,
                non_utf8: self.non_utf8.get(),
                serve_ok,
                stdin_ok: &stdin,
                dir: &self.dir,
                addr: A,
                key,
                clock: &|| self.clock.get(),
            };
            let calls = self.calls.clone();
            route(&req, &mut || {
                self.connects.set(self.connects.get() + 1);
                if self.fail.get() {
                    return Conn::Failed;
                }
                match conn.clone() {
                    Some(s) => Conn::Up(Box::new(Fake(s, calls.clone(), self.clock.clone()))),
                    None => Conn::Gone,
                }
            })
        }
        fn calls(&self) -> Vec<&'static str> {
            self.calls.borrow().clone()
        }
    }
    impl Drop for World {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
    const OK: Script = Script {
        dump: None,
        release_ok: true,
        ttl_ms: None,
        takes_s: 0,
    };
    const DUMP: [&str; 3] = ["uiautomator", "dump", "/sdcard/x.xml"];

    #[test]
    fn via_stock_and_other_commands_connect_to_nothing_and_a_probe_needs_no_marker() {
        let w = World::new("viastock", &["any"]);
        let o = w.go("shell", &DUMP, true, true, true, "any", Some(OK));
        assert!(o.served.is_none() && o.notes.is_empty());
        let o = w.go("shell", &["ls"], false, true, true, "any", Some(OK));
        assert!(o.served.is_none() && o.notes.is_empty());
        assert_eq!(w.connects.get(), 0);
        // no marker at all, a helper there (started by an adb2 that keeps no marker): found
        let w = World::new("nomarker", &[]);
        let o = w.go("exec-out", &DUMP, false, true, true, "any", Some(OK));
        assert_eq!(o.notes, ["ui-helper"]);
        let o = w.go(
            "shell",
            &["uiautomator", "events"],
            false,
            true,
            true,
            "any",
            Some(OK),
        );
        assert_eq!(o.notes, ["ui-release"]);
        // no helper there: a miss leaves the command as it was
        let w = World::new("nohelper", &[]);
        let o = w.go("shell", &DUMP, false, true, true, "any", None);
        assert!(o.served.is_none() && o.notes.is_empty());
        assert_eq!(w.connects.get(), 1);
    }

    #[test]
    fn a_live_helper_serves_an_exact_dump_and_refreshes_its_entry() {
        let w = World::new("serve", &["any"]);
        let o = w.go("exec-out", &DUMP, false, true, false, "any", Some(OK));
        assert_eq!(o.notes, ["ui-helper"]);
        assert_eq!(
            o.served.unwrap().stdout,
            b"UI hierchary dumped to: /sdcard/x.xml\n"
        );
        assert_eq!(w.calls(), ["dump_file"]);
    }

    #[test]
    fn other_uiautomator_commands_release_first() {
        let w = World::new("other", &["any"]);
        let o = w.go(
            "shell",
            &["uiautomator", "events"],
            false,
            true,
            true,
            "any",
            Some(OK),
        );
        assert!(o.served.is_none());
        assert_eq!(o.notes, ["ui-release"]);
        assert_eq!(w.calls(), ["release"]);
        assert!(
            !marker_lookup(&w.dir, A, 1000),
            "released: the entry is gone"
        );
    }

    #[test]
    fn json_and_a_shell_whose_stdin_stock_would_consume_release_instead_of_serving() {
        let w = World::new("stdin", &["any"]);
        let o = w.go("shell", &DUMP, false, false, true, "any", Some(OK));
        assert_eq!(
            (o.served.is_none(), o.notes.clone()),
            (true, vec!["ui-release"])
        );
        let w = World::new("stdin2", &["any"]);
        let o = w.go("shell", &DUMP, false, true, false, "any", Some(OK));
        assert_eq!(
            (o.served.is_none(), o.notes.clone()),
            (true, vec!["ui-release"])
        );
        // exec-out has no stdin to consume
        let w = World::new("stdin3", &["any"]);
        let o = w.go("exec-out", &DUMP, false, true, false, "any", Some(OK));
        assert_eq!(o.notes, ["ui-helper"]);
    }

    #[test]
    fn a_failed_release_keeps_the_marker_and_is_logged_as_failed() {
        let w = World::new("relfail", &["any"]);
        let s = Script {
            dump: None,
            release_ok: false,
            ttl_ms: None,
            takes_s: 0,
        };
        let o = w.go(
            "shell",
            &["uiautomator", "events"],
            false,
            true,
            true,
            "any",
            Some(s),
        );
        assert_eq!(o.notes, ["ui-release-failed"]);
        assert!(
            marker_lookup(&w.dir, A, 1000),
            "the helper may still hold the slot"
        );
    }

    #[test]
    fn a_dump_the_helper_cannot_make_is_released_and_left_to_stock() {
        for code in ["not_servable", "no_root", "other", "already_registered"] {
            let w = World::new(code, &["any"]);
            let s = Script {
                dump: Some(code),
                release_ok: true,
                ttl_ms: None,
                takes_s: 0,
            };
            let o = w.go("exec-out", &DUMP, false, true, true, "any", Some(s));
            assert!(o.served.is_none(), "{code}");
            assert_eq!(o.notes, ["ui-release"], "{code}");
            assert_eq!(w.calls(), ["dump_file", "release"], "{code}");
        }
        // not idle is an answer of its own: stock's error line
        let w = World::new("notidle", &["any"]);
        let s = Script {
            dump: Some("not_idle"),
            release_ok: true,
            ttl_ms: None,
            takes_s: 0,
        };
        let o = w.go("shell", &DUMP, false, true, true, "any", Some(s));
        assert_eq!(
            o.served.unwrap().stderr,
            b"ERROR: could not get idle state.\n"
        );
        assert_eq!(o.notes, ["ui-helper"]);
    }

    #[test]
    fn no_helper_on_this_device_forgets_this_device_only() {
        let w = World::new("two", &["s:A", "s:B"]);
        let o = w.go("shell", &DUMP, false, true, true, "s:B", None);
        assert!(o.served.is_none() && o.notes.is_empty());
        marker_forget(&w.dir, A, "s:B"); // already gone
        assert!(
            marker_lookup(&w.dir, A, 1000),
            "device A's helper is still recorded"
        );
        w.go("shell", &DUMP, false, true, true, "s:A", None);
        assert!(!marker_lookup(&w.dir, A, 1000));
    }

    #[test]
    fn the_helpers_own_ttl_sets_the_expiry_whatever_the_selector_spelling() {
        // `ui dump -s X --ttl 150`, then a passthrough spelled `-t 1`: its entry must last the
        // helper's 150 s, not a guessed default (reviewer repro of round 2)
        let w = World::new("ttl", &[]);
        marker_note(&w.dir, A, "s:X", Some(30), 1000);
        let s = Script {
            ttl_ms: Some(150_000),
            takes_s: 0,
            release_ok: true,
            dump: None,
        };
        let o = w.go("exec-out", &DUMP, false, true, true, "t:1", Some(s));
        assert_eq!(o.notes, ["ui-helper"]);
        let t1 = read_line(&entry_path(&w.dir, A, "t:1")).unwrap();
        assert_eq!((t1.ttl, t1.expiry), (150, 1000 + 150 + SLACK_SECS));
        marker_forget(&w.dir, A, "s:X");
        assert!(
            marker_lookup(&w.dir, A, 1000 + 149),
            "still held 149 s later"
        );
    }

    #[test]
    fn an_answer_without_a_ttl_keeps_the_longest_one_known_for_the_server() {
        let w = World::new("ttlerr", &[]);
        marker_note(&w.dir, A, "s:X", Some(600), 1000);
        let s = Script {
            dump: Some("not_idle"),
            release_ok: true,
            ttl_ms: None,
            takes_s: 0,
        };
        w.go("shell", &DUMP, false, true, true, "t:1", Some(s));
        assert!(marker_lookup(&w.dir, A, 1000 + 590));
        assert_eq!(read_line(&entry_path(&w.dir, A, "t:1")).unwrap().ttl, 600);
    }

    #[test]
    fn a_helper_that_cannot_be_asked_leaves_the_command_and_the_marker_alone() {
        let w = World::new("failed", &["any"]);
        w.fail.set(true);
        for rest in [&DUMP[..], &["uiautomator", "events"][..]] {
            let o = w.go("exec-out", rest, false, true, true, "any", Some(OK));
            assert!(o.served.is_none() && o.notes.is_empty());
        }
        assert!(w.calls().is_empty());
        assert!(marker_lookup(&w.dir, A, 1000));
    }

    #[test]
    fn a_non_utf8_argument_is_never_the_exact_form() {
        let w = World::new("nonutf8", &["any"]);
        w.non_utf8.set(true);
        let o = w.go("shell", &DUMP, false, true, true, "any", Some(OK));
        assert!(o.served.is_none());
        assert_eq!(o.notes, ["ui-release"]);
        assert_eq!(w.calls(), ["release"]);
    }

    #[test]
    fn a_shell_with_no_command_releases_a_live_helper_and_costs_nothing_without_one() {
        // `printf 'uiautomator dump x\n' | adb shell`: the lines come from stdin. Stock's own
        // option parser decides what is "no command" (`-e none`, `-x -e none`, `--`, '')
        for rest in [
            &[][..],
            &["-t"],
            &["-e", "none"],
            &["-x", "-e", "none"],
            &["-enone"],
            &[""],
            &["--"],
            &["-xe", "none"],
            &["-t", ""],
            &["-T"],
            &["-tt"],
            &["--", ""],
            &["-e", "none", "--"],
            &["-e", "none", ""],
            &["-e", "~"],
            &["-x"],
            &["-ex"],
        ] {
            assert_eq!(classify("shell", rest), Some(Cmd::NoCommand), "{rest:?}");
        }
        // stock rejects these locally (`-e` needs one byte or `none`, `commandline.cpp:723-725`,
        // android-17.0.0_r2) or closes stdin (`-n`): nothing reaches the device, no session
        for rest in [
            &["-e"][..],
            &["-e", "xx"],
            &["-e", ""],
            &["-e", "--"],
            &["-t", "-e"],
            &["-n"],
            &["-Tn"],
            &["-e", "xx", "uiautomator", "dump"],
            &["", ""],
            &[" "],
            &["-"],
            &["--foo"],
            &["-e", "none", "--", "ls"],
        ] {
            assert_eq!(classify("shell", rest), None, "{rest:?}");
        }
        assert_eq!(classify("shell", &["-e", "none", "ls"]), None);
        assert_eq!(classify("exec-out", &[]), None);
        let w = World::new("interactive", &["any"]);
        let o = w.go("shell", &["-e", "none"], false, true, true, "any", Some(OK));
        assert!(o.served.is_none());
        assert_eq!(o.notes, ["ui-release"]);
        let w = World::new("interactive2", &[]);
        let o = w.go("shell", &[], false, true, true, "any", Some(OK));
        assert!(o.notes.is_empty() && w.connects.get() == 0);
    }

    #[test]
    fn the_marker_expiry_counts_from_the_end_of_the_reply() {
        // a dump that waited 8 s for idle: the helper's ui clock started when it ended
        let w = World::new("clock", &[]);
        let s = Script {
            takes_s: 8,
            ttl_ms: Some(10_000),
            ..OK
        };
        w.go("exec-out", &DUMP, false, true, true, "any", Some(s));
        let e = read_line(&entry_path(&w.dir, A, "any")).unwrap();
        assert_eq!(e.expiry, 1008 + 10 + SLACK_SECS);
    }

    #[test]
    fn the_probe_gets_a_quarter_of_the_budget_and_never_more_than_the_cap() {
        let now = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(probe_end(now, now + ms(280)), now + ms(70));
        assert_eq!(probe_end(now, now + ms(1200)), now + ms(300));
        assert_eq!(probe_end(now, now + NO_BUDGET), now + ms(300));
        assert_eq!(probe_end(now, now), now);
    }

    #[test]
    fn a_non_utf8_argument_is_found() {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let bad = std::ffi::OsString::from_vec(b"/sdcard/\xff.xml".to_vec());
            assert!(any_non_utf8(&["shell".into(), bad]));
        }
        assert!(!any_non_utf8(&["shell".into(), "ls".into()]));
    }

    #[test]
    fn only_a_helper_of_this_jar_is_adopted() {
        assert!(matches!(adopt(true), Adopt::Live));
        assert!(matches!(adopt(false), Adopt::Stale));
    }

    #[test]
    fn a_fresh_entry_written_over_an_expired_one_is_not_pruned() {
        let d = tmpdir("prune");
        marker_note(&d, A, "k", Some(5), 100);
        let f = entry_path(&d, A, "k");
        let seen = file_id(&f);
        // a marker_note renames a fresh file over the name between the read and the prune
        marker_note(&d, A, "k", Some(5), 1000);
        prune_if_unchanged(&f, seen);
        assert!(read_line(&f).is_some(), "the fresh entry survived");
        // unchanged expired entries are removed
        let seen = file_id(&f);
        prune_if_unchanged(&f, seen);
        assert!(!f.exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
