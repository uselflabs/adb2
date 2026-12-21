//! Decide whether a command line can run natively, and with which server and device.
//!
//! Mirrors the stock client's global-option loop and server/device selection
//! (`adb_commandline`, `client/commandline.cpp:1546-1705` at android-17.0.0_r2) for the forms we
//! implement. Anything else is `Plan::Decline`, which the caller hands to stock adb, so stock's
//! own error text, exit status and behaviour stay authoritative.

use adb2_proto::smart::Selector;
use std::ffi::OsString;
use std::net::SocketAddr;

#[derive(Debug, PartialEq, Eq)]
pub struct NativeShell {
    pub server: SocketAddr,
    pub selector: Selector,
    /// argv joined with single spaces, unescaped (`commandline.cpp:797`).
    pub command: String,
    /// `--exit-on-write-error` (`commandline.cpp:1644-1645`).
    pub stop_on_write_error: bool,
}

/// `exec-out <cmd...>`.
#[derive(Debug, PartialEq, Eq)]
pub struct NativeExec {
    pub server: SocketAddr,
    pub selector: Selector,
    /// The whole `exec:<cmd>` service string, quoted as stock quotes it.
    pub service: String,
}

/// `devices [-l]`.
#[derive(Debug, PartialEq, Eq)]
pub struct NativeDevices {
    pub server: SocketAddr,
    pub long: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    Shell(NativeShell),
    ExecOut(NativeExec),
    Devices(NativeDevices),
    Decline(&'static str),
}

const DEFAULT_SERVER_PORT: u16 = 5037; // kDefaultServerPort, commandline.cpp:85, used at :1668

fn decline(why: &'static str) -> Plan {
    Plan::Decline(why)
}

/// `tcp:<port>` / `tcp:<ipv4|localhost>:<port>` / `tcp:[<ipv6>]:<port>` (`parse_tcp_socket_spec`,
/// `socket_spec.cpp:82-123`). Hostnames go through stock's name lookup and mDNS, so they decline.
fn parse_tcp_spec(spec: &str) -> Option<SocketAddr> {
    let rest = spec.strip_prefix("tcp:")?;
    let port = |p: &str| -> Option<u16> {
        if p.is_empty() || p.len() > 5 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        p.parse::<u16>().ok().filter(|&p| p != 0)
    };
    if let Some(p) = port(rest) {
        return Some(SocketAddr::from(([127, 0, 0, 1], p)));
    }
    if rest.starts_with('[') {
        return rest.parse::<SocketAddr>().ok();
    }
    let (host, p) = rest.rsplit_once(':')?;
    let port = port(p)?;
    if host == "localhost" {
        return Some(SocketAddr::from(([127, 0, 0, 1], port)));
    }
    let ip: std::net::Ipv4Addr = host.parse().ok()?;
    Some(SocketAddr::from((ip, port)))
}

/// Value of a flag that takes an argument, in the separate (`-P 5`) or attached (`-P5`) form.
fn flag_value<'a>(args: &'a [&str], i: &mut usize, attached_ok: bool) -> Option<&'a str> {
    let a = args[*i];
    if a.len() > 2 {
        return attached_ok.then(|| &a[2..]);
    }
    *i += 1;
    args.get(*i).copied()
}

/// Result of [`split_json`].
#[derive(Debug, PartialEq, Eq)]
pub struct Split {
    /// JSON mode is on: `--json` among the global options, or `ADB2_JSON=1` (ADR-0003 §2).
    pub json: bool,
    /// The original argv with our `--json` tokens removed: what stock and the planner see.
    pub args: Vec<OsString>,
    /// Index into `args` of the subcommand word, if there is one.
    pub command: Option<usize>,
    /// `server`, `nodaemon` or `fork-server` was among the global options (they never return).
    pub server_mode: bool,
    /// The device serial stock would use: `-s <serial>` / `-s<digits>`, else `$ANDROID_SERIAL`
    /// unless `-d` or `-e` was given (`commandline.cpp:1702-1705`).
    pub serial: Option<String>,
    /// `-t <id>` / `-t<id>`: stock selects by transport id before anything else.
    pub transport_id: Option<u64>,
    /// `--timeout <ms>` / `--timeout=<ms>` among the global options, or `ADB2_TIMEOUT_MS`: the
    /// bound on the whole run (adb2-only, never reaches stock).
    pub timeout_ms: Option<u64>,
    /// `timeout_ms` came from `ADB2_TIMEOUT_MS`, not the flag: it must not cut an interactive or
    /// unbounded plan (`shell` on a tty, `logcat`, `server nodaemon`); only the flag does.
    pub timeout_from_env: bool,
    /// `--via <v>` / `--via=<v>` among the global options (adb2-only, never reaches stock).
    pub via: crate::route::Via,
    /// The `--via` value was missing or not one of the four: a usage error.
    pub via_error: Option<String>,
    /// The timeout value was missing, not a number, zero or too large: a usage error.
    pub timeout_error: Option<String>,
    /// `--idle-timeout <s>` among the global options: whole seconds, `0` = off (adb2-only, never
    /// reaches stock). `None`: not given, so JSON mode gets [`DEFAULT_JSON_IDLE_S`], plain mode none.
    pub idle_timeout_s: Option<u64>,
    /// The `--idle-timeout` value was missing, not a whole number of seconds, or given twice.
    pub idle_error: Option<String>,
}

/// The no-progress limit JSON mode puts on open streams when `--idle-timeout` is not given (#124,
/// the founder's option A). Plain mode has no default: it waits like stock.
pub const DEFAULT_JSON_IDLE_S: u64 = 60;

impl Split {
    /// The idle limit in force for this run: the flag if given (`0` = off), else the JSON default.
    pub fn idle(&self) -> crate::budget::Idle {
        let limit_s = match self.idle_timeout_s {
            Some(s) => s,
            None if self.json => DEFAULT_JSON_IDLE_S,
            None => 0,
        };
        crate::budget::Idle {
            limit: (limit_s > 0).then(|| std::time::Duration::from_secs(limit_s)),
            explicit: self.idle_timeout_s.is_some_and(|s| s > 0),
        }
    }

    /// The subcommand word, when it is valid UTF-8.
    pub fn word(&self) -> Option<&str> {
        self.args.get(self.command?)?.to_str()
    }
}

/// The bytes of an argument; on Windows (UTF-16 internally) the lossy UTF-8 form, which keeps every
/// ASCII option name and prefix intact.
fn arg_bytes(a: &OsString) -> std::borrow::Cow<'_, [u8]> {
    #[cfg(unix)]
    {
        std::borrow::Cow::Borrowed(std::os::unix::ffi::OsStrExt::as_bytes(a.as_os_str()))
    }
    #[cfg(not(unix))]
    {
        std::borrow::Cow::Owned(a.to_string_lossy().into_owned().into_bytes())
    }
}

/// True when adb2 was started under the name `adb` / `adb.exe`: it then stands in for stock adb
/// (Gradle, Flutter, IDEs) and must not let an inherited `ADB2_JSON` change its output.
pub(crate) fn invoked_as_adb(argv0: Option<&std::ffi::OsStr>) -> bool {
    let Some(a) = argv0 else { return false };
    let name = a.to_string_lossy();
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    base.eq_ignore_ascii_case("adb") || base.eq_ignore_ascii_case("adb.exe")
}

/// The longest `--timeout` adb2 accepts (about 49 days): keeps `Instant + Duration` far from overflow.
const MAX_TIMEOUT_MS: u64 = u32::MAX as u64;

/// A `--timeout` / `ADB2_TIMEOUT_MS` value: whole milliseconds, 1 to [`MAX_TIMEOUT_MS`]. Zero is an
/// error (it would mean "already expired", or be mistaken for "no limit").
fn parse_timeout(v: &str, what: &str) -> Result<u64, String> {
    let bad = || {
        format!("{what} takes a whole number of milliseconds from 1 to {MAX_TIMEOUT_MS}, got '{v}'")
    };
    if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    match v.parse::<u64>() {
        Ok(n) if (1..=MAX_TIMEOUT_MS).contains(&n) => Ok(n),
        _ => Err(bad()),
    }
}

