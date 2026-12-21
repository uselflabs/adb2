//! `adb2 screenshot [-o FILE]` (#74): one PNG of the screen, by the fastest route that is exact.
//!
//! Default route (`native`): `screencap | adb2-agent encode png-fast` in one `shell,v2` call
//! ([`adb2_core::screenshot`]), pixel-identical to stock's `screencap -p` (`docs/research/screen-ui.md`
//! section 2 B). Anything that is not certain falls back to the stock recipe
//! `exec-out screencap -p` and says why (`fallback_reason`): shell v2 missing, no agent for the
//! ABI, a root adbd, a frame format the encoder is not verified for, a cut-short `screencap`, extra
//! `screencap` flags. A screenshot only reads the device, so stock may run after a failed attempt
//! (the double-run rule of ADR-0004 point 2 concerns commands that change the device).
//!
//! Output is only ever a PNG that passed [`adb2_core::screenshot::check_png`], written to `-o`
//! through a temporary file and a rename, so a failure never leaves a truncated file behind.
//! Plain mode of `exec-out screencap -p` itself is untouched: it stays stock's bytes (ADR-0003).
//! Every wait is bounded: `--timeout`, else [`DEFAULT_BUDGET_MS`] for the whole run.

use crate::budget::{Budget, EXIT_TIMEOUT};
use crate::json::{self, Kind};
use crate::opts::{self, Plan, Split};
use crate::route::Via;
use adb2_core::agent::AgentError;
use adb2_core::screenshot::{self, Shot, ShotError};
use adb2_core::transport::{Error, Server};
use std::ffi::{OsStr, OsString};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

