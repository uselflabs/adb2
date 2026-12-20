//! JSON mode (ADR-0003): run one invocation and print one envelope. Native ops go through the
//! same `adb2_core::ops` registry as plain mode; whatever adb2 does not serve natively runs stock
//! with captured output and is labelled `via: "stock-adb"`. See `docs/agents/cli-contract.md`.

use crate::json::{self, Kind};
use crate::opts::{self, NativeDevices, NativeExec, NativeShell, Plan, Split};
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

struct Out {
    op: String,
    via: Option<&'static str>,
    serial: Option<String>,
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
        if let Some(serial) = &self.serial {
            s.push_str(&format!(",\"serial\":{}", json::string(serial)));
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
        let e = format!(
            "{{\"kind\":{},\"message\":{}}}",
            json::string(kind.name()),
            json::string(message)
        );
        self.emit(false, vec![("error", e)], kind.exit())
    }

    /// A command ran to completion with `code`.
    fn ran(&self, code: i32, mut fields: Fields) -> ExitCode {
        fields.insert(0, ("exit_code", code.to_string()));
        let status = if code == 0 { 0 } else { EXIT_COMMAND_FAILED };
        self.emit(code == 0, fields, status)
    }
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

pub fn run(sp: &Split) -> ExitCode {
    let started = Instant::now();
    let word = sp
        .command
        .and_then(|i| sp.args.get(i))
        .map(|w| w.to_string_lossy().into_owned());
    let rest: &[OsString] = sp.command.map_or(&[], |i| &sp.args[i + 1..]);
    let refused = if sp.server_mode {
        Some(refusal_text("server"))
    } else {
        word.as_deref().and_then(|w| refusal(w, rest))
    };
    if let Some(why) = refused {
        let out = Out {
            op: word.clone().unwrap_or_default(),
            via: None,
            serial: None,
            started,
        };
        return out.error(Kind::Usage, &why);
    }
    let env = |k: &str| std::env::var_os(k);
    let native = match opts::plan(&sp.args, &env) {
        Plan::Shell(n) => shell(n, started),
        Plan::ExecOut(n) => exec_out(n, started),
        Plan::Devices(n) => devices(n, started),
        Plan::Decline(_) => None,
    };
    if native.is_some() {
        via::note("native");
    }
    native.unwrap_or_else(|| {
        via::note("stock-adb");
        passthrough(&sp.args, word.unwrap_or_default(), started)
    })
}

/// Commands that do not end on their own, or never return to the caller, have no place in a mode
/// whose contract is one envelope per call and no hang. A bounded form (`logcat -d`) is served.
fn refusal(word: &str, rest: &[OsString]) -> Option<String> {
    let has = |flags: &[&str]| rest.iter().any(|a| flags.iter().any(|f| a == f));
    let unbounded = match word {
        "shell" => rest.is_empty(),
        "logcat" => !has(&["-d", "-t", "-g", "-c", "-S", "-L", "-m"]),
        "track-devices" | "track-app" | "jdwp" => true,
        w => w.starts_with("wait-for-"),
    };
    unbounded.then(|| refusal_text(word))
}

fn refusal_text(word: &str) -> String {
    format!(
        "'{word}' does not end on its own, so --json mode refuses it; run it without --json, \
         or use a bounded form (docs/agents/cli-contract.md)"
    )
}

fn serial_of(sel: &Selector) -> Option<String> {
    match sel {
        Selector::Serial(s) => Some(s.clone()),
        _ => None,
    }
}

/// A native failure as an envelope; `None` means stock may serve the command instead (nothing has
/// run on the device and stock can do something about it, like starting a server).
fn native_error(out: &Out, e: &Error) -> Option<ExitCode> {
    let msg = String::from_utf8_lossy(&e.message_bytes()).into_owned();
    let kind = if e.is_timeout() {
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
    Some(out.error(kind, &msg))
}

fn shell(n: NativeShell, started: Instant) -> Option<ExitCode> {
    let out = Out {
        op: Shell::NAME.into(),
        via: Some("native"),
        serial: serial_of(&n.selector),
        started,
    };
    let req = ShellRequest {
        selector: n.selector,
        term: std::env::var("TERM").ok(),
        command: n.command,
        stop_on_write_error: n.stop_on_write_error,
    };
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let io = Io {
        stdin: Some(Box::new(std::io::stdin())),
        out: &mut stdout,
        err: &mut stderr,
    };
    match Shell::run(&Server::new(n.server), &req, io) {
        Ok(r) => {
            let mut f: Fields = Vec::new();
            if let Some(id) = r.transport_id {
                f.push(("transport_id", id.to_string()));
            }
            f.push(text("stdout", &stdout));
            f.push(text("stderr", &stderr));
            Some(out.ran(r.exit_code, f))
        }
        Err(e) => native_error(&out, &e),
    }
}

fn exec_out(n: NativeExec, started: Instant) -> Option<ExitCode> {
    let out = Out {
        op: ExecOut::NAME.into(),
        via: Some("native"),
        serial: serial_of(&n.selector),
        started,
    };
    let req = ExecOutRequest {
        selector: n.selector,
        service: n.service,
    };
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let io = Io {
        stdin: None,
        out: &mut stdout,
        err: &mut stderr,
    };
    match ExecOut::run(&Server::new(n.server), &req, io) {
        Ok(()) => Some(out.emit(true, vec![text("stdout", &stdout)], 0)),
        Err(e) => native_error(&out, &e),
    }
}

fn devices(n: NativeDevices, started: Instant) -> Option<ExitCode> {
    let out = Out {
        op: Devices::NAME.into(),
        via: Some("native"),
        serial: None,
        started,
    };
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let io = Io {
        stdin: None,
        out: &mut o,
        err: &mut e,
    };
    match Devices::run(&Server::new(n.server), &DevicesRequest { long: n.long }, io) {
        Ok(r) => {
            let raw = match text("stdout", &r.raw) {
                ("stdout", v) => ("raw", v),
                (_, v) => ("raw_b64", v),
            };
            Some(out.emit(true, vec![("devices", device_list(&r.raw)), raw], 0))
        }
        Err(e) => native_error(&out, &e),
    }
}

/// `host:devices[-l]` text to a JSON array, parsed by `adb2_proto::smart::parse_devices` (from the
/// right, so a state with spaces such as kCsNoPerm survives). `info` holds only what the line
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
fn passthrough(args: &[OsString], op: String, started: Instant) -> ExitCode {
    let out = Out {
        op,
        via: Some("stock-adb"),
        serial: None,
        started,
    };
    match crate::passthrough::run_captured(args) {
        Ok(c) => out.ran(
            c.code,
            vec![text("stdout", &c.stdout), text("stderr", &c.stderr)],
        ),
        Err(msg) => out.error(Kind::StockAdb, &msg),
    }
}

#[cfg(not(any(unix, windows)))]
fn passthrough(_args: &[OsString], op: String, started: Instant) -> ExitCode {
    let out = Out {
        op,
        via: Some("stock-adb"),
        serial: None,
        started,
    };
    out.error(
        Kind::StockAdb,
        "passthrough is not supported on this platform",
    )
}
