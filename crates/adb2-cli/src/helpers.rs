//! The multi-call helpers `adb2 info` and `adb2 settings get|put` (issue #34). Each is a recipe of
//! named shell commands ([`adb2_core::helper`]). The default route is native (measured faster on
//! an emulator and a USB phone, `bench/results/adb2-info-settings`): all commands in one shell-v2
//! call, split back into the same sections the stock recipe (one `adb shell -n` per command,
//! `--via stock`) produces, so both routes feed one parser. The default hands the recipe to stock,
//! with a `fallback_reason`, whenever native could not start anything on the device: the arguments
//! have no native path, the server is down or of another version, the device lacks shell v2 (the
//! rule of ADR-0004 point 2, as `native.rs` applies it to `shell`). A server `FAIL` in JSON mode
//! (no such serial, several devices) is reported typed and labelled `native`, like `shell --json`.
//!
//! A device-side action never runs twice: once the service request went out, a failure is reported
//! and stock is not tried; `--via native` never hands over; a stock recipe stops at its first
//! failure without retrying. `via` (envelope and `ADB2_VIA_LOG`) names the route that ran last.
//! The commands are also `serve --stdio` methods (`info`, `settings.get`, `settings.put`, [`rpc`]).
//!
//! [`rpc`]: crate::rpc

mod wait;

pub(crate) use wait::{RpcWait, rpc_absent, rpc_default_timeout_ms, rpc_wait};

use crate::budget::{Budget, EXIT_TIMEOUT};
use crate::json::{self, Kind};
use crate::opts::{self, Plan, Split};
use crate::route::Via;
use adb2_core::helper::{self, Section};
use adb2_core::info::{self, Info};
use adb2_core::ops::{Io, Op, Shell, ShellRequest};
use adb2_core::settings::{self, Ns};
use adb2_core::transport::{Error, Server};
use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;
use std::time::Instant;

/// Captured output of one run may not pass this (the recipes print a few KiB).
const CAP: usize = 4 * 1024 * 1024;

/// What `fallback_reason` says when the default route is the stock recipe.
const DEFAULT_STOCK: &str =
    "no native path for these arguments (see --via native); ran the stock recipe";

enum Request {
    Info,
    Get {
        ns: Ns,
        keys: Vec<String>,
    },
    Put {
        ns: Ns,
        pairs: Vec<(String, String)>,
    },
}

impl Request {
    fn op(&self) -> &'static str {
        match self {
            Request::Info => "info",
            Request::Get { .. } => "settings get",
            Request::Put { .. } => "settings put",
        }
    }

    fn plan(&self) -> Result<Vec<(String, String)>, String> {
        match self {
            Request::Info => Ok(info::SECTIONS
                .iter()
                .map(|(n, c)| ((*n).to_owned(), (*c).to_owned()))
                .collect()),
            Request::Get { ns, keys } => settings::get_plan(*ns, keys),
            Request::Put { ns, pairs } => settings::put_plan(*ns, pairs),
        }
    }
}

/// `Some(code)` when the command is one of ours. Under the name `adb` it never is.
pub fn try_run(
    split: &Split,
    argv0: Option<&std::ffi::OsStr>,
    started: Instant,
) -> Option<ExitCode> {
    if opts::invoked_as_adb(argv0) {
        return None;
    }
    let word = split.word()?;
    if word != "info" && word != "settings" && word != "wait" && word != "ready" {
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
            &format!("'{word}' does not take the global 'server' / 'fork-server' word"),
        ));
    }
    if word == "wait" {
        return Some(wait::try_run(split, &rest, started));
    }
    if word == "ready" {
        let words: Vec<&str> = std::iter::once("ready")
            .chain(rest.iter().copied())
            .collect();
        return Some(wait::try_run(split, &words, started));
    }
    let req = match parse(word, &rest) {
        Ok(r) => r,
        Err(m) => return Some(usage(split, &m)),
    };
    if split.via == Via::Agent {
        return Some(usage(
            split,
            &format!(
                "--via agent: '{}' has no agent path (accepts --via auto|native|stock)",
                req.op()
            ),
        ));
    }
    let cmds = match req.plan() {
        Ok(c) => c,
        Err(m) => return Some(usage(split, &m)),
    };
    let budget = split.timeout_ms.map(|ms| Budget::new(ms, started));
    let run = Run {
        split,
        req: &req,
        cmds: &cmds,
        budget,
        started,
    };
    Some(run.go())
}