/// An `--idle-timeout` value: whole seconds, 0 to [`MAX_TIMEOUT_MS`]` / 1000`; 0 turns it off.
fn parse_idle(v: &str) -> Result<u64, String> {
    let max = MAX_TIMEOUT_MS / 1000;
    match v.parse::<u64>() {
        Ok(n) if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) && n <= max => Ok(n),
        _ => Err(format!(
            "--idle-timeout takes a whole number of seconds from 0 (off) to {max}, got '{v}'"
        )),
    }
}

/// Find JSON mode and the subcommand without disturbing stock's option parsing.
///
/// Walks the global options exactly as stock's loop does (`adb_commandline`, `client/commandline.cpp`
/// lines 1569-1650 at android-17.0.0_r2, fetched from the tag), comparing bytes so a non-UTF-8
/// value does not hide a later `--json`:
/// - modifiers with no value: `server`, `nodaemon`, `fork-server`, `-d`, `-e`, `-a`,
///   `--exit-on-write-error`;
/// - the next token is the value: `--reply-fd`, `--one-device`, `-L`, and `-s`, `-t`, `-H`, `-P`
///   when nothing is attached (`-s --json` names a serial called `--json`);
/// - one token with an attached value: `-H<host>`, `-P<port>`, and `-s<digit...>`, `-t<digit...>`
///   (`-s5555`). `-sfoo` and `-Lx` are not modifiers (stock errors out or treats them as the command).
///
/// `--json` is removed only inside that prefix. The first other token is the subcommand, or an
/// option stock will reject; everything from it on reaches stock and the device untouched.
///
/// `--timeout <ms>` / `--timeout=<ms>` is adb2's own global option, found and removed like `--json`;
/// `ADB2_TIMEOUT_MS` is its environment form (the flag wins), ignored under the name `adb`.
///
/// `ADB2_JSON` turns JSON mode on only when it is exactly `1`, and is ignored when `argv0` is
/// `adb` / `adb.exe` (ADR-0003, note of 2026-12-20); an explicit `--json` always counts.
pub fn split_json(
    args: &[OsString],
    env: &dyn Fn(&str) -> Option<OsString>,
    argv0: Option<&std::ffi::OsStr>,
) -> Split {
    let mut json = !invoked_as_adb(argv0) && env("ADB2_JSON").is_some_and(|v| v == "1");
    let mut server_mode = false;
    let mut serial: Option<String> = None;
    let mut usb_local = false;
    let mut transport_id: Option<u64> = None;
    let mut timeout: Option<Result<u64, String>> = None;
    let mut idle: Option<Result<u64, String>> = None;
    let mut via: Result<crate::route::Via, String> = Ok(crate::route::Via::Auto);
    let mut via_seen = false;
    let mut out: Vec<OsString> = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        let b = arg_bytes(&args[i]);
        let b: &[u8] = &b;
        let takes_next = match b {
            b"--json" => {
                json = true;
                i += 1;
                continue;
            }
            b"--timeout" if timeout.is_some() => {
                timeout = Some(Err("--timeout given twice".into()));
                i = (i + 2).min(args.len());
                continue;
            }
            _ if b.starts_with(b"--timeout=") && timeout.is_some() => {
                timeout = Some(Err("--timeout given twice".into()));
                i += 1;
                continue;
            }
            b"--timeout" => {
                let v = args.get(i + 1).map(|v| v.to_string_lossy().into_owned());
                timeout = Some(parse_timeout(v.as_deref().unwrap_or(""), "--timeout"));
                i = (i + 2).min(args.len());
                continue;
            }
            _ if b.starts_with(b"--timeout=") => {
                let v = String::from_utf8_lossy(&b[b"--timeout=".len()..]).into_owned();
                timeout = Some(parse_timeout(&v, "--timeout"));
                i += 1;
                continue;
            }
            _ if (b == b"--idle-timeout" || b.starts_with(b"--idle-timeout="))
                && idle.is_some() =>
            {
                idle = Some(Err("--idle-timeout given twice".into()));
                i = (i + if b == b"--idle-timeout" { 2 } else { 1 }).min(args.len());
                continue;
            }
            b"--idle-timeout" => {
                let v = args.get(i + 1).map(|v| v.to_string_lossy().into_owned());
                idle = Some(parse_idle(v.as_deref().unwrap_or("")));
                i = (i + 2).min(args.len());
                continue;
            }
            _ if b.starts_with(b"--idle-timeout=") => {
                let v = String::from_utf8_lossy(&b[b"--idle-timeout=".len()..]).into_owned();
                idle = Some(parse_idle(&v));
                i += 1;
                continue;
            }
            _ if (b == b"--via" || b.starts_with(b"--via=")) && via_seen => {
                via = Err("--via given twice".into());
                i = (i + if b == b"--via" { 2 } else { 1 }).min(args.len());
                continue;
            }
            b"--via" => {
                via_seen = true;
                let v = args.get(i + 1).map(|v| v.to_string_lossy().into_owned());
                via = crate::route::Via::parse(v.as_deref().unwrap_or(""));
                i = (i + 2).min(args.len());
                continue;
            }
            _ if b.starts_with(b"--via=") => {
                via_seen = true;
                let v = String::from_utf8_lossy(&b[b"--via=".len()..]).into_owned();
                via = crate::route::Via::parse(&v);
                i += 1;
                continue;
            }
            b"server" | b"nodaemon" | b"fork-server" => {
                server_mode = true;
                false
            }
            b"-d" | b"-e" => {
                usb_local = true;
                false
            }
            b"-a" | b"--exit-on-write-error" => false,
            b"--reply-fd" | b"--one-device" | b"-L" | b"-H" | b"-P" => true,
            b"-t" => {
                if let Some(v) = args.get(i + 1) {
                    transport_id = v.to_string_lossy().parse().ok();
                }
                true
            }
            b"-s" => {
                if let Some(v) = args.get(i + 1) {
                    serial = Some(v.to_string_lossy().into_owned());
                }
                true
            }
            _ if b.starts_with(b"-H") || b.starts_with(b"-P") => false,
            _ if (b.starts_with(b"-s") || b.starts_with(b"-t"))
                && b.get(2).is_some_and(u8::is_ascii_digit) =>
            {
                if b.starts_with(b"-s") {
                    serial = Some(String::from_utf8_lossy(&b[2..]).into_owned());
                } else {
                    transport_id = String::from_utf8_lossy(&b[2..]).parse().ok();
                }
                false
            }
            _ => break,
        };
        out.push(args[i].clone());
        if takes_next && let Some(v) = args.get(i + 1) {
            out.push(v.clone());
            i += 1;
        }
        i += 1;
    }
    if transport_id.is_some() {
        // stock selects by transport id before serial or ANDROID_SERIAL (adb_client.cpp:83-87)
        serial = None;
    } else if serial.is_none()
        && !usb_local
        && let Some(v) = env("ANDROID_SERIAL").filter(|v| !v.is_empty())
    {
        serial = Some(v.to_string_lossy().into_owned());
    }
    let mut env_timeout_used = false;
    if timeout.is_none()
        && !invoked_as_adb(argv0)
        && let Some(v) = env("ADB2_TIMEOUT_MS").filter(|v| !v.is_empty())
    {
        timeout = Some(parse_timeout(&v.to_string_lossy(), "ADB2_TIMEOUT_MS"));
        env_timeout_used = true;
    }
    let timeout_from_env = env_timeout_used;
    let (timeout_ms, timeout_error) = match timeout {
        Some(Ok(ms)) => (Some(ms), None),
        Some(Err(e)) => (None, Some(e)),
        None => (None, None),
    };
    let (idle_timeout_s, idle_error) = match idle {
        Some(Ok(s)) => (Some(s), None),
        Some(Err(e)) => (None, Some(e)),
        None => (None, None),
    };
    let (via, via_error) = match via {
        Ok(v) => (v, None),
        Err(e) => (crate::route::Via::Auto, Some(e)),
    };
    let command = (i < args.len()).then_some(out.len());
    out.extend(args[i..].iter().cloned());
    Split {
        json,
        args: out,
        command,
        server_mode,
        serial,
        transport_id,
        timeout_ms,
        timeout_error,
        timeout_from_env,
        idle_timeout_s,
        idle_error,
        via,
        via_error,
    }
}

