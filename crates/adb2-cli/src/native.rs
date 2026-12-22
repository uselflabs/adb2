//! Native commands. `try_run` returns `None` to decline, and the caller then runs stock adb with
//! the original argv.
//!
//! The decline boundary is the shell service request. Before it is written nothing can have run on
//! the device (server down, FAIL from `host:tport`, no `shell_v2`, a setup timeout), so stock may
//! take over and print its own message, unless `--idle-timeout` is explicit: stock has no idle
//! timer, so the call ends here (`end_natively`). From the request on adbd may already have forked the
//! command (it starts it before sending READY, adb.cpp:529-543), so a failure there is ours:
//! `error: <msg>` and exit 1, as stock's `RemoteShell` does (`commandline.cpp:649-651`).
//!
//! `exec-out` has the same boundary, but stock reports both sides alike (`error: <msg>`, exit 255),
//! so a FAIL from `host:tport:` is printed natively too. `devices` is a read-only query: only the
//! server's own FAIL is reported here, everything else may still go to stock.

use crate::budget::{Budget, EXIT_TIMEOUT, Idle};
use crate::opts::{self, NativeDevices, NativeExec, NativeShell, Plan};
use crate::via;
use adb2_core::ops::{
    Devices, DevicesRequest, ExecOut, ExecOutRequest, Io, Op, Shell, ShellRequest,
};
use adb2_core::transport::{Error, Server};
use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;

/// `strict` is `--via native`: nothing may be handed to stock, so a decline or a failed native
/// attempt ends here with a message instead of returning `None`.
pub fn try_run(
    args: &[OsString],
    budget: Option<Budget>,
    idle: Idle,
    strict: bool,
) -> Option<ExitCode> {
    match opts::plan(args, &|k| std::env::var_os(k)) {
        Plan::Shell(n) => shell(n, budget, idle, strict),
        Plan::ExecOut(n) => exec_out(n, budget, idle, strict),
        Plan::Devices(n) => devices(n, budget, strict),
        Plan::Decline(why) if strict => {
            let _ = writeln!(
                std::io::stderr(),
                "adb2: --via native: these arguments have no native path ({why}); `adb2 help <command> --json` gives its routes"
            );
            Some(ExitCode::from(2))
        }
        Plan::Decline(_) => None,
    }
}

/// `--via native` and the native attempt did not serve: say why and stop (exit 1), never stock.
fn strict_fail(e: &Error) -> ExitCode {
    let _ = writeln!(
        std::io::stderr(),
        "adb2: --via native: the native path failed before anything ran: {}; not handed to stock",
        String::from_utf8_lossy(&e.message_bytes())
    );
    ExitCode::from(1)
}

/// The server, with every wait bounded by the whole-run budget when `--timeout` was given.
fn server(addr: std::net::SocketAddr, budget: Option<Budget>) -> Server {
    let s = Server::new(addr);
    match budget {
        Some(b) => s.with_deadline(b.deadline()),
        None => s,
    }
}

/// `--timeout` ran out: `adb2: timed out after <ms> ms`, exit 124 (GNU `timeout`). Only for a
/// timeout the budget caused: after the service request any timeout is ours (the command may be
/// running, stock must not run it again); before it, only once the budget is spent, so a 5 s setup
/// timeout inside a longer budget still hands over to stock, which then gets what is left (with an
/// explicit `--idle-timeout` it does not: `end_natively`).
fn timed_out(e: &Error, budget: Option<Budget>) -> Option<ExitCode> {
    let b = budget?;
    if !e.is_timeout() || !(e.command_may_have_started() || b.expired()) {
        return None;
    }
    let _ = writeln!(std::io::stderr(), "adb2: {}", b.message());
    Some(ExitCode::from(EXIT_TIMEOUT))
}