fn parse(word: &str, rest: &[&str]) -> Result<Request, String> {
    if word == "info" {
        return match rest {
            [] => Ok(Request::Info),
            [a, ..] => Err(format!("info takes no arguments, got '{a}'")),
        };
    }
    let usage = "usage: settings get <system|secure|global> <key>...  |  settings put <system|secure|global> <key>=<value>...";
    match rest {
        ["get", ns, keys @ ..] => {
            let mut seen = std::collections::HashSet::new();
            if let Some(d) = keys.iter().find(|k| !seen.insert(**k)) {
                return Err(format!("settings get: key '{d}' is given twice"));
            }
            Ok(Request::Get {
                ns: settings::parse_ns(ns)?,
                keys: keys.iter().map(|k| (*k).to_owned()).collect(),
            })
        }
        ["put", ns, pairs @ ..] => {
            let mut seen = std::collections::HashSet::new();
            let mut out = Vec::new();
            for p in pairs {
                let (k, v) = p
                    .split_once('=')
                    .ok_or_else(|| format!("settings put: '{p}' is not key=value"))?;
                if !seen.insert(k) {
                    return Err(format!("settings put: key '{k}' is given twice"));
                }
                out.push((k.to_owned(), v.to_owned()));
            }
            Ok(Request::Put {
                ns: settings::parse_ns(ns)?,
                pairs: out,
            })
        }
        [a, ..] if a.starts_with("--") => Err(format!(
            "settings: unknown option '{a}' (save/restore is tracked in #63, not here). {usage}"
        )),
        _ => Err(usage.into()),
    }
}

/// An adb2-only usage error: exit 2 in both modes, an envelope under `--json`.
pub(super) fn usage(split: &Split, msg: &str) -> ExitCode {
    if split.json {
        return crate::json_run::usage(split, msg);
    }
    let _ = writeln!(std::io::stderr(), "adb2: {msg}");
    ExitCode::from(2)
}

struct Run<'a> {
    split: &'a Split,
    req: &'a Request,
    cmds: &'a [(String, String)],
    budget: Option<Budget>,
    started: Instant,
}

/// How a run ended before there were sections to parse.
pub(super) struct Failed {
    pub(super) kind: Kind,
    pub(super) message: String,
    /// Nothing can have run on the device, so the default route may give the recipe to stock.
    pub(super) handoff: bool,
    /// Stock's exit status and the signal that ended the run, for `128+n` and `exit_code`.
    pub(super) signal: Option<(i32, i32)>,
    /// Stock itself was killed by this signal, which adb2 did not send: JSON status 20 and
    /// `exit_code` 128+n as `shell --json`; plain mode ends as passthrough does.
    pub(super) died: Option<i32>,
}

impl Failed {
    pub(super) fn new(kind: Kind, message: String) -> Self {
        Failed {
            kind,
            message,
            handoff: false,
            signal: None,
            died: None,
        }
    }
}

struct Done {
    sections: Vec<Section>,
    via: &'static str,
    transport_id: Option<u64>,
}