/// What the global options in front of the subcommand resolve to: the one reading shared by the
/// native plans, the adb2-only subcommands (`serve`, `agent`) and anything else that needs the
/// server or the device stock would use (#46). Every refusal is a `&'static str` reason; the
/// native plan turns it into a decline (stock decides), adb2-only commands into a usage error.
#[derive(Debug, PartialEq, Eq)]
pub struct Globals<'a> {
    /// Where the adb server is, or why adb2 cannot say (`parse_tcp_spec` and the like).
    pub server: Result<SocketAddr, &'static str>,
    pub selector: Selector,
    /// `--exit-on-write-error` (`commandline.cpp:1644-1645`).
    pub stop_on_write_error: bool,
    /// `-a`: stock would make the server listen on all interfaces; meaningless to a client of ours.
    pub listen_all: bool,
    /// `-s5555` / `-t3`: attached forms, which the native plans leave to stock.
    pub attached_device: bool,
    /// The subcommand word, if any, and the arguments after it.
    pub command: Option<&'a str>,
    pub rest: &'a [&'a str],
}

/// Parse the global options of `args` (already UTF-8) as `adb_commandline` does for the forms
/// adb2 serves itself (`client/commandline.cpp:1569-1705`).
pub fn parse_globals<'a>(
    args: &'a [&'a str],
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Result<Globals<'a>, &'static str> {
    let env_str = |k: &str| -> Result<Option<String>, ()> {
        match env(k) {
            None => Ok(None),
            Some(v) => v.into_string().map(Some).map_err(|_| ()),
        }
    };
    let (mut serial, mut transport_id, mut usb_local): (Option<&str>, u64, Selector) =
        (None, 0, Selector::Any);
    let (mut host, mut port, mut socket): (Option<&str>, Option<&str>, Option<&str>) =
        (None, None, None);
    let mut stop_on_write_error = false;
    let mut listen_all = false;
    let mut attached_device = false;

    let mut i = 0;
    while i < args.len() {
        let a = args[i];
        match a {
            "-d" => usb_local = Selector::Usb,
            "-e" => usb_local = Selector::Local,
            "--exit-on-write-error" => stop_on_write_error = true,
            "-a" => listen_all = true,
            "-L" => {
                i += 1;
                match args.get(i) {
                    Some(v) => socket = Some(v),
                    None => return Err("-L without argument"),
                }
            }
            _ if a.starts_with("-s") || a.starts_with("-t") => {
                let is_s = a.starts_with("-s");
                let v = if a.len() > 2 {
                    // `-s5555` / `-t3`: stock accepts an attached value only when it starts with
                    // a digit (commandline.cpp:1592-1612); other native plans leave it to stock
                    if !a.as_bytes()[2].is_ascii_digit() {
                        return Err("malformed -s/-t");
                    }
                    attached_device = true;
                    &a[2..]
                } else {
                    i += 1;
                    match args.get(i) {
                        Some(v) => v,
                        None => return Err("-s/-t without argument"),
                    }
                };
                if is_s {
                    serial = Some(v);
                } else {
                    if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
                        return Err("bad transport id");
                    }
                    let Ok(id) = v.parse::<u64>() else {
                        return Err("bad transport id");
                    };
                    transport_id = id;
                }
            }
            _ if a.starts_with("-H") => match flag_value(args, &mut i, true) {
                Some(v) => host = Some(v),
                None => return Err("-H without argument"),
            },
            _ if a.starts_with("-P") => match flag_value(args, &mut i, true) {
                Some(v) => port = Some(v),
                None => return Err("-P without argument"),
            },
            _ => break,
        }
        i += 1;
    }

    // Server: commandline.cpp:1654-1691. A server adb2 cannot reach natively is an error of the
    // *server* only: the device and the command are still read for consumers (the stock recipe)
    // that do not connect themselves.
    let server = (|| -> Result<SocketAddr, &'static str> {
        if (host.is_some() || port.is_some()) && socket.is_some() {
            return Err("-L with -H/-P");
        }
        let mut socket_env: Option<String> = None;
        if host.is_none() && port.is_none() && socket.is_none() {
            match env_str("ADB_SERVER_SOCKET") {
                Ok(v) => socket_env = v,
                Err(()) => return Err("non-UTF-8 ADB_SERVER_SOCKET"),
            }
        }
        let spec: String = match socket.map(str::to_owned).or(socket_env) {
            Some(s) => s,
            None => {
                let host_env;
                let host = match host {
                    Some(h) => Some(h),
                    None => match env_str("ANDROID_ADB_SERVER_ADDRESS") {
                        Ok(v) => {
                            host_env = v;
                            host_env.as_deref()
                        }
                        Err(()) => return Err("non-UTF-8 ANDROID_ADB_SERVER_ADDRESS"),
                    },
                };
                let port_env;
                let port_str = match port {
                    Some(p) => Some(p),
                    None => match env_str("ANDROID_ADB_SERVER_PORT") {
                        Ok(v) => {
                            port_env = v;
                            port_env.as_deref()
                        }
                        Err(()) => return Err("non-UTF-8 ANDROID_ADB_SERVER_PORT"),
                    },
                };
                let port = match port_str.filter(|p| !p.is_empty()) {
                    None => DEFAULT_SERVER_PORT,
                    Some(p) => match p.parse::<u16>() {
                        Ok(n) if n != 0 && p.bytes().all(|b| b.is_ascii_digit()) => n,
                        _ => return Err("bad server port"),
                    },
                };
                match host {
                    Some(h) => format!("tcp:{h}:{port}"),
                    None => format!("tcp:{port}"),
                }
            }
        };
        parse_tcp_spec(&spec).ok_or("server socket spec not handled natively")
    })();

    // Device: commandline.cpp:1702-1705, adb_client.cpp:83-98.
    let env_serial;
    if matches!(usb_local, Selector::Any) && serial.is_none() {
        match env_str("ANDROID_SERIAL") {
            Ok(v) => {
                env_serial = v;
                serial = env_serial.as_deref();
            }
            Err(()) => return Err("non-UTF-8 ANDROID_SERIAL"),
        }
    }
    let selector = if transport_id != 0 {
        Selector::TransportId(transport_id)
    } else if let Some(s) = serial {
        if s.is_empty() {
            return Err("empty serial");
        }
        Selector::Serial(s.to_owned())
    } else {
        usb_local
    };

    let rest = args.get(i + 1..).unwrap_or(&[]);
    Ok(Globals {
        server,
        selector,
        stop_on_write_error,
        listen_all,
        attached_device,
        command: args.get(i).copied(),
        rest,
    })
}

