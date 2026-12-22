//! JSON mode (ADR-0003): run one invocation and print one envelope. Native ops go through the
//! same `adb2_core::ops` registry as plain mode; whatever adb2 does not serve natively runs stock
//! with captured output and is labelled `via: "stock-adb"`. See `docs/agents/cli-contract.md`.

use crate::budget::{Budget, Idle};
use crate::json::{self, Kind};
use crate::opts::{self, NativeDevices, NativeExec, NativeShell, Plan, Split};
use crate::refuse::refusal;
use crate::via;
use adb2_core::ops::{
    Devices, DevicesRequest, ExecOut, ExecOutRequest, Io, Op, Shell, ShellRequest,
};
use adb2_core::transport::{Error, Server};
use adb2_proto::smart::{Selector, parse_devices};
use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;
use std::time::Instant;

/// Process exit code when the command ran but exited non-zero (device or stock): PLAN §4 "20".
const EXIT_COMMAND_FAILED: u8 = 20;

type Fields = Vec<(&'static str, String)>;

/// What `--via` and the route table decided for this run.
#[derive(Clone, Default)]
pub struct Mode {
    /// `agent getprop` run as its stock recipe: the envelope is still `agent getprop`'s.
    pub getprop: Option<crate::serve::Recipe>,
    /// Run the stock recipe, not the native path.
    pub force_stock: bool,
    /// `fallback_reason` of the envelope when stock served a command whose default is not stock.
    pub reason: Option<std::borrow::Cow<'static, str>>,
    /// `--via native`: no hand-over to stock, a failed native attempt is an error.
    pub strict_native: bool,
    /// When the process started: `duration_ms` counts the resident attempt that ran before this.
    pub started: Option<Instant>,
}

struct Out {
    op: String,
    via: Option<&'static str>,
    fallback_reason: Option<std::borrow::Cow<'static, str>>,
    serial: Option<String>,
    /// From `-t`, or the id the server reported.
    transport_id: Option<u64>,
    started: Instant,
}

impl Out {
    /// Print the envelope and return the process exit code.
    fn emit(&self, ok: bool, mut fields: Fields, status: u8) -> ExitCode {
        let mut s = format!(
            "{{\"schema\":1,\"op\":{},\"ok\":{ok}",
            json::string(&self.op)
        );
        if let Some(via) = self.via {
            s.push_str(&format!(",\"via\":{}", json::string(via)));
        }
        if let Some(why) = &self.fallback_reason {
            s.push_str(&format!(",\"fallback_reason\":{}", json::string(why)));
        }
        if let Some(serial) = &self.serial {
            s.push_str(&format!(",\"serial\":{}", json::string(serial)));
        }
        if let Some(id) = self.transport_id {
            s.push_str(&format!(",\"transport_id\":{id}"));
        }
        fields.push(("status", status.to_string()));
        fields.push((
            "duration_ms",
            self.started.elapsed().as_millis().to_string(),
        ));
        for (k, v) in fields {
            s.push_str(&format!(",\"{k}\":{v}"));
        }
        s.push_str("}\n");
        let _ = std::io::stdout().write_all(s.as_bytes());
        ExitCode::from(status)
    }

    fn error(&self, kind: Kind, message: &str) -> ExitCode {
        self.error_with(kind, message, kind.exit(), Vec::new())
    }

    /// An error envelope with extra fields (partial output, `truncated`) and an explicit status.
    fn error_with(&self, kind: Kind, message: &str, status: u8, mut fields: Fields) -> ExitCode {
        let e = format!(
            "{{\"kind\":{},\"message\":{}}}",
            json::string(kind.name()),
            json::string(message)
        );
        fields.push(("error", e));
        self.emit(false, fields, status)
    }

    /// A command ran to completion with `code`.
    fn ran(&self, code: i32, mut fields: Fields) -> ExitCode {
        fields.insert(0, ("exit_code", code.to_string()));
        let status = if code == 0 { 0 } else { EXIT_COMMAND_FAILED };
        self.emit(code == 0, fields, status)
    }
}

/// Default cap on captured output, counted as the size it would have in the envelope (a control
/// byte may take 6, binary 4/3): past it adb2 stops capturing, ends the run and reports
/// `output_limit` (status 2). `ADB2_MAX_OUTPUT_BYTES` overrides it.
const DEFAULT_MAX_OUTPUT: usize = 32 * 1024 * 1024;

fn max_output() -> usize {
    std::env::var("ADB2_MAX_OUTPUT_BYTES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_MAX_OUTPUT)
}

/// A buffer whose total, shared with its sibling, may not pass the cap: the first write that would
/// is refused, which stops the op (`stop_on_write_error`).
struct Capped {
    buf: Vec<u8>,
    left: std::rc::Rc<std::cell::Cell<usize>>,
    hit: std::rc::Rc<std::cell::Cell<bool>>,
}

impl Capped {
    fn pair(cap: usize) -> (Capped, Capped, std::rc::Rc<std::cell::Cell<bool>>) {
        let left = std::rc::Rc::new(std::cell::Cell::new(cap.saturating_mul(3)));
        let hit = std::rc::Rc::new(std::cell::Cell::new(false));
        let mk = || Capped {
            buf: Vec::new(),
            left: left.clone(),
            hit: hit.clone(),
        };
        (mk(), mk(), hit.clone())
    }
}

impl Write for Capped {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let w = json::weigh(b);
        if w > self.left.get() {
            self.hit.set(true);
            return Err(std::io::Error::other("output cap reached"));
        }
        self.left.set(self.left.get() - w);
        self.buf.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn output_limit(out: &Out, cap: usize, extra: Fields) -> ExitCode {
    out.error_with(
        Kind::OutputLimit,
        &format!(
            "output went past {cap} bytes and was not kept; run the command without --json \
             (stdout to a file) for large output"
        ),
        Kind::OutputLimit.exit(),
        [("truncated", "true".into())]
            .into_iter()
            .chain(extra)
            .collect(),
    )
}

/// `name` with the text, or `name_b64` with the base64 when the bytes are not valid UTF-8.
fn text(name: &'static str, bytes: &[u8]) -> (&'static str, String) {
    match std::str::from_utf8(bytes) {
        Ok(s) => (name, json::string(s)),
        Err(_) => (
            match name {
                "stdout" => "stdout_b64",
                "stderr" => "stderr_b64",
                _ => unreachable!("only the output streams are binary"),
            },
            json::string(&json::b64(bytes)),
        ),
    }
}

pub fn run(sp: &Split, budget: Option<Budget>, mode: Mode) -> ExitCode {
    let started = mode.started.unwrap_or_else(Instant::now);
    let word = sp
        .command
        .and_then(|i| sp.args.get(i))
        .map(|w| w.to_string_lossy().into_owned());
    let rest: Vec<String> = sp.command.map_or(Vec::new(), |i| {
        sp.args[i + 1..]
            .iter()
            .map(|a| crate::refuse::byte_exact(a))
            .collect()
    });
    if let Some(e) = &sp.timeout_error {
        let out = Out {
            op: word.clone().unwrap_or_default(),
            via: None,
            fallback_reason: None,
            serial: None,
            transport_id: None,
            started,
        };
        return out.error(Kind::Usage, e);
    }
    // (the word the refusal names, what it is)
    let refused: Option<(String, &str)> = if sp.server_mode {
        Some(("server".to_owned(), "a server process"))
    } else {
        // a bare `wait-for-*` ends on its own once the device arrives, so with a time limit it
        // runs as a captured stock command and an expired limit is the typed timeout. Stock runs
        // the rest of the line as a second command (`client/commandline.cpp:1730-1746`,
        // android-17.0.0_r2), so a chained `logcat` or `shell` is judged as that command.
        let (judged, tail): (Option<&str>, &[String]) = match (word.as_deref(), rest.split_first())
        {
            (Some(w), Some((next, tail))) if w.starts_with("wait-for-") && budget.is_some() => {
                (Some(next.as_str()), tail)
            }
            (Some(w), None) if w.starts_with("wait-for-") && budget.is_some() => (None, &[]),
            (w, _) => (w, &rest[..]),
        };
        // a second `wait-for-*` word is stock's "unknown command" once the device is there, so
        // with a limit the line ends and is bounded
        judged
            .filter(|w| !(w.starts_with("wait-for-") && budget.is_some()))
            .and_then(|w| refusal(w, tail).map(|what| (w.to_owned(), what)))
    };
    if let Some((w, what)) = refused {
        let out = Out {
            op: word.clone().unwrap_or_default(),
            via: None,
            fallback_reason: None,
            serial: None,
            transport_id: None,
            started,
        };
        return out.error(Kind::Usage, &refusal_text(&w, what));
    }
    let env = |k: &str| std::env::var_os(k);
    let strict = mode.strict_native;
    let mut mode = mode;
    // a native attempt on a stream that had a limit: if it hands over, stock runs without it
    let mut limit_applied = false;
    let native = if mode.force_stock {
        None
    } else {
        match opts::plan(&sp.args, &env) {
            Plan::Shell(n) => {
                limit_applied = sp.idle().limit.is_some();
                shell(n, started, budget, sp.idle(), strict)
            }
            Plan::ExecOut(n) => {
                limit_applied = sp.idle().limit.is_some();
                exec_out(n, started, budget, sp.idle(), strict)
            }
            Plan::Devices(n) => devices(n, started, budget, strict),
            Plan::Decline(why) if strict => {
                return usage(
                    sp,
                    &format!(
                        "--via native: these arguments have no native path ({why}); `adb2 help --json` lists the routes"
                    ),
                );
            }
            Plan::Decline(_) => None,
        }
    };
    if native.is_some() {
        via::note("native");
    } else if limit_applied && mode.reason.is_none() {
        mode.reason = Some(Idle::DEFAULT_DROPPED.into());
    }
    native.unwrap_or_else(|| {
        via::note("stock-adb");
        passthrough(
            &sp.args,
            word.clone().unwrap_or_default(),
            // a host-only op selects no device, so a requested serial is not echoed (#144)
            sp.serial
                .clone()
                .filter(|_| !is_host_only(word.as_deref(), &rest)),
            sp.transport_id,
            started,
            budget,
            mode,
        )
    })
}

/// A usage error of adb2's own as an envelope (status 2): nothing ran, no `via`.
pub fn usage(sp: &Split, msg: &str) -> ExitCode {
    let op = sp
        .command
        .and_then(|i| sp.args.get(i))
        .map_or_else(String::new, |w| w.to_string_lossy().into_owned());
    usage_op(sp, &op, msg)
}

/// [`usage`] naming a subcommand (`ui dump`) instead of the command word.
pub fn usage_op(_sp: &Split, op: &str, msg: &str) -> ExitCode {
    let op = op.to_owned();
    Out {
        op,
        via: None,
        fallback_reason: None,
        serial: None,
        transport_id: None,
        started: Instant::now(),
    }
    .error(Kind::Usage, msg)
}

fn refusal_text(word: &str, what: &str) -> String {
    if word.starts_with("wait-for-") {
        // the one refusal a limit lifts
        return format!(
            "'{word}' has no time limit; --json refuses it without one: add --timeout MS (an \
             expired limit is a typed timeout, status 30), or run it without --json \
             (docs/agents/cli-contract.md)"
        );
    }
    // a limit does not lift these (#48): the text must not suggest one
    format!(
        "'{word}' is {what}; --json refuses it, with or without --timeout: run it without \
         --json, or use a bounded form (docs/agents/cli-contract.md)"
    )
}

/// Stock commands that never select a transport (`client/commandline.cpp` at android-17.0.0_r2:
/// no command :1724-1727, `devices` :1750, `connect` :1776, `disconnect` :1781, `pair` :1789,
/// `kill-server` :1836, `mdns` :1960, `start-server` :2123, `keygen` :2134, `pubkey` :2139, `help`
/// / `--help` / `/?` :2188, `version` / `--version` :2191, `host-features` :2204, `reconnect
/// offline` :2215, `forward --list` :1917 (only those forms; bare `reconnect` and `reconnect device` select a device),
/// `inc-server` :2221, `server-status` :2253). Their envelope has no `serial` even when `-s` /
/// `ANDROID_SERIAL` is set (#144).
fn is_host_only(word: Option<&str>, rest: &[String]) -> bool {
    match word {
        None => true,
        Some("reconnect") => rest == ["offline"],
        // `host:list-forward` (:1917-1919) is a host service without a transport switch
        // (adb_client.cpp:171); the other forward forms and `reverse --list` select a device
        Some("forward") => rest == ["--list"],
        Some(w) => matches!(
            w,
            "version"
                | "--version"
                | "help"
                | "--help"
                | "/?"
                | "devices"
                | "start-server"
                | "kill-server"
                | "connect"
                | "disconnect"
                | "pair"
                | "mdns"
                | "keygen"
                | "pubkey"
                | "host-features"
                | "server-status"
                | "inc-server"
        ),
    }
}

fn id_of(sel: &Selector) -> Option<u64> {
    match sel {
        Selector::TransportId(id) => Some(*id),
        _ => None,
    }
}

fn serial_of(sel: &Selector) -> Option<String> {
    match sel {
        Selector::Serial(s) => Some(s.clone()),
        _ => None,
    }
}

/// A native failure as an envelope; `None` means stock may serve the command instead (nothing has
/// run on the device and stock can do something about it, like starting a server).
fn native_error(out: &Out, e: &Error, budget: Option<Budget>, strict: bool) -> Option<ExitCode> {
    native_error_with(out, e, budget, Vec::new()).or_else(|| {
        // `--via native`: the failure is ours to report, stock does not get the command
        strict.then(|| {
            out.error(
                Kind::Server,
                &format!(
                    "--via native: the native path failed before anything ran: {}; not handed to stock",
                    String::from_utf8_lossy(&e.message_bytes())
                ),
            )
        })
    })
}

/// [`native_error`], with `partial` (what a stream produced before it failed) in the envelope of
/// a timeout.
fn native_error_with(
    out: &Out,
    e: &Error,
    budget: Option<Budget>,
    partial: Fields,
) -> Option<ExitCode> {
    let mut msg = String::from_utf8_lossy(&e.message_bytes()).into_owned();
    let mut partial = partial;
    let kind = if e.is_timeout() {
        if let Some(i) = e.idle_timeout() {
            // the stream's no-progress timer, not the whole-run budget
            msg = Idle::message(i.idle_ms);
            partial.push(("phase", json::string("stream")));
            partial.push(("idle_ms", i.idle_ms.to_string()));
            partial.push(("bytes_received", i.bytes_received.to_string()));
        } else if let Some(b) = budget.filter(|b| e.command_may_have_started() || b.expired()) {
            msg = b.message();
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
            _ => return None,
        }
    };
    Some(if kind == Kind::Timeout && !partial.is_empty() {
        out.error_with(kind, &msg, kind.exit(), partial)
    } else {
        out.error(kind, &msg)
    })
}

fn shell(
    n: NativeShell,
    started: Instant,
    budget: Option<Budget>,
    idle: Idle,
    strict: bool,
) -> Option<ExitCode> {
    let mut out = Out {
        op: Shell::NAME.into(),
        via: Some("native"),
        fallback_reason: None,
        serial: serial_of(&n.selector),
        transport_id: id_of(&n.selector),
        started,
    };
    let req = ShellRequest {
        selector: n.selector,
        term: std::env::var("TERM").ok(),
        command: n.command,
        stop_on_write_error: n.stop_on_write_error,
    };
    let cap = max_output();
    let (mut stdout, mut stderr, hit) = Capped::pair(cap);
    let io = Io {
        stdin: Some(Box::new(std::io::stdin())),
        out: &mut stdout,
        err: &mut stderr,
    };
    // JSON mode stops at the cap, whatever `--exit-on-write-error` says
    let req = ShellRequest {
        stop_on_write_error: true,
        ..req
    };
    let server = idle.apply(match budget {
        Some(b) => Server::new(n.server).with_deadline(b.deadline()),
        None => Server::new(n.server),
    });
    match Shell::run(&server, &req, io) {
        Ok(_) if hit.get() => Some(output_limit(&out, cap, Vec::new())),
        Ok(r) => {
            let mut f: Fields = Vec::new();
            out.transport_id = r.transport_id.or(out.transport_id);
            f.push(text("stdout", &stdout.buf));
            f.push(text("stderr", &stderr.buf));
            if !r.exit_seen {
                // the stream was cut: stock's 255 is not a command status, report what we have
                return Some(out.error_with(
                    Kind::Protocol,
                    "the shell stream ended without an exit status (device gone or connection reset)",
                    Kind::Protocol.exit(),
                    f,
                ));
            }
            Some(out.ran(r.exit_code, f))
        }
        Err(e) if e.is_timeout() && e.command_may_have_started() && !hit.get() => {
            let f = vec![
                text("stdout", &stdout.buf),
                text("stderr", &stderr.buf),
                ("truncated", "true".into()),
            ];
            native_error_with(&out, &e, budget, f)
        }
        Err(e) => native_error(&out, &e, budget, strict).or_else(|| refuse_decline(&out, &e, idle)),
    }
}

fn exec_out(
    n: NativeExec,
    started: Instant,
    budget: Option<Budget>,
    idle: Idle,
    strict: bool,
) -> Option<ExitCode> {
    let out = Out {
        op: ExecOut::NAME.into(),
        via: Some("native"),
        fallback_reason: None,
        serial: serial_of(&n.selector),
        transport_id: id_of(&n.selector),
        started,
    };
    let req = ExecOutRequest {
        selector: n.selector,
        service: n.service,
        stop_on_write_error: false,
    };
    let cap = max_output();
    let (mut stdout, mut stderr, hit) = Capped::pair(cap);
    let io = Io {
        stdin: None,
        out: &mut stdout,
        err: &mut stderr,
    };
    let req = ExecOutRequest {
        stop_on_write_error: true,
        ..req
    };
    let server = idle.apply(match budget {
        Some(b) => Server::new(n.server).with_deadline(b.deadline()),
        None => Server::new(n.server),
    });
    match ExecOut::run(&server, &req, io) {
        Ok(_) if hit.get() => Some(output_limit(&out, cap, Vec::new())),
        Ok(r) => match r.read_error {
            None => Some(out.emit(true, vec![text("stdout", &stdout.buf)], 0)),
            Some(e) => Some(out.error_with(
                Kind::Protocol,
                &format!("the exec stream was cut: {e}"),
                Kind::Protocol.exit(),
                vec![text("stdout", &stdout.buf), ("truncated", "true".into())],
            )),
        },
        Err(e) if e.is_timeout() && e.command_may_have_started() && !hit.get() => {
            let f = vec![text("stdout", &stdout.buf), ("truncated", "true".into())];
            native_error_with(&out, &e, budget, f)
        }
        Err(e) => native_error(&out, &e, budget, strict).or_else(|| refuse_decline(&out, &e, idle)),
    }
}

/// An explicit `--idle-timeout` and the native path declined before the stream opened: a usage
/// error instead of an unbounded run through stock.
fn refuse_decline(out: &Out, e: &Error, idle: Idle) -> Option<ExitCode> {
    idle.explicit.then(|| {
        let why = String::from_utf8_lossy(&e.message_bytes()).into_owned();
        // nothing ran: shaped like every other refusal, no `via` and no `serial`
        Out {
            op: out.op.clone(),
            via: None,
            fallback_reason: None,
            serial: None,
            transport_id: None,
            started: out.started,
        }
        .error(Kind::Usage, &Idle::declined(&why))
    })
}

fn devices(
    n: NativeDevices,
    started: Instant,
    budget: Option<Budget>,
    strict: bool,
) -> Option<ExitCode> {
    let out = Out {
        op: Devices::NAME.into(),
        via: Some("native"),
        fallback_reason: None,
        serial: None,
        transport_id: None,
        started,
    };
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let io = Io {
        stdin: None,
        out: &mut o,
        err: &mut e,
    };
    let server = match budget {
        Some(b) => Server::new(n.server).with_deadline(b.deadline()),
        None => Server::new(n.server),
    };
    // JSON mode always asks for the long form (`host:devices-l`, `adb.cpp:1402-1412`): same single
    // round trip, and `info` then carries model/product/device/transport_id (#99). `raw` is the
    // long-form reply whether or not the user passed `-l`.
    match Devices::run(&server, &DevicesRequest { long: true }, io) {
        Ok(r) => {
            let raw = match text("stdout", &r.raw) {
                ("stdout", v) => ("raw", v),
                (_, v) => ("raw_b64", v),
            };
            Some(out.emit(true, vec![("devices", device_list(&r.raw)), raw], 0))
        }
        Err(e) => native_error(&out, &e, budget, strict),
    }
}

/// `host:devices[-l]` text to a JSON array, parsed by `adb2_proto::smart::parse_devices` (the state
/// is found as a closed-set word after the 22-byte serial padding, so serials, values and a
/// state with spaces such as kCsNoPerm survive). `info` holds only what the line
/// carries: `usb` (the device path), `product`, `model`, `device` as strings, `transport_id` as a
/// number.
fn device_list(raw: &[u8]) -> String {
    let items: Vec<String> = parse_devices(&String::from_utf8_lossy(raw))
        .iter()
        .map(|d| {
            let mut info: Vec<String> = Vec::new();
            let mut add = |k: &str, v: &Option<String>| {
                if let Some(v) = v {
                    info.push(format!("{}:{}", json::string(k), json::string(v)));
                }
            };
            add("usb", &d.devpath);
            add("product", &d.product);
            add("model", &d.model);
            add("device", &d.device);
            if let Some(id) = d.transport_id {
                info.push(format!("\"transport_id\":{id}"));
            }
            format!(
                "{{\"serial\":{},\"state\":{},\"info\":{{{}}}}}",
                json::string(&d.serial),
                json::string(&d.state),
                info.join(",")
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

#[cfg(any(unix, windows))]
fn passthrough(
    args: &[OsString],
    op: String,
    serial: Option<String>,
    transport_id: Option<u64>,
    started: Instant,
    budget: Option<Budget>,
    mode: Mode,
) -> ExitCode {
    let (op, serial, transport_id) = match &mode.getprop {
        Some(rc) => (
            "agent getprop".to_string(),
            serial_of(&rc.selector),
            id_of(&rc.selector),
        ),
        None => (op, serial, transport_id),
    };
    let out = Out {
        op,
        via: Some("stock-adb"),
        fallback_reason: mode.reason.clone(),
        serial,
        transport_id,
        started,
    };
    let cap = max_output();
    let res = crate::passthrough::run_captured(args, cap, budget.map(|b| b.end()));
    // `version` (and `--version`) always say which adb2 answered and which stock adb ran
    let adb2: Fields = if matches!(out.op.as_str(), "version" | "--version") {
        let stock = match &res {
            Ok(c) => Ok((c.stock.as_path(), c.via)),
            Err(msg) => Err(msg.as_str()),
        };
        vec![("adb2", crate::selfversion::envelope_object(stock))]
    } else {
        Vec::new()
    };
    match res {
        Ok(c) if c.over_cap => output_limit(&out, cap, adb2),
        Ok(c) if c.timed_out => {
            let msg = budget.map_or_else(String::new, |b| b.message());
            out.error_with(
                Kind::Timeout,
                &format!("{msg}; stock adb was stopped"),
                Kind::Timeout.exit(),
                vec![
                    text("stdout", &c.stdout),
                    text("stderr", &c.stderr),
                    ("truncated", "true".into()),
                ]
                .into_iter()
                .chain(adb2)
                .collect(),
            )
        }
        Ok(c) => {
            let mut fields = vec![text("stdout", &c.stdout), text("stderr", &c.stderr)];
            fields.extend(adb2.clone());
            // stock did finish, so this alone changes neither `ok` nor `status`
            if c.cut {
                fields.push(("truncated", "true".into()));
            }
            if let Some(n) = c.signal {
                let status = (128 + n) as u8;
                let mut f = fields;
                f.insert(0, ("exit_code", c.code.to_string()));
                return out.error_with(
                    Kind::Interrupted,
                    &format!("adb2 received signal {n}; it was forwarded to stock adb"),
                    status,
                    f,
                );
            }
            // same failure, same code: a device-selection error line of stock's gets the typed
            // status a native run would have reported; exit_code stays stock's
            // (not for commands whose stderr is the device's)
            if c.code != 0 {
                let device_op = ["shell", "exec-out", "exec-in"].contains(&out.op.as_str());
                let hit = if device_op {
                    match selection_failure(args, &out.op, c.code, &c.stdout, &c.stderr, budget) {
                        Selection::Failed(k, m) => Some((k, m)),
                        Selection::TimedOut => {
                            let msg = budget.map_or_else(String::new, |b| b.message());
                            let mut f = fields;
                            f.insert(0, ("exit_code", c.code.to_string()));
                            return out.error_with(
                                Kind::Timeout,
                                &format!(
                                    "{msg}; the device selection stock reported was being checked"
                                ),
                                Kind::Timeout.exit(),
                                f,
                            );
                        }
                        Selection::Other => None,
                    }
                } else {
                    json::classify_stock_stderr(&c.stderr)
                };
                if let Some((kind, msg)) = hit {
                    let mut f = fields;
                    f.insert(0, ("exit_code", c.code.to_string()));
                    return out.error_with(kind, &msg, kind.exit(), f);
                }
            }
            if let (Some(rc), 0) = (&mode.getprop, c.code) {
                let sentinel = rc.sentinel.as_deref().unwrap_or_default();
                return match parse_recipe_output(&c.stdout, rc.names.len(), sentinel) {
                    Some((vals, raw)) => {
                        // `emit` writes `fallback_reason` from `out`: adding it here made it twice (#93)
                        let mut f = getprop_fields(&rc.names, &vals, &raw);
                        if c.cut {
                            f.push(("truncated", "true".into()));
                        }
                        out.emit(true, f, 0)
                    }
                    // a value without its sentinel line: the limit cut it
                    None if c.cut => out.error_with(
                        Kind::Timeout,
                        &budget.map_or_else(String::new, |b| b.message()),
                        Kind::Timeout.exit(),
                        fields,
                    ),
                    None => out.error_with(
                        Kind::Protocol,
                        "the stock recipe's output did not have one value per property name",
                        Kind::Protocol.exit(),
                        fields,
                    ),
                };
            }
            out.ran(c.code, fields)
        }
        Err(msg) => out.error_with(Kind::StockAdb, &msg, Kind::StockAdb.exit(), adb2),
    }
}

/// What the selection check of a stock-served device command found.
enum Selection {
    /// Stock's line is its own: the server fails the selector the same way.
    Failed(Kind, String),
    /// `--timeout` ran out during the check.
    TimedOut,
    /// Not stock's failure, or not provably so: the run stays a plain command failure (status 20).
    Other,
}

/// Cap on the selection check when no `--timeout` is given.
const SELECTION_PROBE_CAP: std::time::Duration = std::time::Duration::from_secs(5);

/// The device-selection failure of a `shell` / `exec-out` / `exec-in` that stock served (#91), so
/// that it reports what a native run against the running server does, cold or warm.
///
/// The device's stderr is the command's own and may print any text, so the line alone is never
/// trusted. All of these must hold:
/// - stock's exit code is its own failure code: 1 for `shell` (`exit(EXIT_FAILURE)`,
///   `adb_client.cpp:460`, `commandline.cpp:652`), 255 for exec-in/exec-out (`return -1`,
///   `commandline.cpp:1824-1828`; connected, they return 0, `:1835`). A shell that ran and lost its
///   device exits 255 (`commandline.cpp:299`) and is never reclassified;
/// - stdout is empty, and stderr is, after stock's autostart banner if the server was down
///   (`adb_client.cpp:260,277`), whole lines with no blank one: exactly one stock error line (or
///   the 4-line unauthorized block): `adb: <msg>` for `shell`, from `adb_get_feature_set_or_die`
///   (`commandline.cpp:709` -> `:1464-1471`; the FAIL arrives at `adb_status`, `adb_client.cpp:187`,
///   on the `features` query at `:436`; `error_exit` prints at `:449`), or `error: <msg>` for exec;
/// - the server, asked a read-only host query for the same selector (`host[-serial:S]:features`,
///   answered by `acquire_one_transport`, `adb.cpp:1434-1443`, nothing sent to a device), fails
///   with the same kind.
///
/// Nothing ran on any device: stock fails on that selection before it sends the service
/// (`adb_client.cpp:182`). No device command is re-run (ADR-0004 point 2). Remaining limit: a
/// command that prints a selection-shaped line and exits 1 (shell) / 255 (exec) cleanly is
/// misreported if (a) its device vanishes between stock exiting and the probe (about 3.5 ms
/// measured), or (b) for multiple-devices, a second device attaches during the command. The
/// version-mismatch banner and the Windows `adb.exe:` prefix are not recognised and leave status
/// 20; `\r\n` is (the classifier reads lines).
fn selection_failure(
    args: &[OsString],
    op: &str,
    code: i32,
    stdout: &[u8],
    stderr: &[u8],
    budget: Option<Budget>,
) -> Selection {
    const SPAWN: &[u8] = b"* daemon not running; starting now at ";
    const STARTED: &[u8] = b"* daemon started successfully\n";
    // stock's own failure exits 1 for `shell` (`exit(EXIT_FAILURE)`, adb_client.cpp:460) and 255 for
    // exec-in/exec-out (`return -1`); a shell that ran and lost its device exits 255
    // (commandline.cpp:299), so that is the device's, whatever it printed
    let stock_code = if op == "shell" { 1 } else { 255 };
    if code != stock_code || !stdout.is_empty() {
        return Selection::Other;
    }
    let rest = if stderr.starts_with(SPAWN) {
        let Some(nl) = stderr.iter().position(|&b| b == b'\n') else {
            return Selection::Other;
        };
        match stderr[nl + 1..].strip_prefix(STARTED) {
            Some(r) => r,
            None => return Selection::Other,
        }
    } else {
        stderr
    };
    let Some((kind, msg)) = json::classify_stock_stderr(rest) else {
        return Selection::Other;
    };
    // whole lines only: it ends in a newline and has one line (4 for unauthorized), which also
    // rules out blank lines
    let pieces: Vec<&[u8]> = rest.split(|&b| b == b'\n').collect();
    let Some((last, lines)) = pieces.split_last() else {
        return Selection::Other;
    };
    if !last.is_empty() || lines.len() != if kind == Kind::Unauthorized { 4 } else { 1 } {
        return Selection::Other;
    }
    let Some(argv) = args
        .iter()
        .map(|a| a.to_str())
        .collect::<Option<Vec<&str>>>()
    else {
        return Selection::Other;
    };
    let Ok(g) = opts::parse_globals(&argv, &|k| std::env::var_os(k)) else {
        return Selection::Other;
    };
    let Ok(addr) = g.server else {
        return Selection::Other;
    };
    let cap = Instant::now() + SELECTION_PROBE_CAP;
    let end = budget.map_or(cap, |b| b.end().min(cap));
    let server = Server::new(addr).with_deadline(adb2_core::transport::Deadline::at(end));
    match server.features(&g.selector) {
        Err(Error::Fail(m)) if json::classify_fail(&m) == kind => Selection::Failed(kind, msg),
        Err(e) if e.is_timeout() && budget.is_some_and(|b| b.expired()) => Selection::TimedOut,
        _ => Selection::Other,
    }
}

#[cfg(not(any(unix, windows)))]
fn passthrough(
    _args: &[OsString],
    op: String,
    serial: Option<String>,
    transport_id: Option<u64>,
    started: Instant,
    _budget: Option<Budget>,
    mode: Mode,
) -> ExitCode {
    let out = Out {
        op,
        via: Some("stock-adb"),
        fallback_reason: mode.reason.clone(),
        serial,
        transport_id,
        started,
    };
    out.error(
        Kind::StockAdb,
        "passthrough is not supported on this platform",
    )
}

/// `adb2 help --json`: the route table as an envelope (`help_schema` versions the `commands`
/// layout), built from the same rows dispatch uses.
pub fn help() -> ExitCode {
    Out {
        op: "help".into(),
        via: Some("native"),
        fallback_reason: None,
        serial: None,
        transport_id: None,
        started: Instant::now(),
    }
    .emit(
        true,
        crate::route::help_fields()
            .into_iter()
            .map(|(k, v)| (k, v.to_string()))
            .collect(),
        0,
    )
}

/// The `values` (and `values_b64`) fields of an `agent getprop` envelope, one shape for the agent
/// and for the stock recipe. A name given twice appears once.
fn getprop_fields(names: &[String], values: &[Option<String>], b64: &[Option<String>]) -> Fields {
    let mut vals: Vec<String> = Vec::new();
    let mut raw: Vec<String> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for (i, n) in names.iter().enumerate() {
        if seen.contains(&n.as_str()) {
            continue;
        }
        seen.push(n);
        match values.get(i).and_then(|v| v.as_deref()) {
            Some(v) => vals.push(format!("{}:{}", json::string(n), json::string(v))),
            None => {
                vals.push(format!("{}:null", json::string(n)));
                if let Some(Some(b)) = b64.get(i) {
                    raw.push(format!("{}:{}", json::string(n), json::string(b)));
                }
            }
        }
    }
    let mut f: Fields = vec![("values", format!("{{{}}}", vals.join(",")))];
    if !raw.is_empty() {
        f.push(("values_b64", format!("{{{}}}", raw.join(","))));
    }
    f
}

/// The recipe's output, one value then one sentinel line per name, as values (`None` where the
/// bytes are not UTF-8, with the base64 alongside). `None` when the output does not have the
/// expected shape.
#[allow(clippy::type_complexity)]
fn parse_recipe_output(
    out: &[u8],
    names: usize,
    sentinel: &str,
) -> Option<(Vec<Option<String>>, Vec<Option<String>>)> {
    let end = format!("{sentinel}\n").into_bytes();
    let (mut vals, mut raw) = (Vec::new(), Vec::new());
    let mut acc: Vec<u8> = Vec::new();
    for line in out.split_inclusive(|b| *b == b'\n') {
        if line == end.as_slice() {
            let v = acc.strip_suffix(b"\n").unwrap_or(&acc);
            match std::str::from_utf8(v) {
                Ok(t) => {
                    vals.push(Some(t.to_owned()));
                    raw.push(None);
                }
                Err(_) => {
                    vals.push(None);
                    raw.push(Some(json::b64(v)));
                }
            }
            acc.clear();
        } else {
            acc.extend_from_slice(line);
        }
    }
    (vals.len() == names && acc.is_empty()).then_some((vals, raw))
}

/// `--json agent up|down|status`: `via` is `agent`; failures are typed like the other commands.
pub fn agent_ctl(
    op: &str,
    selector: &Selector,
    started: Instant,
    r: Result<Fields, (Kind, String)>,
) -> ExitCode {
    let out = Out {
        op: op.into(),
        via: Some("agent"),
        fallback_reason: None,
        serial: serial_of(selector),
        transport_id: id_of(selector),
        started,
    };
    match r {
        Ok(f) => out.emit(true, f, 0),
        Err((kind, message)) => out.error(kind, &message),
    }
}

/// `--json agent getprop`: the values as an object keyed by name (`values_b64` for any that is not
/// UTF-8), the route in `via` (`agent`, or `native` when shell v2 answered, with the reason in
/// `fallback_reason`), and failures as the typed statuses of the contract table.
pub fn agent_getprop(
    selector: &Selector,
    started: Instant,
    r: Result<crate::serve::GetpropOk, crate::serve::GetpropErr>,
) -> ExitCode {
    let mut out = Out {
        op: "agent getprop".into(),
        via: None,
        fallback_reason: None,
        serial: serial_of(selector),
        transport_id: id_of(selector),
        started,
    };
    match r {
        Err(e) => out.error(e.kind, &e.message),
        Ok(r) => {
            out.via = Some(if r.via == "agent" { "agent" } else { "native" });
            let mut f = getprop_fields(&r.names, &r.values, &r.b64);
            if let Some(why) = &r.fallback_reason {
                f.push(("fallback_reason", json::string(why)));
            }
            out.emit(true, f, 0)
        }
    }
}