impl Run<'_> {
    fn go(&self) -> ExitCode {
        // `ran` is the route that produced the result, for `via` and ADB2_VIA_LOG
        let (res, reason, ran) = match self.split.via {
            Via::Native => (self.native(), None, "native"),
            Via::Stock => (self.stock(), Some("--via stock".to_owned()), "stock-adb"),
            // measured faster on both devices (bench/results/adb2-info-settings): native by
            // default, the stock recipe where native declines the global arguments or could not
            // start anything on the device (server down, no shell v2, stale server)
            _ => match self.native() {
                Err(f) if f.handoff => {
                    let why = if f.kind == Kind::Usage {
                        DEFAULT_STOCK.to_owned()
                    } else {
                        format!(
                            "native path failed before anything ran on the device ({}); ran the stock recipe",
                            f.message
                        )
                    };
                    (self.stock(), Some(why), "stock-adb")
                }
                r => (r, None, "native"),
            },
        };
        let reason = reason.as_deref();
        match res {
            Ok(d) => {
                crate::via::note(d.via);
                self.render(&d, reason)
            }
            Err(f) => {
                crate::via::note(ran);
                self.fail(&f, reason, ran)
            }
        }
    }

    /// One shell-v2 call running every command; `--via native` never hands over to stock.
    fn native(&self) -> Result<Done, Failed> {
        let mut probe: Vec<OsString> = self.split.args[..self.split.command.unwrap_or(0)].to_vec();
        probe.extend(["shell".into(), "true".into()]);
        let n = match opts::plan(&probe, &|k| std::env::var_os(k)) {
            Plan::Shell(n) => n,
            Plan::Decline(why) => {
                return Err(Failed {
                    kind: Kind::Usage,
                    message: format!(
                        "--via native: these arguments have no native path ({why}); use --via stock"
                    ),
                    handoff: true,
                    signal: None,
                    died: None,
                });
            }
            _ => unreachable!("a `shell true` plan is a shell plan or a decline"),
        };
        let sentinel = sentinel();
        let script = helper::script(
            &sentinel,
            &self
                .cmds
                .iter()
                .map(|(n, c)| (n.as_str(), c.as_str()))
                .collect::<Vec<_>>(),
        );
        let req = ShellRequest {
            selector: n.selector,
            term: None,
            command: script,
            stop_on_write_error: true,
        };
        let server = match self.budget {
            Some(b) => Server::new(n.server).with_deadline(b.deadline()),
            None => Server::new(n.server),
        };
        let mut out = LimitedBuf::default();
        let mut err = LimitedBuf::default();
        let io = Io {
            stdin: None,
            out: &mut out,
            err: &mut err,
        };
        let r = Shell::run(&server, &req, io).map_err(|e| self.native_failure(&e))?;
        if out.over || err.over {
            return Err(Failed {
                kind: Kind::OutputLimit,
                message: "the device printed more than the helper's output cap".into(),
                handoff: false,
                signal: None,
                died: None,
            });
        }
        if !r.exit_seen {
            return Err(Failed {
                kind: Kind::Protocol,
                message: "the shell stream ended without an exit status (device gone or connection reset)"
                    .into(),
                handoff: false,
                signal: None,
                died: None,
            });
        }
        let names: Vec<&str> = self.cmds.iter().map(|c| c.0.as_str()).collect();
        let sections = helper::parse_sections(&sentinel, &out.buf, &names).map_err(|m| Failed {
            kind: Kind::Protocol,
            message: m,
            handoff: false,
            signal: None,
            died: None,
        })?;
        Ok(Done {
            sections,
            via: "native",
            transport_id: r.transport_id,
        })
    }

    fn native_failure(&self, e: &Error) -> Failed {
        native_failure(self.split, self.budget, e)
    }

    /// One stock `adb shell -n '<command>'` per command, in order, each at most once.
    #[cfg(any(unix, windows))]
    fn stock(&self) -> Result<Done, Failed> {
        let prefix = &self.split.args[..self.split.command.unwrap_or(0)];
        let mut sections = Vec::with_capacity(self.cmds.len());
        for (name, cmd) in self.cmds {
            sections.push(stock_call(prefix, name, cmd, self.budget)?);
        }
        Ok(Done {
            sections,
            via: "stock-adb",
            transport_id: None,
        })
    }

    #[cfg(not(any(unix, windows)))]
    fn stock(&self) -> Result<Done, Failed> {
        Err(Failed {
            kind: Kind::StockAdb,
            message: "passthrough is not supported on this platform".into(),
            handoff: false,
            signal: None,
            died: None,
        })
    }

    // ---- output ----

    fn head(&self, ok: bool, via: Option<&str>, reason: Option<&str>, tid: Option<u64>) -> String {
        let mut s = format!(
            "{{\"schema\":1,\"op\":{},\"ok\":{ok}",
            json::string(self.req.op())
        );
        if let Some(v) = via {
            s.push_str(&format!(",\"via\":{}", json::string(v)));
        }
        if let Some(r) = reason {
            s.push_str(&format!(",\"fallback_reason\":{}", json::string(r)));
        }
        if let Some(serial) = &self.split.serial {
            s.push_str(&format!(",\"serial\":{}", json::string(serial)));
        }
        if let Some(id) = tid.or(self.split.transport_id) {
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

    fn fail(&self, f: &Failed, reason: Option<&str>, ran: &str) -> ExitCode {
        if self.split.json {
            let via = (f.kind != Kind::Usage).then_some(ran);
            let mut s = self.head(false, via, reason, None);
            // stock killed by a signal: status 20 and `exit_code`, no `error`, as `shell --json`
            if f.died.is_none() {
                s.push_str(&format!(
                    ",\"error\":{{\"kind\":{},\"message\":{}}}",
                    json::string(f.kind.name()),
                    json::string(&f.message)
                ));
            }
            if let Some((_, code)) = f.signal {
                // as passthrough: stock's own status rides along
                s.push_str(&format!(",\"exit_code\":{code}"));
            }
            if let Some(n) = f.died {
                s.push_str(&format!(",\"exit_code\":{}", 128 + n));
            }
            let status = match (f.signal, f.died) {
                (Some((n, _)), _) => (128 + n) as u8,
                (None, Some(_)) => 20,
                (None, None) => f.kind.exit(),
            };
            return self.tail(s, status);
        }
        let _ = writeln!(std::io::stderr(), "adb2: {}", f.message);
        if let Some(n) = f.signal.map(|(n, _)| n).or(f.died) {
            return crate::passthrough::die_of_signal(n);
        }
        match f.kind {
            Kind::Usage => ExitCode::from(2),
            Kind::Timeout => ExitCode::from(EXIT_TIMEOUT),
            _ => ExitCode::from(1),
        }
    }

    fn render(&self, d: &Done, reason: Option<&str>) -> ExitCode {
        match self.req {
            Request::Info => {
                let i = info::parse(&d.sections);
                if self.split.json {
                    let mut s = self.head(true, Some(d.via), reason, d.transport_id);
                    s.push_str(&format!(",\"info\":{}", info_json(&i)));
                    return self.tail(s, 0);
                }
                let _ = std::io::stdout().write_all(info_plain(&i).as_bytes());
                ExitCode::SUCCESS
            }
            Request::Get { keys, .. } => {
                let vals = settings::get_results(&d.sections);
                let failed: Vec<(&String, i32)> = keys
                    .iter()
                    .zip(&d.sections)
                    .filter(|(_, s)| s.code != 0)
                    .map(|(k, s)| (k, s.code))
                    .collect();
                if self.split.json {
                    let mut s = self.head(failed.is_empty(), Some(d.via), reason, d.transport_id);
                    let obj: Vec<String> = keys
                        .iter()
                        .zip(&vals)
                        .map(|(k, v)| format!("{}:{}", json::string(k), opt_str(v.as_deref())))
                        .collect();
                    s.push_str(&format!(",\"values\":{{{}}}", obj.join(",")));
                    if !failed.is_empty() {
                        let e: Vec<String> = failed
                            .iter()
                            .map(|(k, c)| format!("{}:{c}", json::string(k)))
                            .collect();
                        s.push_str(&format!(",\"errors\":{{{}}}", e.join(",")));
                    }
                    return self.tail(s, if failed.is_empty() { 0 } else { 20 });
                }
                // one line per key, so the lines still line up with the keys: the values that
                // were read are printed even when another failed, whose line is empty
                let text: String = vals
                    .iter()
                    .zip(&d.sections)
                    .map(|(v, s)| {
                        if s.code != 0 {
                            "\n".to_owned()
                        } else {
                            format!("{}\n", v.as_deref().unwrap_or("null"))
                        }
                    })
                    .collect();
                let _ = std::io::stdout().write_all(text.as_bytes());
                for (k, c) in &failed {
                    let _ = writeln!(
                        std::io::stderr(),
                        "adb2: settings get {k}: the device command exited {c}"
                    );
                }
                ExitCode::from(u8::from(!failed.is_empty()))
            }
            Request::Put { pairs, .. } => {
                let wanted: Vec<&str> = pairs.iter().map(|p| p.1.as_str()).collect();
                let res = settings::put_results(&d.sections, &wanted);
                let all_ok = res.iter().all(|r| r.ok);
                if self.split.json {
                    let mut s = self.head(all_ok, Some(d.via), reason, d.transport_id);
                    let arr: Vec<String> = pairs
                        .iter()
                        .zip(&res)
                        .map(|((k, _), r)| {
                            format!(
                                "{{\"key\":{},\"value\":{},\"ok\":{}}}",
                                json::string(k),
                                opt_str(r.value.as_deref()),
                                r.ok
                            )
                        })
                        .collect();
                    s.push_str(&format!(",\"results\":[{}]", arr.join(",")));
                    return self.tail(s, if all_ok { 0 } else { 20 });
                }
                for ((k, v), r) in pairs.iter().zip(&res) {
                    if !r.ok {
                        let _ = writeln!(
                            std::io::stderr(),
                            "adb2: settings put {k}: read back {} instead of '{v}'",
                            r.value
                                .as_deref()
                                .map_or("nothing".into(), |x| format!("'{x}'"))
                        );
                    }
                }
                ExitCode::from(u8::from(!all_ok))
            }
        }
    }
}

pub(super) fn native_failure(split: &Split, budget: Option<Budget>, e: &Error) -> Failed {
    let mut message = String::from_utf8_lossy(&e.message_bytes()).into_owned();
    let started = e.command_may_have_started();
    let kind = if e.is_timeout() {
        // after the service request any timeout is ours; before it, only once the budget is
        // spent (a short setup timeout inside a longer budget still goes to stock)
        // With `--json` and no budget it is ours too, as for `shell --json`: stock has no
        // read timeout, so an unbounded handoff could hang forever.
        let ours = started || budget.map_or(split.json, |b| b.expired());
        if let Some(b) = budget.filter(|_| ours) {
            message = b.message();
        }
        return Failed {
            kind: Kind::Timeout,
            message,
            handoff: !ours,
            signal: None,
            died: None,
        };
    } else {
        match e {
            Error::Fail(m) => json::classify_fail(m),
            Error::ServiceRequested(inner) => match &**inner {
                Error::Fail(m) => json::classify_fail(m),
                Error::Eof | Error::Status(_) | Error::Protocol(_) => Kind::Protocol,
                _ => Kind::Server,
            },
            _ => Kind::Server,
        }
    };
    // `shell --json` reports a server FAIL before the service request (no such serial,
    // several devices) typed instead of handing it to stock; plain mode hands it over
    let reported = split.json && matches!(e, Error::Fail(_));
    Failed {
        kind,
        message,
        handoff: !started && !reported,
        signal: None,
        died: None,
    }
}

/// One stock `adb <prefix> shell -n '<cmd>'`, captured, and classified: a typed [`Failed`] when stock
/// itself failed (device selection, server, signal, cap, timeout), else the device command's own
/// section (whatever its exit status).
#[cfg(any(unix, windows))]
pub(super) fn stock_call(
    prefix: &[OsString],
    name: &str,
    cmd: &str,
    budget: Option<Budget>,
) -> Result<Section, Failed> {
    let mut args = prefix.to_vec();
    args.extend(["shell".into(), "-n".into(), cmd.into()]);
    let c = crate::passthrough::run_captured(&args, CAP, budget.map(|b| b.end()))
        .map_err(|m| Failed::new(Kind::StockAdb, m))?;
    // No end marker here, so a cut answer cannot be told from a whole one held open: `37` of
    // `370` must not pass.
    if c.timed_out || c.cut {
        return Err(Failed::new(
            Kind::Timeout,
            budget.map_or_else(String::new, |b| b.message()),
        ));
    }
    if let Some(sig) = c.signal {
        return Err(Failed {
            signal: Some((sig, c.code)),
            ..Failed::new(Kind::Interrupted, format!("interrupted by signal {sig}"))
        });
    }
    if c.over_cap {
        return Err(Failed::new(
            Kind::OutputLimit,
            "stock printed more than the helper's output cap".into(),
        ));
    }
    if let Some(n) = c.died_of {
        return Err(Failed {
            died: Some(n),
            ..Failed::new(
                Kind::StockAdb,
                format!("stock adb was killed by signal {n}{}", signal_name(n)),
            )
        });
    }
    // stock names its errors with its own basename (`adb: `, `adb.exe: `)
    let stderr = normalize_prefix(&c.stderr, &c.stock);
    if c.code != 0
        && let Some((kind, message)) = json::classify_stock_stderr(&stderr)
    {
        return Err(Failed::new(kind, message));
    }
    if stock_itself_failed(c.code, &c.stdout, &stderr) {
        // stock itself failed (server down, protocol fault): not the device command's own
        // failure, so the recipe stops here instead of reading every field as unset
        return Err(Failed::new(
            Kind::Server,
            String::from_utf8_lossy(&stderr).trim_end().to_owned(),
        ));
    }
    Ok(Section {
        name: name.to_owned(),
        stdout: c.stdout,
        code: c.code,
    })
}

/// Stock's stderr with its own `<basename>: ` prefix (`adb: `, `adb.exe: `, a renamed copy) made
/// `adb: `, the form the classifier knows (`adb_client.cpp:449` prints the executable's basename).
fn normalize_prefix(stderr: &[u8], stock: &std::path::Path) -> Vec<u8> {
    let Some(name) = stock.file_name().and_then(|n| n.to_str()) else {
        return stderr.to_vec();
    };
    let own = format!("{name}: ");
    let own = own.as_bytes();
    let mut out = Vec::with_capacity(stderr.len());
    for line in stderr.split_inclusive(|&b| b == b'\n') {
        match line.strip_prefix(own) {
            Some(rest) if own != b"adb: " => {
                out.extend_from_slice(b"adb: ");
                out.extend_from_slice(rest);
            }
            _ => out.extend_from_slice(line),
        }
    }
    out
}

/// Did stock adb itself fail (server down, protocol fault), as opposed to the device command?
/// Stock's own failure of `shell` exits 1 (`adb_client.cpp:460`) with nothing on stdout and its
/// last stderr line `adb: ...` / `error: ...`; the device's exit status is the command's own, so
/// any other code, or any stdout, is the device's. The residual case, a device command that exits
/// 1 with no stdout and ends its stderr with such a line, reads as a server failure: the run stops
/// with a visible `server` error and no value is invented, which is the safe side (the
/// device-selection classifier in `json_run.rs` closes it with a probe; a recipe would pay one more
/// call per failure for it).
fn stock_itself_failed(code: i32, stdout: &[u8], stderr: &[u8]) -> bool {
    code == 1
        && stdout.is_empty()
        && String::from_utf8_lossy(stderr)
            .lines()
            .rfind(|l| !l.trim().is_empty())
            .is_some_and(|l| l.starts_with("adb: ") || l.starts_with("error: "))
}

/// ` (SIGSEGV)` for the common signals, empty otherwise (numbers are the Linux/macOS common ones).
fn signal_name(n: i32) -> &'static str {
    match n {
        1 => " (SIGHUP)",
        2 => " (SIGINT)",
        3 => " (SIGQUIT)",
        6 => " (SIGABRT)",
        9 => " (SIGKILL)",
        11 => " (SIGSEGV)",
        13 => " (SIGPIPE)",
        15 => " (SIGTERM)",
        _ => "",
    }
}