pub fn plan(args: &[OsString], env: &dyn Fn(&str) -> Option<OsString>) -> Plan {
    let Some(args) = args
        .iter()
        .map(|a| a.to_str())
        .collect::<Option<Vec<&str>>>()
    else {
        return decline("non-UTF-8 argument");
    };
    let g = match parse_globals(&args, env) {
        Ok(g) => g,
        Err(why) => return decline(why),
    };
    let server = match g.server {
        Ok(s) => s,
        Err(why) => return decline(why),
    };
    if g.listen_all {
        return decline("-a");
    }
    if g.attached_device {
        return decline("attached -s/-t value");
    }
    let Globals {
        selector,
        stop_on_write_error,
        rest,
        ..
    } = g;
    let env_str = |k: &str| -> Result<Option<String>, ()> {
        match env(k) {
            None => Ok(None),
            Some(v) => v.into_string().map(Some).map_err(|_| ()),
        }
    };
    // Command.
    match g.command {
        Some("shell") => plan_shell(server, selector, stop_on_write_error, rest, env_str("TERM")),
        Some("exec-out") => plan_exec_out(server, selector, rest),
        // `devices` talks to the server only: the device selectors are parsed (and may still
        // decline) but unused (`adb_query_command`, commandline.cpp:1491-1499).
        Some("devices") => match rest {
            [] => Plan::Devices(NativeDevices {
                server,
                long: false,
            }),
            ["-l"] => Plan::Devices(NativeDevices { server, long: true }),
            _ => decline("devices with other arguments"), // stock: error_exit("adb devices [-l]")
        },
        _ => decline("command not handled natively"),
    }
}

fn plan_shell(
    server: SocketAddr,
    selector: Selector,
    stop_on_write_error: bool,
    rest: &[&str],
    term: Result<Option<String>, ()>,
) -> Plan {
    match rest.first() {
        None => return decline("interactive shell"),
        Some(f) if f.starts_with('-') => return decline("shell option"),
        Some(_) => {}
    }
    let command = rest.join(" ");
    if command.is_empty() {
        return decline("empty command");
    }
    let term = match term {
        Ok(t) => t,
        Err(()) => return decline("non-UTF-8 TERM"),
    };
    let svc = adb2_proto::shell::shell_service(term.as_deref(), &command);
    if svc.len() > adb2_proto::smart::MAX_REQUEST {
        return decline("command too long");
    }
    Plan::Shell(NativeShell {
        server,
        selector,
        command,
        stop_on_write_error,
    })
}

