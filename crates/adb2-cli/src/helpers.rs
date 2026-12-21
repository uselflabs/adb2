//! The multi-call helpers `adb2 info` and `adb2 settings get|put` (issue #34). Each is a recipe of
//! named shell commands ([`adb2_core::helper`]). The default route is the stock recipe, one
//! `adb shell` call per command (ADR-0004 §1: no fast default without a same-session emulator and
//! USB measurement). `--via native` runs the same commands in one shell-v2 call and splits the
//! output into the same sections, so both routes feed one parser. Not in the route table yet
//! (`route.rs` is owned by another change): `help --json` does not list these commands.
//!
//! A device-side action never runs twice: stock is not tried after a native attempt (`--via
//! native` never hands over), and a stock recipe stops at its first failure without retrying.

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
const DEFAULT_STOCK: &str = "default is the stock recipe until a USB measurement exists; --via native runs it in one shell call";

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
    if word != "info" && word != "settings" {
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
fn usage(split: &Split, msg: &str) -> ExitCode {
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
struct Failed {
    kind: Kind,
    message: String,
}

struct Done {
    sections: Vec<Section>,
    via: &'static str,
    transport_id: Option<u64>,
}

impl Run<'_> {
    fn go(&self) -> ExitCode {
        let (res, reason) = match self.split.via {
            Via::Native => (self.native(), None),
            Via::Stock => (self.stock(), None),
            _ => (self.stock(), Some(DEFAULT_STOCK)),
        };
        match res {
            Ok(d) => {
                crate::via::note(d.via);
                self.render(&d, reason)
            }
            Err(f) => {
                crate::via::note(match self.split.via {
                    Via::Native => "native",
                    _ => "stock-adb",
                });
                self.fail(&f, reason)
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
            });
        }
        if !r.exit_seen {
            return Err(Failed {
                kind: Kind::Protocol,
                message: "the shell stream ended without an exit status (device gone or connection reset)"
                    .into(),
            });
        }
        let names: Vec<&str> = self.cmds.iter().map(|c| c.0.as_str()).collect();
        let sections = helper::parse_sections(&sentinel, &out.buf, &names).map_err(|m| Failed {
            kind: Kind::Protocol,
            message: m,
        })?;
        Ok(Done {
            sections,
            via: "native",
            transport_id: r.transport_id,
        })
    }

    fn native_failure(&self, e: &Error) -> Failed {
        let mut message = String::from_utf8_lossy(&e.message_bytes()).into_owned();
        let kind = if e.is_timeout() {
            if let Some(b) = self.budget {
                message = b.message();
            }
            Kind::Timeout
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
        Failed { kind, message }
    }

    /// One stock `adb shell -n '<command>'` per command, in order, each at most once.
    #[cfg(any(unix, windows))]
    fn stock(&self) -> Result<Done, Failed> {
        let prefix: Vec<OsString> = self.split.args[..self.split.command.unwrap_or(0)].to_vec();
        let mut sections = Vec::with_capacity(self.cmds.len());
        for (name, cmd) in self.cmds {
            let mut args = prefix.clone();
            args.extend(["shell".into(), "-n".into(), cmd.into()]);
            let c = crate::passthrough::run_captured(&args, CAP, self.budget.map(|b| b.end()))
                .map_err(|m| Failed {
                    kind: Kind::StockAdb,
                    message: m,
                })?;
            if c.timed_out {
                return Err(Failed {
                    kind: Kind::Timeout,
                    message: self.budget.map_or_else(String::new, |b| b.message()),
                });
            }
            if let Some(sig) = c.signal {
                return Err(Failed {
                    kind: Kind::Interrupted,
                    message: format!("interrupted by signal {sig}"),
                });
            }
            if c.over_cap {
                return Err(Failed {
                    kind: Kind::OutputLimit,
                    message: "stock printed more than the helper's output cap".into(),
                });
            }
            if c.code != 0
                && let Some((kind, message)) = json::classify_stock_stderr(&c.stderr)
            {
                return Err(Failed { kind, message });
            }
            sections.push(Section {
                name: name.clone(),
                stdout: c.stdout,
                code: c.code,
            });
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

    fn fail(&self, f: &Failed, reason: Option<&str>) -> ExitCode {
        if self.split.json {
            let via = match (self.split.via, f.kind) {
                (_, Kind::Usage) => None,
                (Via::Native, _) => Some("native"),
                _ => Some("stock-adb"),
            };
            let mut s = self.head(false, via, reason, None);
            s.push_str(&format!(
                ",\"error\":{{\"kind\":{},\"message\":{}}}",
                json::string(f.kind.name()),
                json::string(&f.message)
            ));
            return self.tail(s, f.kind.exit());
        }
        let _ = writeln!(std::io::stderr(), "adb2: {}", f.message);
        match f.kind {
            Kind::Usage => ExitCode::from(2),
            Kind::Timeout => ExitCode::from(EXIT_TIMEOUT),
            Kind::Interrupted => ExitCode::from(130),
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
                if self.split.json {
                    let mut s = self.head(true, Some(d.via), reason, d.transport_id);
                    let obj: Vec<String> = keys
                        .iter()
                        .zip(&vals)
                        .map(|(k, v)| format!("{}:{}", json::string(k), opt_str(v.as_deref())))
                        .collect();
                    s.push_str(&format!(",\"values\":{{{}}}", obj.join(",")));
                    return self.tail(s, 0);
                }
                let text: String = vals
                    .iter()
                    .map(|v| format!("{}\n", v.as_deref().unwrap_or("null")))
                    .collect();
                let _ = std::io::stdout().write_all(text.as_bytes());
                ExitCode::SUCCESS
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

/// A marker no device output can predict: pid and clock, so a setting whose value imitates a marker
/// cannot forge a section. `ADB2_TEST_SENTINEL` pins it for tests (the service string is compared
/// byte for byte by the scripted fake server).
fn sentinel() -> String {
    if let Ok(s) = std::env::var("ADB2_TEST_SENTINEL") {
        return s;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("@@adb2-{}-{nanos}@@", std::process::id())
}

/// A buffer that refuses bytes past [`CAP`] (`stop_on_write_error` then ends the stream).
#[derive(Default)]
struct LimitedBuf {
    buf: Vec<u8>,
    over: bool,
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