fn opt_str(v: Option<&str>) -> String {
    v.map_or_else(|| "null".into(), json::string)
}

fn opt_num<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or_else(|| "null".into(), |x| x.to_string())
}

fn info_json(i: &Info) -> String {
    let screen = i.screen.as_ref().map_or_else(
        || "null".into(),
        |s| {
            format!(
                "{{\"width\":{},\"height\":{},\"density\":{}}}",
                s.width,
                s.height,
                opt_num(s.density)
            )
        },
    );
    let battery = i.battery.as_ref().map_or_else(
        || "null".into(),
        |b| {
            format!(
                "{{\"level\":{},\"status\":{},\"powered\":{}}}",
                b.level,
                opt_num(b.status),
                b.powered
            )
        },
    );
    format!(
        "{{\"model\":{},\"sdk\":{},\"release\":{},\"abi\":{},\"locale\":{},\"screen\":{screen},\"battery\":{battery},\"foreground\":{},\"ime\":{},\"uptime_s\":{},\"data_free_kb\":{}}}",
        opt_str(i.model.as_deref()),
        opt_num(i.sdk),
        opt_str(i.release.as_deref()),
        opt_str(i.abi.as_deref()),
        opt_str(i.locale.as_deref()),
        opt_str(i.foreground.as_deref()),
        opt_str(i.ime.as_deref()),
        opt_num(i.uptime_s),
        opt_num(i.data_free_kb),
    )
}