fn plan_exec_out(server: SocketAddr, selector: Selector, rest: &[&str]) -> Plan {
    // stock: "usage: adb exec-out command" (commandline.cpp:1813); `exec:` alone is left to it too
    if rest.first().is_none_or(|c| c.is_empty()) {
        return decline("exec-out without a command");
    }
    let service = adb2_proto::exec::exec_service(rest);
    if service.len() > adb2_proto::smart::MAX_REQUEST {
        return decline("command too long");
    }
    Plan::ExecOut(NativeExec {
        server,
        selector,
        service,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn run(args: &[&str], env: &[(&str, &str)]) -> Plan {
        let m: HashMap<String, OsString> = env
            .iter()
            .map(|(k, v)| (k.to_string(), OsString::from(v)))
            .collect();
        let a: Vec<OsString> = args.iter().map(OsString::from).collect();
        plan(&a, &|k| m.get(k).cloned())
    }

    fn split(args: &[&str], env: &[(&str, &str)]) -> Split {
        let m: HashMap<String, OsString> = env
            .iter()
            .map(|(k, v)| (k.to_string(), OsString::from(v)))
            .collect();
        let a: Vec<OsString> = args.iter().map(OsString::from).collect();
        split_json(&a, &|k| m.get(k).cloned(), None)
    }

    #[test]
    fn via_is_a_global_option_stripped_like_json_and_a_serial_may_be_called_via() {
        use crate::route::Via;
        let s = split(
            &[
                "--via", "stock", "-s", "X", "--json", "shell", "--via", "native",
            ],
            &[],
        );
        assert_eq!(
            (s.via, s.via_error.as_deref(), s.json),
            (Via::Stock, None, true)
        );
        assert_eq!(strs(&s), ["-s", "X", "shell", "--via", "native"]);
        let s = split(&["--via=agent", "serve", "--stdio"], &[]);
        assert_eq!((s.via, strs(&s)), (Via::Agent, vec!["serve", "--stdio"]));
        let s = split(&["-s", "--via", "shell", "true"], &[]);
        assert_eq!((s.via, s.serial.as_deref()), (Via::Auto, Some("--via")));
        for bad in [
            &["--via", "x", "devices"][..],
            &["--via"],
            &["--via=", "devices"],
        ] {
            assert!(
                split(bad, &[]).via_error.unwrap().contains("--via takes"),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn parse_globals_resolves_server_device_and_command_for_every_consumer() {
        let env = |_: &str| None;
        let g = parse_globals(
            &[
                "-H",
                "127.0.0.1",
                "-P",
                "5146",
                "-s",
                "X",
                "serve",
                "--stdio",
            ],
            &env,
        )
        .unwrap();
        assert_eq!(g.server, Ok(SocketAddr::from(([127, 0, 0, 1], 5146))));
        assert_eq!(g.selector, Selector::Serial("X".into()));
        assert_eq!((g.command, g.rest), (Some("serve"), &["--stdio"][..]));
        let g = parse_globals(&["-L", "tcp:5147", "-d", "agent", "getprop", "a"], &env).unwrap();
        assert_eq!(
            (g.server.unwrap().port(), g.selector),
            (5147, Selector::Usb)
        );
        assert!(
            parse_globals(&["-L", "tcp:1", "-P", "2", "serve"], &env)
                .unwrap()
                .server
                .is_err()
        );
        assert!(parse_globals(&["-a", "serve"], &env).unwrap().listen_all);
    }

    fn strs(s: &Split) -> Vec<&str> {
        s.args.iter().map(|a| a.to_str().unwrap()).collect()
    }

    #[test]
    fn json_flag_before_the_subcommand_is_ours_and_stripped() {
        let s = split(&["--json", "shell", "ls"], &[]);
        assert!(s.json);
        assert_eq!(strs(&s), ["shell", "ls"]);
        assert_eq!(s.command, Some(0));
        // among the global options, in any position
        let s = split(&["-s", "emu", "--json", "-d", "devices"], &[]);
        assert!(s.json);
        assert_eq!(strs(&s), ["-s", "emu", "-d", "devices"]);
        assert_eq!(s.command, Some(3));
        let s = split(&["--json", "--json", "devices"], &[]);
        assert_eq!(strs(&s), ["devices"]);
    }

    #[test]
    fn json_flag_after_the_subcommand_belongs_to_the_device() {
        // ADR-0003 §2: never read from the subcommand's own arguments
        let s = split(&["shell", "echo", "--json"], &[]);
        assert!(!s.json);
        assert_eq!(strs(&s), ["shell", "echo", "--json"]);
        let s = split(&["--json", "shell", "echo", "--json"], &[]);
        assert_eq!(strs(&s), ["shell", "echo", "--json"]);
    }

    #[test]
    fn a_value_taking_global_option_swallows_json_as_its_value() {
        // `-s --json` names a serial called "--json"; it is not our flag
        let s = split(&["-s", "--json", "shell", "x"], &[]);
        assert!(!s.json);
        assert_eq!(strs(&s), ["-s", "--json", "shell", "x"]);
        assert_eq!(s.command, Some(2));
        for flag in ["-t", "-H", "-P", "-L"] {
            let s = split(&[flag, "--json", "devices"], &[]);
            assert!(!s.json, "{flag}");
        }
    }

    #[test]
    fn attached_values_and_valueless_flags_are_one_token() {
        let s = split(
            &[
                "-P5141",
                "-a",
                "-e",
                "--exit-on-write-error",
                "--json",
                "shell",
                "x",
            ],
            &[],
        );
        assert!(s.json);
        assert_eq!(
            strs(&s),
            ["-P5141", "-a", "-e", "--exit-on-write-error", "shell", "x"]
        );
        assert_eq!(s.command, Some(4));
    }

    #[test]
    fn an_unknown_global_option_ends_the_scan() {
        // stock rejects it; the later --json is not ours to guess about
        let s = split(&["--bogus", "--json", "devices"], &[]);
        assert!(!s.json);
        assert_eq!(strs(&s), ["--bogus", "--json", "devices"]);
        assert_eq!(s.command, Some(0));
    }

    #[test]
    fn env_enables_json_mode_without_touching_argv() {
        for (v, on) in [
            ("1", true),
            ("true", false),
            ("yes", false),
            ("on", false),
            ("", false),
            ("0", false),
        ] {
            let s = split(&["devices"], &[("ADB2_JSON", v)]);
            assert_eq!(s.json, on, "ADB2_JSON={v:?}");
            assert_eq!(strs(&s), ["devices"]);
        }
        assert!(split(&["--json", "devices"], &[("ADB2_JSON", "0")]).json);
    }

    #[test]
    fn the_option_loop_of_adb_commandline() {
        // client/commandline.cpp:1569-1650 at android-17.0.0_r2: `--one-device` and `--reply-fd`
        // take a value, `server` / `nodaemon` / `fork-server` are modifiers of the same loop,
        // `-s`/`-t` attach a value only when a digit follows (`-s5555`), `-L` never attaches.
        let s = split(&["--one-device", "--json", "start-server"], &[]);
        assert!(!s.json);
        assert_eq!(strs(&s), ["--one-device", "--json", "start-server"]);
        assert_eq!(s.command, Some(2));
        let s = split(&["--reply-fd", "3", "--json", "nodaemon", "server"], &[]);
        assert!(s.json && s.server_mode);
        assert_eq!(strs(&s), ["--reply-fd", "3", "nodaemon", "server"]);
        assert_eq!(s.command, None);
        let s = split(&["-s5555", "--json", "shell", "x"], &[]);
        assert!(s.json);
        assert_eq!(s.command, Some(1));
        // non-digit attached value is stock's "-s requires an argument" error: not a modifier
        for a in ["-sfoo", "-t", "-Lx"] {
            let s = split(&[a, "--json", "devices"], &[]);
            if a == "-t" {
                assert!(!s.json, "-t takes --json as its value");
            } else {
                assert!(!s.json, "{a}");
                assert_eq!(s.command, Some(0), "{a}");
            }
        }
        assert!(!split(&["devices"], &[]).server_mode);
    }

    #[test]
    fn env_is_ignored_when_invoked_as_adb_but_the_flag_is_not() {
        let env = |k: &str| (k == "ADB2_JSON").then(|| OsString::from("1"));
        let a = [OsString::from("devices")];
        for (argv0, on) in [
            ("adb", false),
            ("/usr/bin/adb", false),
            ("C:\\tools\\ADB.EXE", false),
            ("adb2", true),
            ("/x/adb2", true),
            ("madb", true),
        ] {
            let s = split_json(&a, &env, Some(std::ffi::OsStr::new(argv0)));
            assert_eq!(s.json, on, "{argv0}");
        }
        let j = [OsString::from("--json"), OsString::from("devices")];
        assert!(split_json(&j, &env, Some(std::ffi::OsStr::new("adb"))).json);
    }

    #[test]
    fn serial_follows_stocks_rules() {
        let ser = |args: &[&str], env: &[(&str, &str)]| split(args, env).serial;
        assert_eq!(ser(&["-s", "a", "shell", "x"], &[]).as_deref(), Some("a"));
        assert_eq!(ser(&["-s5555", "shell", "x"], &[]).as_deref(), Some("5555"));
        let e = [("ANDROID_SERIAL", "env")];
        assert_eq!(ser(&["shell", "x"], &e).as_deref(), Some("env"));
        assert_eq!(ser(&["-s", "a", "shell"], &e).as_deref(), Some("a"));
        assert_eq!(ser(&["-d", "shell"], &e), None);
        assert_eq!(ser(&["-e", "shell"], &e), None);
        assert_eq!(ser(&["shell"], &[("ANDROID_SERIAL", "")]), None);
        // -t wins over serial selection (adb_client.cpp:83-87): no serial, the id instead
        assert_eq!(ser(&["-t", "7", "shell"], &e), None);
        assert_eq!(ser(&["-s", "a", "-t7", "shell"], &[]), None);
        assert_eq!(split(&["-t", "7", "shell"], &[]).transport_id, Some(7));
        assert_eq!(split(&["-t9", "shell"], &[]).transport_id, Some(9));
        assert_eq!(split(&["shell"], &[]).transport_id, None);
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_option_values_do_not_hide_json() {
        use std::os::unix::ffi::OsStringExt;
        let a = [
            OsString::from_vec(b"-H\xff".to_vec()),
            OsString::from("--json"),
            OsString::from("devices"),
        ];
        let s = split_json(&a, &|_| None, None);
        assert!(s.json);
        assert_eq!(s.args, [a[0].clone(), a[2].clone()]);
        assert_eq!(s.command, Some(1));
    }

    #[test]
    fn no_subcommand() {
        let s = split(&["--json"], &[]);
        assert!(s.json);
        assert!(s.args.is_empty());
        assert_eq!(s.command, None);
    }

    fn native(args: &[&str], env: &[(&str, &str)]) -> NativeShell {
        match run(args, env) {
            Plan::Shell(n) => n,
            other => panic!("expected shell, got {other:?}"),
        }
    }

    fn declined(args: &[&str], env: &[(&str, &str)]) {
        if let Plan::Decline(_) = run(args, env) {
            return;
        }
        panic!("expected decline: {:?}", run(args, env));
    }

    fn addr(s: &str) -> SocketAddr {
        s.parse().unwrap()
    }

    #[test]
    fn plain_shell_uses_default_server_and_any_device() {
        let n = native(&["shell", "true"], &[]);
        assert_eq!(n.server, addr("127.0.0.1:5037")); // kDefaultServerPort, commandline.cpp:1668
        assert_eq!(n.selector, Selector::Any);
        assert_eq!(n.command, "true");
        assert!(!n.stop_on_write_error);
    }

    #[test]
    fn multiple_args_are_joined_with_spaces_unescaped() {
        // commandline.cpp:797 "We don't escape here, just like ssh(1)"
        let n = native(&["shell", "echo", "a b", "c;d"], &[]);
        assert_eq!(n.command, "echo a b c;d");
    }

    #[test]
    fn device_selection() {
        assert_eq!(
            native(&["-s", "emu-1", "shell", "x"], &[]).selector,
            Selector::Serial("emu-1".into())
        );
        assert_eq!(native(&["-d", "shell", "x"], &[]).selector, Selector::Usb);
        assert_eq!(native(&["-e", "shell", "x"], &[]).selector, Selector::Local);
        // the later of -d/-e wins (plain assignment, commandline.cpp:1615-1618)
        assert_eq!(
            native(&["-d", "-e", "shell", "x"], &[]).selector,
            Selector::Local
        );
        assert_eq!(
            native(&["-t", "7", "shell", "x"], &[]).selector,
            Selector::TransportId(7)
        );
        // transport id beats serial, serial beats -d (adb_client.cpp:83-98)
        assert_eq!(
            native(&["-s", "a", "-t", "7", "shell", "x"], &[]).selector,
            Selector::TransportId(7)
        );
        assert_eq!(
            native(&["-d", "-s", "a", "shell", "x"], &[]).selector,
            Selector::Serial("a".into())
        );
    }

    #[test]
    fn android_serial_only_when_no_d_e_s() {
        // commandline.cpp:1702-1705
        let env = [("ANDROID_SERIAL", "env-ser")];
        assert_eq!(
            native(&["shell", "x"], &env).selector,
            Selector::Serial("env-ser".into())
        );
        assert_eq!(
            native(&["-s", "cli", "shell", "x"], &env).selector,
            Selector::Serial("cli".into())
        );
        assert_eq!(native(&["-d", "shell", "x"], &env).selector, Selector::Usb);
        assert_eq!(
            native(&["-e", "shell", "x"], &env).selector,
            Selector::Local
        );
        declined(&["shell", "x"], &[("ANDROID_SERIAL", "")]);
    }

    #[test]
    fn server_selection_precedence() {
        // -L > (-H/-P with env fallback for the other half) ; without -L/-H/-P: ADB_SERVER_SOCKET
        // > ANDROID_ADB_SERVER_ADDRESS/PORT > default (commandline.cpp:1654-1691)
        let sh = ["shell", "x"];
        let with = |pre: &[&str], env: &[(&str, &str)]| {
            let mut a: Vec<&str> = pre.to_vec();
            a.extend(sh);
            native(&a, env).server
        };
        assert_eq!(
            with(&[], &[("ANDROID_ADB_SERVER_PORT", "5144")]),
            addr("127.0.0.1:5144")
        );
        assert_eq!(
            with(
                &[],
                &[
                    ("ADB_SERVER_SOCKET", "tcp:127.0.0.1:5145"),
                    ("ANDROID_ADB_SERVER_PORT", "5144")
                ]
            ),
            addr("127.0.0.1:5145")
        );
        assert_eq!(
            with(&[], &[("ADB_SERVER_SOCKET", "tcp:5145")]),
            addr("127.0.0.1:5145")
        );
        assert_eq!(
            with(
                &["-L", "tcp:5146"],
                &[
                    ("ADB_SERVER_SOCKET", "tcp:5145"),
                    ("ANDROID_ADB_SERVER_PORT", "5144")
                ]
            ),
            addr("127.0.0.1:5146")
        );
        // -P ignores ADB_SERVER_SOCKET and keeps the env address
        assert_eq!(
            with(
                &["-P", "5147"],
                &[
                    ("ADB_SERVER_SOCKET", "tcp:5145"),
                    ("ANDROID_ADB_SERVER_PORT", "5144")
                ]
            ),
            addr("127.0.0.1:5147")
        );
        assert_eq!(with(&["-P5147"], &[]), addr("127.0.0.1:5147"));
        assert_eq!(
            with(&["-H", "127.0.0.1"], &[("ANDROID_ADB_SERVER_PORT", "5144")]),
            addr("127.0.0.1:5144")
        );
        assert_eq!(
            with(&["-Hlocalhost", "-P", "5148"], &[]),
            addr("127.0.0.1:5148")
        );
        assert_eq!(
            with(
                &[],
                &[
                    ("ANDROID_ADB_SERVER_ADDRESS", "127.0.0.1"),
                    ("ANDROID_ADB_SERVER_PORT", "5144")
                ]
            ),
            addr("127.0.0.1:5144")
        );
        // -H beats the address env; the port env still applies
        assert_eq!(
            with(
                &["-H", "127.0.0.1"],
                &[
                    ("ANDROID_ADB_SERVER_ADDRESS", "10.0.0.9"),
                    ("ANDROID_ADB_SERVER_PORT", "5144")
                ]
            ),
            addr("127.0.0.1:5144")
        );
        // empty port env means default (`strlen(server_port_str) > 0`, :1668)
        assert_eq!(
            with(&[], &[("ANDROID_ADB_SERVER_PORT", "")]),
            addr("127.0.0.1:5037")
        );
        // IPv4 and bracketed IPv6 literals
        assert_eq!(
            with(&["-L", "tcp:10.1.2.3:5555"], &[]),
            addr("10.1.2.3:5555")
        );
        assert_eq!(with(&["-L", "tcp:[::1]:5037"], &[]), addr("[::1]:5037"));
    }

    #[test]
    fn server_selection_forms_we_do_not_implement_decline() {
        let sh = ["shell", "x"];
        let d = |pre: &[&str], env: &[(&str, &str)]| {
            let mut a: Vec<&str> = pre.to_vec();
            a.extend(sh);
            declined(&a, env)
        };
        d(&["-L", "localfilesystem:/tmp/s"], &[]);
        d(&[], &[("ADB_SERVER_SOCKET", "localfilesystem:/tmp/s")]);
        d(&[], &[("ADB_SERVER_SOCKET", "")]);
        d(&["-L", "tcp:some.host.example:5037"], &[]); // name lookup / mDNS: stock's job
        d(&["-L", "tcp:10.0.0.1"], &[]); // no port -> stock's default 5555 rule
        d(&["-L", "tcp:0"], &[]);
        d(&["-L", "vsock:2:5037"], &[]);
        d(&["-L", "tcp:5037", "-P", "5038"], &[]); // stock: "-L is incompatible with -H or -P"
        d(&["-H", "example.org"], &[]);
        d(&[], &[("ANDROID_ADB_SERVER_PORT", "abc")]);
        d(&[], &[("ANDROID_ADB_SERVER_PORT", "0")]);
        d(&[], &[("ANDROID_ADB_SERVER_PORT", "65536")]);
        d(&["-P", "70000"], &[]);
        d(&["-L"], &[]);
        d(&["-P"], &[]);
    }

    #[test]
    fn unknown_or_unhandled_forms_decline() {
        declined(&[], &[]);
        declined(&["shell"], &[]); // interactive
        declined(&["shell", ""], &[]); // empty command
        declined(&["shell", "-t"], &[]);
        declined(&["shell", "-T", "ls"], &[]);
        declined(&["shell", "-x", "ls"], &[]);
        declined(&["shell", "-n", "ls"], &[]);
        declined(&["shell", "-e", "x", "ls"], &[]);
        declined(&["shell", "--", "ls"], &[]);
        declined(&["shell", "-l"], &[]);
        declined(&["-a", "shell", "ls"], &[]);
        declined(&["--json", "shell", "ls"], &[]);
        declined(&["--one-device", "x", "shell", "ls"], &[]);
        declined(&["-s"], &[]);
        declined(&["-s5555", "shell", "ls"], &[]); // stock's attached-digit form
        declined(&["-sfoo", "shell", "ls"], &[]);
        declined(&["-t", "x1", "shell", "ls"], &[]);
        declined(&["-t5", "shell", "ls"], &[]);
        declined(&["wait-for-device", "shell", "ls"], &[]);
        declined(&["server"], &[]);
    }

    fn exec(args: &[&str], env: &[(&str, &str)]) -> NativeExec {
        match run(args, env) {
            Plan::ExecOut(n) => n,
            other => panic!("expected exec-out, got {other:?}"),
        }
    }

    fn devices(args: &[&str], env: &[(&str, &str)]) -> NativeDevices {
        match run(args, env) {
            Plan::Devices(n) => n,
            other => panic!("expected devices, got {other:?}"),
        }
    }

    #[test]
    fn exec_out_builds_the_stock_service_string() {
        // commandline.cpp:1815-1821 and the capture bench/probes/captures/e
        let n = exec(
            &["-s", "emulator-5574", "exec-out", "echo", "a b", "c'd"],
            &[],
        );
        assert_eq!(n.service, "exec:echo 'a b' 'c'\\''d'");
        assert_eq!(n.selector, Selector::Serial("emulator-5574".into()));
        assert_eq!(n.server, addr("127.0.0.1:5037"));
        // no getopt after the command word: `-l` is just an argument
        assert_eq!(exec(&["exec-out", "ls", "-l"], &[]).service, "exec:ls '-l'");
        assert_eq!(exec(&["exec-out", "-x"], &[]).service, "exec:-x");
    }

    #[test]
    fn exec_out_uses_the_same_server_and_device_selection_as_shell() {
        let n = exec(
            &["-L", "tcp:5146", "-t", "7", "exec-out", "x"],
            &[("ANDROID_SERIAL", "ignored")],
        );
        assert_eq!(n.server, addr("127.0.0.1:5146"));
        assert_eq!(n.selector, Selector::TransportId(7));
        let e = [("ANDROID_SERIAL", "env-ser")];
        assert_eq!(
            exec(&["exec-out", "x"], &e).selector,
            Selector::Serial("env-ser".into())
        );
    }

    #[test]
    fn exec_out_forms_stock_rejects_or_we_do_not_implement_decline() {
        declined(&["exec-out"], &[]); // stock: "usage: adb exec-out command", exit 1
        declined(&["exec-out", ""], &[]); // `exec:` with nothing: leave to stock
        declined(&["exec-in", "cat"], &[]); // not implemented
        declined(&["exec-out", &"x".repeat(0x10000)], &[]);
    }

    #[test]
    fn devices_plain_and_long() {
        let n = devices(&["devices"], &[]);
        assert!(!n.long);
        assert_eq!(n.server, addr("127.0.0.1:5037"));
        assert!(devices(&["devices", "-l"], &[]).long);
        // device selectors do not matter for a host service, the server does
        let n = devices(
            &["-d", "-s", "x", "-P", "5147", "devices", "-l"],
            &[("ANDROID_ADB_SERVER_PORT", "5144")],
        );
        assert_eq!(n.server, addr("127.0.0.1:5147"));
        assert!(n.long);
    }

    #[test]
    fn devices_with_other_arguments_decline() {
        // stock: error_exit("adb devices [-l]") (commandline.cpp:1752-1758)
        declined(&["devices", "-x"], &[]);
        declined(&["devices", "-l", "x"], &[]);
        declined(&["devices", "x"], &[]);
        declined(&["devices", "-L"], &[]);
        declined(&["wait-for-device", "devices"], &[]);
    }

    #[test]
    fn later_arguments_of_the_command_are_not_option_parsed() {
        // getopt "+e:ntTx" stops at the first non-option (commandline.cpp:721)
        let n = native(&["shell", "ls", "-l", "-t"], &[]);
        assert_eq!(n.command, "ls -l -t");
    }

    #[test]
    fn exit_on_write_error_flag() {
        assert!(native(&["--exit-on-write-error", "shell", "ls"], &[]).stop_on_write_error);
    }

    #[test]
    fn transport_id_zero_means_unset() {
        // `if (__adb_transport_id)` (adb_client.cpp:83): 0 falls through to the other selectors
        assert_eq!(
            native(&["-t", "0", "shell", "x"], &[]).selector,
            Selector::Any
        );
    }

    #[test]
    fn non_utf8_command_declines() {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let a = vec![
                OsString::from("shell"),
                OsString::from_vec(vec![0xff, 0xfe]),
            ];
            assert!(matches!(plan(&a, &|_| None), Plan::Decline(_)));
        }
    }

    #[test]
    fn overlong_command_declines() {
        let long = "x".repeat(0x10000);
        declined(&["shell", &long], &[]);
    }

    #[test]
    fn timeout_is_found_stripped_and_never_reaches_stock() {
        for (args, want) in [
            (vec!["--timeout", "500", "shell", "true"], 500),
            (vec!["--timeout=500", "shell", "true"], 500),
            (
                vec!["-s", "x", "--timeout", "500", "--json", "shell", "true"],
                500,
            ),
        ] {
            let s = split(&args, &[]);
            assert_eq!(s.timeout_ms, Some(want), "{args:?}");
            assert_eq!(s.timeout_error, None);
            assert!(
                !strs(&s)
                    .iter()
                    .any(|a| a.starts_with("--timeout") || *a == "500")
            );
            assert_eq!(strs(&s).last(), Some(&"true"));
        }
        // after the subcommand it is the command's own argument
        let s = split(&["shell", "ls", "--timeout", "5"], &[]);
        assert_eq!(s.timeout_ms, None);
        assert_eq!(strs(&s), ["shell", "ls", "--timeout", "5"]);
        // as the value of -s it is a serial
        let s = split(&["-s", "--timeout", "shell", "true"], &[]);
        assert_eq!(s.timeout_ms, None);
        assert_eq!(s.serial.as_deref(), Some("--timeout"));
    }

    #[test]
    fn idle_timeout_is_found_stripped_and_defaults_to_60_s_in_json_only() {
        let s = split(&["--idle-timeout", "5", "exec-out", "x"], &[]);
        assert_eq!(s.idle_timeout_s, Some(5));
        assert_eq!(strs(&s), ["exec-out", "x"]);
        let s = split(&["--idle-timeout=7", "--json", "shell", "x"], &[]);
        assert_eq!(s.idle_timeout_s, Some(7));
        assert_eq!(strs(&s), ["shell", "x"]);
        // after the subcommand it is the command's own argument
        let s = split(&["shell", "--idle-timeout", "5"], &[]);
        assert_eq!(s.idle_timeout_s, None);
        assert_eq!(strs(&s), ["shell", "--idle-timeout", "5"]);
        let limit = |a: &[&str]| split(a, &[]).idle();
        let secs = |n| Some(std::time::Duration::from_secs(n));
        // plain: stock, no default; explicit flag; 0 = off
        assert_eq!(limit(&["exec-out", "x"]).limit, None);
        assert_eq!(limit(&["--idle-timeout", "9", "exec-out"]).limit, secs(9));
        assert!(limit(&["--idle-timeout", "9", "exec-out"]).explicit);
        // JSON: 60 s unless overridden; 0 turns it off
        let j = limit(&["--json", "exec-out", "x"]);
        assert_eq!((j.limit, j.explicit), (secs(60), false));
        assert_eq!(
            limit(&["--json", "--idle-timeout", "9", "x"]).limit,
            secs(9)
        );
        let off = limit(&["--json", "--idle-timeout", "0", "x"]);
        assert_eq!((off.limit, off.explicit), (None, false));
        assert_eq!(limit(&["--idle-timeout", "0", "x"]).limit, None);
    }

    #[test]
    fn a_bad_idle_timeout_value_is_a_usage_error() {
        for a in [
            vec!["--idle-timeout", "abc", "x"],
            vec!["--idle-timeout", "-1", "x"],
            vec!["--idle-timeout", "1.5", "x"],
            vec!["--idle-timeout=", "x"],
            vec!["--idle-timeout"],
            vec!["--idle-timeout", "99999999999", "x"],
            vec!["--idle-timeout", "1", "--idle-timeout=2", "x"],
        ] {
            let s = split(&a, &[]);
            assert!(s.idle_error.is_some(), "{a:?}");
        }
    }

    #[test]
    fn a_bad_timeout_value_is_a_usage_error_not_silently_unbounded() {
        for args in [
            vec!["--timeout", "shell", "true"],
            vec!["--timeout=abc", "shell", "true"],
            vec!["--timeout", "0", "shell", "true"],
            vec!["--timeout="],
            vec!["--timeout"],
            vec!["--timeout", "-5", "shell"],
            vec!["--timeout", "99999999999999999999", "shell"],
            vec!["--timeout", "99999999999", "shell"],
        ] {
            let s = split(&args, &[]);
            assert_eq!(s.timeout_ms, None, "{args:?}");
            assert!(s.timeout_error.is_some(), "{args:?}");
        }
    }

    #[test]
    fn adb2_timeout_ms_is_the_env_form_and_the_flag_wins() {
        assert_eq!(
            split(&["shell"], &[("ADB2_TIMEOUT_MS", "250")]).timeout_ms,
            Some(250)
        );
        let s = split(&["--timeout", "9", "shell"], &[("ADB2_TIMEOUT_MS", "250")]);
        assert_eq!(s.timeout_ms, Some(9));
        // a bad env value is as loud as a bad flag
        assert!(
            split(&["shell"], &[("ADB2_TIMEOUT_MS", "x")])
                .timeout_error
                .is_some()
        );
        // empty counts as unset
        let s = split(&["shell"], &[("ADB2_TIMEOUT_MS", "")]);
        assert_eq!((s.timeout_ms, s.timeout_error), (None, None));
    }

    #[test]
    fn adb2_timeout_ms_is_ignored_when_installed_as_adb() {
        let a: Vec<OsString> = vec!["shell".into()];
        let env = |k: &str| (k == "ADB2_TIMEOUT_MS").then(|| OsString::from("250"));
        let s = split_json(&a, &env, Some(std::ffi::OsStr::new("/usr/bin/adb")));
        assert_eq!(s.timeout_ms, None);
        // the flag still works there
        let a: Vec<OsString> = vec!["--timeout=7".into(), "shell".into()];
        assert_eq!(
            split_json(&a, &env, Some(std::ffi::OsStr::new("adb"))).timeout_ms,
            Some(7)
        );
    }

    #[test]
    fn the_env_timeout_is_marked_as_such() {
        assert!(split(&["shell"], &[("ADB2_TIMEOUT_MS", "250")]).timeout_from_env);
        assert!(
            !split(&["--timeout", "9", "shell"], &[("ADB2_TIMEOUT_MS", "250")]).timeout_from_env
        );
        assert!(!split(&["shell"], &[]).timeout_from_env);
    }
}

#[cfg(test)]
mod review_walkers_agree {
    use super::*;
    /// Reference model of stock's global-option loop, client/commandline.cpp:1569-1650
    /// (android-17.0.0_r2). Returns (index of the command word, serial, transport id, -P value), or
    /// None when stock error_exit()s.
    type Model = (usize, Option<String>, u64, Option<String>, Option<String>);
    fn stock(argv: &[&str]) -> Option<Model> {
        let (mut serial, mut tid, mut port) = (None, 0u64, None);
        let mut ud: Option<&str> = None;
        let mut i = 0;
        while i < argv.len() {
            let a = argv[i];
            let rem = argv.len() - i;
            match a {
                "-d" | "-e" => ud = Some(a),
                "server" | "nodaemon" | "fork-server" | "-a" | "--exit-on-write-error" => {}
                "--reply-fd" | "--one-device" | "-L" => {
                    if rem < 2 {
                        return None;
                    }
                    i += 1;
                }
                _ if a.starts_with("-s") => {
                    if a.as_bytes().get(2).is_some_and(u8::is_ascii_digit) {
                        serial = Some(a[2..].to_string());
                    } else {
                        if rem < 2 || a.len() != 2 {
                            return None;
                        }
                        serial = Some(argv[i + 1].to_string());
                        i += 1;
                    }
                }
                _ if a.starts_with("-t") => {
                    let id = if a.as_bytes().get(2).is_some_and(u8::is_ascii_digit) {
                        &a[2..]
                    } else {
                        if rem < 2 || a.len() != 2 {
                            return None;
                        }
                        i += 1;
                        argv[i]
                    };
                    tid = id.parse().ok()?;
                }
                _ if a.starts_with("-H") => {
                    if a.len() == 2 {
                        if rem < 2 {
                            return None;
                        }
                        i += 1;
                    }
                }
                _ if a.starts_with("-P") => {
                    if a.len() == 2 {
                        if rem < 2 {
                            return None;
                        }
                        i += 1;
                        port = Some(argv[i].to_string());
                    } else {
                        port = Some(a[2..].to_string());
                    }
                }
                _ => break,
            }
            i += 1;
        }
        Some((i, serial, tid, port, ud.map(String::from)))
    }

    /// Exhaustive over a vocabulary: every prefix of <= 3 tokens before `serve --stdio`, after
    /// split_json strips --json/--via/--timeout. Bucket A (the bug class): parse_globals says Ok
    /// but names another command word, or picks another device/server than stock would.
    /// Bucket B: parse_globals refuses (usage 2) what stock accepts; counted per reason.
    #[test]
    fn parse_globals_matches_stock_where_it_accepts() {
        let vocab = [
            "-s",
            "SER",
            "-t",
            "3",
            "-t3",
            "-s5555",
            "-d",
            "-e",
            "-a",
            "-P",
            "5180",
            "-P5180",
            "-L",
            "tcp:5180",
            "--one-device",
            "--reply-fd",
            "server",
            "nodaemon",
            "fork-server",
            "--exit-on-write-error",
            "--json",
            "--via",
            "stock",
        ];
        let n = vocab.len();
        let (mut a_bucket, mut b_bucket) = (Vec::new(), std::collections::BTreeMap::new());
        for tail in [&["serve", "--stdio"][..], &["agent", "getprop", "a"][..]] {
            for len in 0..=3usize {
                for k in 0..n.pow(len as u32) {
                    let mut x = k;
                    let mut argv: Vec<&str> = (0..len)
                        .map(|_| {
                            let t = vocab[x % n];
                            x /= n;
                            t
                        })
                        .collect();
                    argv.extend(tail);
                    let os: Vec<OsString> = argv.iter().map(OsString::from).collect();
                    let sp = split_json(&os, &|_| None, None);
                    let Some(word) = sp.word() else { continue };
                    if word != tail[0] {
                        continue;
                    }
                    let strs: Vec<&str> = sp.args.iter().map(|a| a.to_str().unwrap()).collect();
                    let Some((ci, s_serial, s_tid, s_port, s_ud)) = stock(&strs) else {
                        continue;
                    };
                    if s_port
                        .as_deref()
                        .is_some_and(|p| p.parse::<u16>().map_or(true, |p| p == 0))
                    {
                        continue;
                    } // stock error_exit
                    let lpos: Vec<usize> = (0..ci).filter(|&j| strs[j] == "-L").collect();
                    if lpos.iter().any(|&j| strs.get(j + 1) != Some(&"tcp:5180")) {
                        continue;
                    }
                    if !lpos.is_empty()
                        && (s_port.is_some() || strs[..ci].iter().any(|t| t.starts_with("-H")))
                    {
                        continue;
                    } // stock: -L with -P/-H errors
                    if strs.get(ci) != Some(&word) {
                        continue;
                    } // stock itself would not run `word`
                    match parse_globals(&strs, &|_| None) {
                        Ok(g) if g.command != Some(word) => {
                            // serve/agent refuse this (usage 2): never a silent other command
                            assert!(
                                strs[..ci].iter().any(|t| [
                                    "server",
                                    "nodaemon",
                                    "fork-server",
                                    "--one-device",
                                    "--reply-fd"
                                ]
                                .contains(t)),
                                "{argv:?}"
                            );
                        }
                        Ok(g) => {
                            let want_sel = if s_tid != 0 {
                                Selector::TransportId(s_tid)
                            } else if let Some(s) = &s_serial {
                                Selector::Serial(s.clone())
                            } else if s_ud.as_deref() == Some("-d") {
                                Selector::Usb
                            } else if s_ud.as_deref() == Some("-e") {
                                Selector::Local
                            } else {
                                Selector::Any
                            };
                            let want_port: u16 =
                                s_port.as_deref().map_or(5037, |p| p.parse().unwrap());
                            let want_port = if strs[..ci].contains(&"-L") {
                                5180
                            } else {
                                want_port
                            };
                            if g.command != Some(word)
                                || g.selector != want_sel
                                || g.server.as_ref().map(|s| s.port()) != Ok(want_port)
                            {
                                a_bucket.push(format!("{argv:?}: adb2 cmd={:?} sel={:?} port={} | stock sel={want_sel:?} port={want_port}", g.command, g.selector, g.server.as_ref().map_or(0, |s| s.port())));
                            }
                        }
                        Err(e) => *b_bucket.entry(e).or_insert(0usize) += 1,
                    }
                }
            }
        }
        let modal = |s: &String| {
            [
                "server",
                "nodaemon",
                "fork-server",
                "--one-device",
                "--reply-fd",
            ]
            .iter()
            .any(|t| {
                s.split(": adb2")
                    .next()
                    .unwrap()
                    .contains(&format!("\"{t}\""))
            })
        };
        eprintln!(
            "bucket A with a server-mode token or --one-device/--reply-fd: {}; without: {}",
            a_bucket.iter().filter(|s| modal(s)).count(),
            a_bucket.iter().filter(|s| !modal(s)).count()
        );
        for s in a_bucket.iter().filter(|s| !modal(s)).take(5) {
            eprintln!("  NON-MODAL: {s}");
        }
        eprintln!("bucket B (usage refusals of argv stock accepts): {b_bucket:?}");
        let mut by_shape = a_bucket.clone();
        by_shape.sort_by_key(|s| s.len());
        // refusals of what stock accepts (bucket B) are safe, only silent disagreement fails
        assert!(
            a_bucket.is_empty(),
            "{} argv where adb2 runs another command/device/server than stock, shortest:\n{}",
            a_bucket.len(),
            by_shape
                .iter()
                .take(8)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}
