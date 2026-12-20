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

pub fn plan(args: &[OsString], env: &dyn Fn(&str) -> Option<OsString>) -> Plan {
    let env_str = |k: &str| -> Result<Option<String>, ()> {
        match env(k) {
            None => Ok(None),
            Some(v) => v.into_string().map(Some).map_err(|_| ()),
        }
    };
    let Some(args) = args
        .iter()
        .map(|a| a.to_str())
        .collect::<Option<Vec<&str>>>()
    else {
        return decline("non-UTF-8 argument");
    };
    // JSON mode (ADR-0003) is not native yet: let the existing path handle it.
    if env("ADB2_JSON").is_some_and(|v| !v.is_empty()) {
        return decline("ADB2_JSON set");
    }

    let (mut serial, mut transport_id, mut usb_local): (Option<&str>, u64, Selector) =
        (None, 0, Selector::Any);
    let (mut host, mut port, mut socket): (Option<&str>, Option<&str>, Option<&str>) =
        (None, None, None);
    let mut stop_on_write_error = false;

    let mut i = 0;
    while i < args.len() {
        let a = args[i];
        match a {
            "-d" => usb_local = Selector::Usb,
            "-e" => usb_local = Selector::Local,
            "--exit-on-write-error" => stop_on_write_error = true,
            "-L" => {
                i += 1;
                match args.get(i) {
                    Some(v) => socket = Some(v),
                    None => return decline("-L without argument"),
                }
            }
            _ if a.starts_with("-s") => {
                // `-s5555` (attached digit) is stock's own special form: leave it to stock.
                if a != "-s" {
                    return decline("attached -s value");
                }
                i += 1;
                match args.get(i) {
                    Some(v) => serial = Some(v),
                    None => return decline("-s without argument"),
                }
            }
            _ if a.starts_with("-t") => {
                if a != "-t" {
                    return decline("attached -t value");
                }
                i += 1;
                let Some(v) = args.get(i) else {
                    return decline("-t without argument");
                };
                if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
                    return decline("bad transport id");
                }
                let Ok(id) = v.parse::<u64>() else {
                    return decline("bad transport id");
                };
                transport_id = id;
            }
            _ if a.starts_with("-H") => match flag_value(&args, &mut i, true) {
                Some(v) => host = Some(v),
                None => return decline("-H without argument"),
            },
            _ if a.starts_with("-P") => match flag_value(&args, &mut i, true) {
                Some(v) => port = Some(v),
                None => return decline("-P without argument"),
            },
            _ => break,
        }
        i += 1;
    }

    // Server: commandline.cpp:1654-1691.
    if (host.is_some() || port.is_some()) && socket.is_some() {
        return decline("-L with -H/-P");
    }
    let mut socket_env: Option<String> = None;
    if host.is_none() && port.is_none() && socket.is_none() {
        match env_str("ADB_SERVER_SOCKET") {
            Ok(v) => socket_env = v,
            Err(()) => return decline("non-UTF-8 ADB_SERVER_SOCKET"),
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
                    Err(()) => return decline("non-UTF-8 ANDROID_ADB_SERVER_ADDRESS"),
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
                    Err(()) => return decline("non-UTF-8 ANDROID_ADB_SERVER_PORT"),
                },
            };
            let port = match port_str.filter(|p| !p.is_empty()) {
                None => DEFAULT_SERVER_PORT,
                Some(p) => match p.parse::<u16>() {
                    Ok(n) if n != 0 && p.bytes().all(|b| b.is_ascii_digit()) => n,
                    _ => return decline("bad server port"),
                },
            };
            match host {
                Some(h) => format!("tcp:{h}:{port}"),
                None => format!("tcp:{port}"),
            }
        }
    };
    let Some(server) = parse_tcp_spec(&spec) else {
        return decline("server socket spec not handled natively");
    };

    // Device: commandline.cpp:1702-1705, adb_client.cpp:83-98.
    let env_serial;
    if matches!(usb_local, Selector::Any) && serial.is_none() {
        match env_str("ANDROID_SERIAL") {
            Ok(v) => {
                env_serial = v;
                serial = env_serial.as_deref();
            }
            Err(()) => return decline("non-UTF-8 ANDROID_SERIAL"),
        }
    }
    let selector = if transport_id != 0 {
        Selector::TransportId(transport_id)
    } else if let Some(s) = serial {
        if s.is_empty() {
            return decline("empty serial");
        }
        Selector::Serial(s.to_owned())
    } else {
        usb_local
    };

    // Command.
    let rest = args.get(i + 1..).unwrap_or(&[]);
    match args.get(i).copied() {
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
        declined(&["shell", "ls"], &[("ADB2_JSON", "1")]);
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
        declined(&["exec-out", "x"], &[("ADB2_JSON", "1")]);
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
        declined(&["devices"], &[("ADB2_JSON", "1")]);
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
}