fn info_plain(i: &Info) -> String {
    let t = |v: Option<String>| v.unwrap_or_else(|| "unknown".into());
    let mut s = String::new();
    let mut line = |k: &str, v: String| s.push_str(&format!("{k}: {v}\n"));
    line("model", t(i.model.clone()));
    line("sdk", t(i.sdk.map(|v| v.to_string())));
    line("release", t(i.release.clone()));
    line("abi", t(i.abi.clone()));
    line("locale", t(i.locale.clone()));
    line(
        "screen",
        t(i.screen.as_ref().map(|s| {
            format!(
                "{}x{} @{}dpi",
                s.width,
                s.height,
                s.density.map_or("?".into(), |d| d.to_string())
            )
        })),
    );
    line(
        "battery",
        t(i.battery
            .as_ref()
            .map(|b| format!("{}%{}", b.level, if b.powered { " (powered)" } else { "" }))),
    );
    line("foreground", t(i.foreground.clone()));
    line("ime", t(i.ime.clone()));
    line("uptime_s", t(i.uptime_s.map(|v| v.to_string())));
    line("data_free_kb", t(i.data_free_kb.map(|v| v.to_string())));
    s
}

// ---- `serve --stdio` (rpc.rs): the same recipes, one shell-v2 call per method ----

/// A `serve --stdio` request for one of the helpers, validated like the command line is.
pub(crate) struct RpcCall {
    req: Request,
    cmds: Vec<(String, String)>,
}