/// `error: <msg>` on stderr, the message as raw bytes, ignoring a closed stderr (`eprintln!`
/// would panic, and a server FAIL message need not be UTF-8).
fn error_line(e: &Error) {
    let mut line = b"error: ".to_vec();
    line.extend_from_slice(&e.message_bytes());
    line.push(b'\n');
    let _ = std::io::stderr().write_all(&line);
}

/// The idle limit ran out on an open stream: `adb2: timed out: no data for N s`, exit 124. Like a
/// budget timeout it is final, stock never takes over (the command may be running).
fn idle_expired(e: &Error) -> Option<ExitCode> {
    let i = e.idle_timeout()?;
    let _ = writeln!(std::io::stderr(), "adb2: {}", Idle::message(i.idle_ms));
    Some(ExitCode::from(EXIT_TIMEOUT))
}

fn shell(n: NativeShell, budget: Option<Budget>, idle: Idle, strict: bool) -> Option<ExitCode> {
    let req = ShellRequest {
        selector: n.selector,
        term: std::env::var("TERM").ok(),
        command: n.command,
        stop_on_write_error: n.stop_on_write_error,
    };
    let stdout = std::io::stdout();
    let stderr = std::io::stderr();
    let io = Io {
        stdin: Some(Box::new(std::io::stdin())),
        out: &mut stdout.lock(),
        err: &mut stderr.lock(),
    };
    let srv = idle.apply(server(n.server, budget));
    // the stage of a pre-stream FAIL picks stock's wording (see `end_natively`)
    let srv = if idle.explicit {
        srv.tag_feature_query_failures()
    } else {
        srv
    };
    match Shell::run(&srv, &req, io) {
        Ok(r) => {
            via::note("native");
            Some(ExitCode::from(r.exit_code as u8))
        }
        Err(e) if idle_expired(&e).is_some() => {
            via::note("native");
            Some(ExitCode::from(EXIT_TIMEOUT))
        }
        Err(e) if timed_out(&e, budget).is_some() => {
            via::note("native");
            Some(ExitCode::from(EXIT_TIMEOUT))
        }
        Err(e) if e.command_may_have_started() => {
            via::note("native");
            error_line(&e);
            Some(ExitCode::from(1))
        }
        Err(e) if strict => Some(strict_fail(&e)),
        Err(e) if idle.explicit => Some(end_natively(&e)),
        Err(_) => None,
    }
}

/// With an explicit `--idle-timeout` stock never runs, because it has no idle timer. A decline
/// before the stream opened therefore ends here:
/// - a server `FAIL` as stock prints it, exit 1 (`client/commandline.cpp`, android-17.0.0_r2): for
///   `shell`, a `FAIL` of the feature query goes through `adb_get_feature_set_or_die` (:709,
///   :1464-1471) and `error_exit`, which prints `adb: <message>`; a `FAIL` of `host:tport:` or of
///   the service open happens in `adb_connect` inside `RemoteShell` and prints `error: <message>`
///   (:649-651);
/// - a stalled setup as a timeout (124, like a `--timeout` expiry);
/// - anything else (server down, stale server, no `shell_v2`, a protocol failure, all cases where
///   stock would have served the command) as a refusal (2).
///
/// `exec-out` prints its own `error: <message>`, 255 before this is called, so only `shell`
/// reaches the `FAIL` branch.
fn end_natively(e: &Error) -> ExitCode {
    let (at_features, e) = match e {
        Error::FeatureQuery(inner) => (true, &**inner),
        e => (false, e),
    };
    if matches!(e, Error::Fail(_)) {
        let mut line = if at_features {
            &b"adb: "[..]
        } else {
            b"error: "
        }
        .to_vec();
        line.extend_from_slice(&e.message_bytes());
        line.push(b'\n');
        let _ = std::io::stderr().write_all(&line);
        return ExitCode::from(1);
    }
    if e.is_timeout() {
        let _ = writeln!(
            std::io::stderr(),
            "adb2: timed out: the server did not answer a setup request within 5 s"
        );
        return ExitCode::from(EXIT_TIMEOUT);
    }
    refuse_decline(e)
}

