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
use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::process::ExitCode;
use std::time::Instant;

/// The whole run when `--timeout` is not given: connect, a cold agent push, capture, encode.
const DEFAULT_BUDGET_MS: u64 = 30_000;

/// Stock's PNG, captured: a screenshot is a few MB (`screencap -p` of a 1080x2424 photo is 1.3 MB).
const STOCK_CAP: usize = 64 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
struct Args {
    output: Option<String>,
    /// Arguments that are not ours: they go to `screencap` as written, which only stock does.
    extra: Vec<String>,
}

const USAGE: &str = "usage: screenshot [-o FILE|-]  (other arguments go to `screencap -p` and force the stock route)";

fn parse(rest: &[&str]) -> Result<Args, String> {
    let mut a = Args {
        output: None,
        extra: Vec::new(),
    };
    let mut it = rest.iter();
    while let Some(&w) = it.next() {
        let value = |v: Option<&&str>| {
            v.map(|s| (*s).to_owned())
                .ok_or_else(|| format!("{w} needs a file name. {USAGE}"))
        };
        if w == "-o" || w == "--output" {
            if a.output.is_some() {
                return Err(format!("{w} is given twice. {USAGE}"));
            }
            a.output = Some(value(it.next())?);
        } else if let Some(v) = w.strip_prefix("--output=") {
            if a.output.is_some() {
                return Err(format!("--output is given twice. {USAGE}"));
            }
            a.output = Some(v.to_owned());
        } else {
            a.extra.push(w.to_owned());
        }
    }
    if a.output.as_deref() == Some("") {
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
    let rest: Vec<&str> = match split.args[at + 1..]
        .iter()
        .map(|a| a.to_str())
        .collect::<Option<_>>()
    {
        Some(r) => r,
        None => return Some(usage(split, "arguments must be valid UTF-8")),
    };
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
                args.extra.join(" ")
            ),
        ));
    }
    if split.json && args.output.as_deref().is_none_or(|o| o == "-") {
        return Some(usage(
            split,
            "--json prints one envelope on stdout, so the PNG needs a file: screenshot -o FILE",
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
fn refuses_tty(output: Option<&str>, stdout_is_tty: bool) -> bool {
    stdout_is_tty && output.is_none_or(|o| o == "-")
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
                    self.args.extra.join(" ")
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
        argv.extend(self.args.extra.iter().map(OsString::from));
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
            Some(path) => write_atomic(path, &d.png),
            None => std::io::stdout()
                .lock()
                .write_all(&d.png)
                .and_then(|()| std::io::stdout().flush()),
        };
        if let Err(e) = written {
            let what = target.map_or("stdout".to_owned(), |p| format!("'{p}'"));
            let f = Failed::new(Kind::Server, format!("cannot write {what}: {e}"), d.via);
            return self.fail(&f, reason);
        }
        if self.split.json {
            let mut s = self.head(true, Some(d.via), reason);
            s.push_str(&format!(
                ",\"path\":{},\"bytes\":{},\"width\":{},\"height\":{},\"format\":\"png\"",
                json::string(target.unwrap_or("-")),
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

/// Write `bytes` to `path`. A regular file (or a symlink to one) goes through a sibling temporary
/// file and a rename onto the resolved path, so a failed write never leaves a truncated PNG under
/// the name the caller will read and a symlink stays a symlink. Anything else that exists
/// (`/dev/null`, a FIFO) is written in place, as stock's `> file` would; a missing path is created.
fn write_atomic(path: &str, bytes: &[u8]) -> std::io::Result<()> {
    let target = match std::fs::metadata(path) {
        Ok(m) if m.is_file() => std::fs::canonicalize(path)?,
        Ok(_) => {
            return std::fs::OpenOptions::new()
                .write(true)
                .open(path)?
                .write_all(bytes);
        }
        Err(_) => std::path::PathBuf::from(path),
    };
    let path = target.to_string_lossy().into_owned();
    let path = path.as_str();
    let tmp = format!("{path}.adb2-tmp-{}", std::process::id());
    let r = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_flag_forms() {
        let a = |r: &[&str]| parse(r).unwrap();
        assert_eq!(a(&[]).output, None);
        assert_eq!(a(&["-o", "x.png"]).output.as_deref(), Some("x.png"));
        assert_eq!(a(&["--output", "x.png"]).output.as_deref(), Some("x.png"));
        assert_eq!(a(&["--output=x.png"]).output.as_deref(), Some("x.png"));
        assert_eq!(a(&["-o", "-"]).output.as_deref(), Some("-"));
    }

    #[test]
    fn anything_else_is_a_screencap_argument() {
        let a = parse(&["-d", "4619827259835644672", "-o", "x.png"]).unwrap();
        assert_eq!(a.extra, ["-d", "4619827259835644672"]);
        assert_eq!(a.output.as_deref(), Some("x.png"));
        assert_eq!(parse(&["/sdcard/a.png"]).unwrap().extra, ["/sdcard/a.png"]);
    }

    #[test]
    fn malformed_output_flags_are_usage_errors() {
        for r in [
            &["-o"][..],
            &["-o", "a", "-o", "b"],
            &["--output="],
            &["-o", ""],
        ] {
            assert!(parse(r).is_err(), "{r:?}");
        }
    }

    #[test]
    fn a_terminal_is_refused_for_stdout_in_both_spellings() {
        assert!(refuses_tty(None, true));
        assert!(refuses_tty(Some("-"), true));
        assert!(!refuses_tty(Some("a.png"), true));
        assert!(!refuses_tty(None, false));
        assert!(!refuses_tty(Some("-"), false));
    }

    #[test]
    fn a_failed_write_leaves_no_file_and_no_temp() {
        let dir = std::env::temp_dir().join(format!("adb2-shot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ok = dir.join("a.png");
        write_atomic(ok.to_str().unwrap(), b"png").unwrap();
        assert_eq!(std::fs::read(&ok).unwrap(), b"png");
        let bad = dir.join("no-such-dir/b.png");
        assert!(write_atomic(bad.to_str().unwrap(), b"png").is_err());
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["a.png"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