/// `method` is `info`, `settings.get` or `settings.put`; `params` carry `ns` and `keys` (array
/// of strings) or `values` (object key -> string). `Err` is an invalid-params message.
pub(crate) fn rpc_call(method: &str, params: &serde_json::Value) -> Result<RpcCall, String> {
    let ns = || -> Result<Ns, String> {
        settings::parse_ns(
            params
                .get("ns")
                .and_then(|v| v.as_str())
                .ok_or("params.ns must be a string: system, secure or global")?,
        )
    };
    let req = match method {
        "info" => Request::Info,
        "settings.get" => {
            let keys: Vec<String> = params
                .get("keys")
                .and_then(|v| v.as_array())
                .and_then(|a| {
                    a.iter()
                        .map(|k| k.as_str().map(str::to_owned))
                        .collect::<Option<_>>()
                })
                .ok_or("params.keys must be an array of strings")?;
            let mut seen = std::collections::HashSet::new();
            if let Some(d) = keys.iter().find(|k| !seen.insert(k.as_str())) {
                return Err(format!("settings.get: key '{d}' is given twice"));
            }
            Request::Get { ns: ns()?, keys }
        }
        "settings.put" => {
            let pairs: Vec<(String, String)> = params
                .get("values")
                .and_then(|v| v.as_object())
                .and_then(|o| {
                    o.iter()
                        .map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_owned())))
                        .collect::<Option<_>>()
                })
                .ok_or("params.values must be an object of key -> string")?;
            Request::Put { ns: ns()?, pairs }
        }
        m => return Err(format!("not a helper method: {m}")),
    };
    let cmds = req.plan()?;
    Ok(RpcCall { req, cmds })
}