/// An explicit `--idle-timeout` and the native path declined before the stream opened: stock
/// cannot enforce the limit, so the call ends here instead of running unbounded.
fn refuse_decline(e: &Error) -> ExitCode {
    let why = String::from_utf8_lossy(&e.message_bytes()).into_owned();
    let _ = writeln!(std::io::stderr(), "adb2: {}", Idle::declined(&why));
    ExitCode::from(2)
}

/// `exec-out`: `host:tport:` then `exec:`, device output copied raw to stdout, stdin untouched.
/// A failure of the device selection (`FAIL` to `host:tport:`) is also stock's `error: <msg>`,
/// exit 255 (`return -1`, commandline.cpp:1824-1828), so it is printed here rather than handed
/// over; only failures that carry no such message (server down, odd replies) go to stock, or end
/// in `end_natively` when `--idle-timeout` is explicit.
fn exec_out(n: NativeExec, budget: Option<Budget>, idle: Idle, strict: bool) -> Option<ExitCode> {
    let req = ExecOutRequest {
        selector: n.selector,
        service: n.service,
        stop_on_write_error: false,
    };
    let stdout = std::io::stdout();
    let stderr = std::io::stderr();
    let io = Io {
        stdin: None,
        out: &mut stdout.lock(),
        err: &mut stderr.lock(),
    };
    match ExecOut::run(&idle.apply(server(n.server, budget)), &req, io) {
        Ok(_) => {
            via::note("native");
            Some(ExitCode::SUCCESS)
        }
        Err(e) if idle_expired(&e).is_some() => {
            via::note("native");
            Some(ExitCode::from(EXIT_TIMEOUT))
        }
        Err(e) if timed_out(&e, budget).is_some() => {
            via::note("native");
            Some(ExitCode::from(EXIT_TIMEOUT))
        }
        Err(e @ (Error::Fail(_) | Error::ServiceRequested(_))) => {
            via::note("native");
            error_line(&e);
            Some(ExitCode::from(255))
        }
        Err(e) if strict => Some(strict_fail(&e)),
        Err(e) if idle.explicit => Some(end_natively(&e)),
        Err(_) => None,
    }
}

/// `devices [-l]`: stock prints the header, then `<reply>\n`; on a server error the header is
/// already out and it prints `error: <msg>`, exit 1 (commandline.cpp:1765, :1491-1499). The query
/// is read-only, so every failure except the server's own FAIL is left to stock.
fn devices(n: NativeDevices, budget: Option<Budget>, strict: bool) -> Option<ExitCode> {
    const HEADER: &[u8] = b"List of devices attached\n";
    let stdout = std::io::stdout();
    let stderr = std::io::stderr();
    let io = Io {
        stdin: None,
        out: &mut stdout.lock(),
        err: &mut stderr.lock(),
    };
    match Devices::run(
        &server(n.server, budget),
        &DevicesRequest { long: n.long },
        io,
    ) {
        Err(e) if timed_out(&e, budget).is_some() => {
            via::note("native");
            Some(ExitCode::from(EXIT_TIMEOUT))
        }
        Ok(r) => {
            via::note("native");
            let mut out = Vec::with_capacity(HEADER.len() + r.raw.len() + 1);
            out.extend_from_slice(HEADER);
            out.extend_from_slice(&r.raw);
            out.push(b'\n');
            let mut w = stdout.lock();
            let _ = w.write_all(&out).and_then(|()| w.flush());
            Some(ExitCode::SUCCESS)
        }
        Err(e @ Error::Fail(_)) => {
            via::note("native");
            let mut w = stdout.lock();
            let _ = w.write_all(HEADER).and_then(|()| w.flush());
            error_line(&e);
            Some(ExitCode::from(1))
        }
        Err(e) if strict => Some(strict_fail(&e)),
        Err(_) => None,
    }
}