/// The whole run when `--timeout` is not given: connect, a cold agent push, capture, encode.
const DEFAULT_BUDGET_MS: u64 = 30_000;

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
    if split.via == Via::Agent {
        return Some(usage(
            split,
            "--via agent: 'screenshot' has no agent path (accepts --via auto|native|stock)",
        ));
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
            .is_some_and(|o| is_same_file_as_fd(Path::new(o), 1))
    {
        return Some(usage(
            split,
            "--json prints its envelope on stdout, so -o must not name stdout; give another file",
        ));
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
    };
    Some(run.go())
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

#[cfg(not(unix))]
fn is_same_file_as_fd(_path: &Path, _fd: i32) -> bool {
    false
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
}

/// A finished PNG and how it was made.
struct Done {
    png: Vec<u8>,
    width: u32,
    height: u32,
    via: &'static str,
    /// Native only: the agent had to be pushed first.
    pushed: Option<bool>,
}

struct Failed {
    kind: Kind,
    message: String,
    /// A command's exit code, when one ran and ended non-zero (status 20).
    exit_code: Option<i32>,
    via: &'static str,
}

impl Failed {
    fn new(kind: Kind, message: String, via: &'static str) -> Self {
        Failed {
            kind,
            message,
            exit_code: None,
            via,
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

/// What the native attempt left to decide.
enum Native {
    Done(Done),
    /// Nothing usable came out of it; stock may take over, with this as the `fallback_reason`.
    Decline(String),
    Fail(Failed),
}

impl Run<'_> {
    fn go(&self) -> ExitCode {
        let (res, reason) = match self.split.via {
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
        match res {
            Ok(d) => {
                crate::via::note(d.via);
                self.deliver(d, reason.as_deref())
            }
            Err(f) => {
                crate::via::note(f.via);
                self.fail(&f, reason.as_deref())
            }
        }
    }

    fn native(&self) -> Native {
        let mut probe: Vec<OsString> = self.split.args[..self.split.command.unwrap_or(0)].to_vec();
        probe.extend(["shell".into(), "true".into()]);
        let n = match opts::plan(&probe, &|k| std::env::var_os(k)) {
            Plan::Shell(n) => n,
            Plan::Decline(why) => {
                return Native::Decline(format!(
                    "these global arguments have no native path: {why}"
                ));
            }
            _ => unreachable!("a `shell true` plan is a shell plan or a decline"),
        };
        let server = Server::new(n.server).with_deadline(self.budget.deadline());
        let bin_for = |triple: &str| {
            std::fs::read(crate::serve::agent_dir()?.join(format!("adb2-agent-{triple}"))).ok()
        };
        let r = screenshot::capture_png(&server, &n.selector, &bin_for, self.budget.deadline());
        match r {
            Ok(Shot {
                png,
                width,
                height,
                pushed,
                ..
            }) => Native::Done(Done {
                png,
                width,
                height,
                via: "native",
                pushed: Some(pushed),
            }),
            Err(e) => self.classify(e),
        }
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
            .map_err(|m| fail(Kind::StockAdb, m))?;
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

    fn deliver(&self, d: Done, reason: Option<&str>) -> ExitCode {
        let target = self.args.output.as_deref().filter(|o| *o != "-");
        let written = match target {
            Some(path) => write_output(Path::new(path), &d.png, self.budget.end()),
            None => std::io::stdout()
                .lock()
                .write_all(&d.png)
                .and_then(|()| std::io::stdout().flush()),
        };
        if let Err(e) = written {
            let what = target.map_or("stdout".to_owned(), |p| {
                format!("'{}'", p.to_string_lossy())
            });
            let f = if e.kind() == std::io::ErrorKind::TimedOut {
                Failed::new(
                    Kind::Timeout,
                    format!("{}: opening {what} did not finish", self.budget.message()),
                    d.via,
                )
            } else {
                Failed::new(Kind::Server, format!("cannot write {what}: {e}"), d.via)
            };
            return self.fail(&f, reason);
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
            return self.tail(s, 0);
        }
        ExitCode::SUCCESS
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

/// Write `bytes` to `path` the way the shell's `> path` would, except that a regular file is
/// replaced whole or not at all:
/// - an existing regular file, or a symlink to one: a sibling temporary file and a rename onto the
///   resolved path, so a failed write leaves no truncated PNG and a symlink stays a symlink. When
///   the temporary file cannot be created (read-only directory) and the file itself is writable,
///   it is written in place;
/// - a dangling symlink: written through, creating its target; it fails when the target's
///   directory is missing, as `>` does;
/// - a missing path: the same temporary file and rename;
/// - any other file (`/dev/null`, a tty, a FIFO): opened and written in place. The open is
///   non-blocking and retried until `end`, because opening a FIFO nobody reads blocks forever
///   (`TimedOut` at `end`); the descriptor is made blocking again before the write.
fn write_output(path: &Path, bytes: &[u8], end: Instant) -> std::io::Result<()> {
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() => replace_file(&std::fs::canonicalize(path)?, bytes, true),
        Ok(_) => open_special(path, end)?.write_all(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if std::fs::symlink_metadata(path).is_ok() {
                std::fs::File::create(path)?.write_all(bytes)
            } else {
                replace_file(path, bytes, false)
            }
        }
        Err(e) => Err(e),
    }
}

fn replace_file(path: &Path, bytes: &[u8], exists: bool) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".adb2-tmp-{}", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let r = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    let Err(e) = r else { return Ok(()) };
    let _ = std::fs::remove_file(&tmp);
    let denied = matches!(e.kind(), std::io::ErrorKind::PermissionDenied)
        || e.raw_os_error() == Some(libc_erofs());
    if exists && denied {
        return std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(path)?
            .write_all(bytes);
    }
    Err(e)
}

#[cfg(unix)]
fn libc_erofs() -> i32 {
    libc::EROFS
}
#[cfg(not(unix))]
fn libc_erofs() -> i32 {
    -1
}

#[cfg(unix)]
fn open_special(path: &Path, end: Instant) -> std::io::Result<std::fs::File> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
        {
            // ENXIO: a FIFO with no reader yet
            Err(e) if e.raw_os_error() == Some(libc::ENXIO) => {
                if Instant::now() >= end {
                    return Err(std::io::ErrorKind::TimedOut.into());
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => return Err(e),
            Ok(f) => {
                let fd = f.as_raw_fd();
                // SAFETY: fd is the open descriptor owned by `f`.
                let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
                if flags < 0
                    // SAFETY: as above.
                    || unsafe { libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK) } < 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                return Ok(f);
            }
        }
    }
}

#[cfg(not(unix))]
fn open_special(path: &Path, _end: Instant) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new().write(true).open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::path::PathBuf;
    use std::time::Duration;

    fn p(r: &[&str]) -> Result<Args, String> {
        let v: Vec<&OsStr> = r.iter().map(OsStr::new).collect();
        parse(&v)
    }

    fn soon(ms: u64) -> Instant {
        Instant::now() + Duration::from_millis(ms)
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
        match write_output(&f, b"png", soon(1000)) {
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
        write_output(&ok, b"png", soon(1000)).unwrap();
        assert_eq!(std::fs::read(&ok).unwrap(), b"png");
        assert!(write_output(&dir.join("no-such-dir/b.png"), b"png", soon(1000)).is_err());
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
        write_output(&link, b"png", soon(1000)).unwrap();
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
        assert!(write_output(&bad, b"png", soon(1000)).is_err());
        assert!(
            std::fs::symlink_metadata(&bad)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_writable_file_in_a_read_only_directory_is_written_in_place() {
        use std::os::unix::fs::PermissionsExt;
        // SAFETY: geteuid has no preconditions. Root ignores directory modes: nothing to show.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let dir = scratch("rodir");
        let f = dir.join("a.png");
        std::fs::write(&f, b"old-old").unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let r = write_output(&f, b"png", soon(1000));
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        r.unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"png");
    }

    #[cfg(unix)]
    fn mkfifo(path: &std::path::Path) {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: c is a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    }

    #[cfg(unix)]
    #[test]
    fn opening_a_fifo_nobody_reads_ends_at_the_deadline() {
        let dir = scratch("fifo-none");
        let f = dir.join("pipe");
        mkfifo(&f);
        let t = Instant::now();
        let e = write_output(&f, b"png", soon(300)).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::TimedOut, "{e}");
        assert!(t.elapsed() < Duration::from_secs(2));
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_whose_reader_arrives_late_gets_the_bytes() {
        let dir = scratch("fifo-late");
        let f = dir.join("pipe");
        mkfifo(&f);
        let g = f.clone();
        let r = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            std::fs::read(g).unwrap()
        });
        write_output(&f, b"png", soon(3000)).unwrap();
        assert_eq!(r.join().unwrap(), b"png");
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