impl RpcCall {
    pub(crate) fn script(&self, sentinel: &str) -> String {
        helper::script(
            sentinel,
            &self
                .cmds
                .iter()
                .map(|(n, c)| (n.as_str(), c.as_str()))
                .collect::<Vec<_>>(),
        )
    }

    pub(crate) fn parse(&self, sentinel: &str, out: &[u8]) -> Result<Vec<Section>, String> {
        let names: Vec<&str> = self.cmds.iter().map(|c| c.0.as_str()).collect();
        helper::parse_sections(sentinel, out, &names)
    }

    /// The result object, without `via`. A failed `settings get` key is `null` and listed in
    /// `errors`; `ok` is false when any key failed or a put did not read back.
    pub(crate) fn result(&self, sections: &[Section]) -> serde_json::Value {
        use serde_json::{Value, json};
        match &self.req {
            Request::Info => {
                let i = info::parse(sections);
                json!({"info": serde_json::from_str::<Value>(&info_json(&i)).unwrap_or(Value::Null)})
            }
            Request::Get { keys, .. } => {
                let vals = settings::get_results(sections);
                let mut values = serde_json::Map::new();
                let mut errors = serde_json::Map::new();
                for ((k, v), s) in keys.iter().zip(&vals).zip(sections) {
                    values.insert(k.clone(), json!(v));
                    if s.code != 0 {
                        errors.insert(k.clone(), json!(s.code));
                    }
                }
                let mut o = json!({"ok": errors.is_empty(), "values": values});
                if !errors.is_empty() {
                    o["errors"] = Value::Object(errors);
                }
                o
            }
            Request::Put { pairs, .. } => {
                let wanted: Vec<&str> = pairs.iter().map(|p| p.1.as_str()).collect();
                let res = settings::put_results(sections, &wanted);
                let results: Vec<Value> = pairs
                    .iter()
                    .zip(&res)
                    .map(|((k, _), r)| json!({"key": k, "value": r.value, "ok": r.ok}))
                    .collect();
                json!({"ok": res.iter().all(|r| r.ok), "results": results})
            }
        }
    }
}

/// A marker no device output can predict: pid and clock, so a setting whose value imitates a marker
/// cannot forge a section. `ADB2_TEST_SENTINEL` pins it for tests (the service string is compared
/// byte for byte by the scripted fake server).
pub(crate) fn sentinel() -> String {
    sentinel_from(std::env::var("ADB2_TEST_SENTINEL").ok())
}

fn sentinel_from(knob: Option<String>) -> String {
    // The knob exists only in debug builds (tests); a release build never reads it. It must be a
    // plain token so it cannot be spliced into the device script as shell text.
    #[cfg(debug_assertions)]
    if let Some(s) = knob
        && s.len() >= 8
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"@_-".contains(&b))
    {
        return s;
    }
    #[cfg(not(debug_assertions))]
    let _ = knob;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("@@adb2-{}-{nanos}@@", std::process::id())
}

/// A buffer that refuses bytes past [`CAP`] (`stop_on_write_error` then ends the stream).
#[derive(Default)]
pub(super) struct LimitedBuf {
    pub(super) buf: Vec<u8>,
    pub(super) over: bool,
}

impl Write for LimitedBuf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if self.buf.len() + b.len() > CAP {
            self.over = true;
            return Err(std::io::Error::other("output cap"));
        }
        self.buf.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::sentinel_from;

    /// F4: no knob means a nonce: not empty, carries the pid, and differs between runs.
    #[test]
    fn the_production_sentinel_is_a_non_empty_non_constant_nonce() {
        let a = sentinel_from(None);
        std::thread::sleep(std::time::Duration::from_millis(2));
        let b = sentinel_from(None);
        assert!(a.starts_with("@@adb2-") && a.ends_with("@@"), "{a}");
        assert!(a.contains(&std::process::id().to_string()), "{a}");
        assert!(a.len() > 20, "{a}");
        assert_ne!(a, b);
    }

    /// F4: a knob is only honoured when it is a plain token; it is never spliced raw into the script.
    /// (The last assertion needs the knob, which release builds compile out.)
    #[test]
    #[cfg_attr(
        not(debug_assertions),
        ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
    )]
    fn a_weak_or_hostile_knob_is_ignored() {
        for bad in [
            "",
            "x",
            "x'; reboot; echo '",
            "has space abcdefgh",
            "a\nb12345678",
        ] {
            let s = sentinel_from(Some(bad.into()));
            assert!(s.starts_with("@@adb2-"), "{bad:?} -> {s}");
        }
        assert_eq!(
            sentinel_from(Some("@@test-sentinel@@".into())),
            "@@test-sentinel@@"
        );
    }
}
