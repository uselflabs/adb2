#![cfg(unix)]
//! `--idle-timeout <s>` (#124, founder's option A): a no-progress timer on open native streams
//! (exec-out, shell). JSON mode has a 60 s default (unit-tested in opts.rs, it cannot be waited
//! for here); plain mode has none and stays stock's wait-forever unless the flag is given. On
//! expiry the socket is shut down and stock never takes over mid-stream (a tripwire stock proves
//! it). Wire bytes follow `bench/probes/captures` as in timeout.rs.

#[path = "../../adb2-core/tests/fake_server.rs"]
mod fake_server;

use fake_server::*;
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const FEATURES_REQ: &[u8] = b"0022host-serial:emulator-5572:features";
const FEATURES_OK: &[u8] = b"OKAY0015shell_v2,cmd,stat_v2,abb";
const TPORT_REQ: &[u8] = b"001fhost:tport:serial:emulator-5572";
const TPORT_OK: &[u8] = b"OKAY\x01\0\0\0\0\0\0\0";
const CLOSE: &[u8] = b"\x04\0\0\0\0";
const SERIAL: &str = "emulator-5572";
/// Far above the 1 s idle limit, far below the fake's 4 s sleep.
const BOUND: Duration = Duration::from_millis(3000);

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
impl std::ops::Deref for Tmp {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}
fn tempdir(name: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("adb2-idle-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

/// A stock that must never run: it leaves a marker.
fn tripwire(dir: &Path) -> PathBuf {
    let marker = dir.join("stock-ran");
    let p = dir.join("adb");
    std::fs::write(
        &p,
        format!("#!/bin/sh\ntouch {}\nexit 9\n", marker.display()),
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    marker
}

/// A loopback port nothing listens on, the default server of every spawn here: a command that
/// reaches a server by mistake (a regressed refusal) must never fall back to the shared server on
/// 5037. Tests that need a live fake pass `-P`.
fn closed_port() -> &'static str {
    static PORT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PORT.get_or_init(dead_port)
}

fn run(args: &[&str], stock_dir: &Path) -> (Output, Duration) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
    c.args(args)
        .env_remove("ADB_SERVER_SOCKET")
        .env_remove("ANDROID_ADB_SERVER_ADDRESS")
        .env("ANDROID_ADB_SERVER_PORT", closed_port())
        .env_remove("ANDROID_SERIAL")
        .env_remove("ADB2_JSON")
        .env_remove("ADB2_TIMEOUT_MS")
        .env_remove("ADB2_STOCK_ADB")
        .env("HOME", "/nonexistent-home")
        .env_remove("ANDROID_HOME")
        .env_remove("ANDROID_SDK_ROOT")
        .env_remove("ADB2_VIA_LOG")
        .env("PATH", format!("{}:/bin:/usr/bin", stock_dir.display()))
        .env("TERM", "xterm")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let t = Instant::now();
    let o = c.output().unwrap();
    (o, t.elapsed())
}

fn svc(s: &str) -> Vec<u8> {
    format!("{:04x}{s}", s.len()).into_bytes()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn envelope(o: &Output) -> Value {
    assert!(o.stderr.is_empty(), "stderr: {}", stderr(o));
    serde_json::from_slice(&o.stdout[..o.stdout.len() - 1]).expect("one object")
}

/// exec: some output, then `then`.
fn exec_fake(then: Vec<Step>) -> Fake {
    let mut s = vec![
        expect(TPORT_REQ),
        send(TPORT_OK),
        expect(&svc("exec:sleep '30'")),
        send(b"OKAY"),
        send(b"partial"),
    ];
    s.extend(then);
    Fake::start_v(vec![s])
}

fn shell_fake(then: Vec<Step>) -> Fake {
    let mut s = vec![
        expect(TPORT_REQ),
        send(TPORT_OK),
        expect(&svc("shell,v2,TERM=xterm,raw:sleep 30")),
        send(b"OKAY"),
        expect(CLOSE),
        send(b"\x01\x05\0\0\0part\n"),
    ];
    s.extend(then);
    Fake::start_v(vec![vec![expect(FEATURES_REQ), send(FEATURES_OK)], s])
}

fn args<'a>(port: &'a str, pre: &[&'a str], cmd: &[&'a str]) -> Vec<&'a str> {
    let mut v: Vec<&str> = pre.to_vec();
    v.extend(["-P", port, "-s", SERIAL]);
    v.extend(cmd);
    v
}

#[test]
fn json_exec_out_idle_timeout_is_typed_with_phase_idle_ms_and_bytes() {
    let t = tempdir("jx");
    let marker = tripwire(&t);
    let f = exec_fake(vec![Step::Sleep(4000)]);
    let port = f.addr.port().to_string();
    let (o, took) = run(
        &args(
            &port,
            &["--json", "--idle-timeout", "1"],
            &["exec-out", "sleep", "30"],
        ),
        &t,
    );
    assert!(
        took >= Duration::from_millis(900) && took < BOUND,
        "{took:?}"
    );
    assert_eq!(o.status.code(), Some(30));
    let v = envelope(&o);
    assert_eq!(v["error"]["kind"], "timeout");
    assert_eq!(v["phase"], "stream");
    assert_eq!(v["idle_ms"], 1000);
    assert_eq!(v["bytes_received"], 7);
    assert_eq!(v["stdout"], "partial");
    assert_eq!(v["truncated"], true);
    assert!(!marker.exists(), "stock took over mid-stream");
    assert_eq!(*f.errors.lock().unwrap(), Vec::<String>::new());
}

#[test]
fn json_shell_idle_timeout_is_typed_and_keeps_the_partial_output() {
    let t = tempdir("js");
    let marker = tripwire(&t);
    let f = shell_fake(vec![Step::Sleep(4000)]);
    let port = f.addr.port().to_string();
    let (o, took) = run(
        &args(
            &port,
            &["--json", "--idle-timeout=1"],
            &["shell", "sleep 30"],
        ),
        &t,
    );
    assert!(took < BOUND, "{took:?}");
    assert_eq!(o.status.code(), Some(30));
    let v = envelope(&o);
    assert_eq!(v["error"]["kind"], "timeout");
    assert_eq!(v["phase"], "stream");
    assert_eq!(v["idle_ms"], 1000);
    // decoded payload ("part\n"), not the 10 raw packet bytes
    assert_eq!(v["bytes_received"], 5);
    assert_eq!(v["stdout"], "part\n");
    assert!(!marker.exists());
}

#[test]
fn plain_exec_out_with_the_flag_exits_124_and_keeps_what_was_written() {
    let t = tempdir("px");
    let marker = tripwire(&t);
    let f = exec_fake(vec![Step::Sleep(4000)]);
    let port = f.addr.port().to_string();
    let (o, took) = run(
        &args(
            &port,
            &["--idle-timeout", "1"],
            &["exec-out", "sleep", "30"],
        ),
        &t,
    );
    assert!(
        took >= Duration::from_millis(900) && took < BOUND,
        "{took:?}"
    );
    assert_eq!(o.status.code(), Some(124));
    assert_eq!(o.stdout, b"partial");
    assert_eq!(stderr(&o), "adb2: timed out: no data for 1 s\n");
    assert!(!marker.exists());
}

#[test]
fn plain_shell_with_the_flag_exits_124() {
    let t = tempdir("ps");
    let marker = tripwire(&t);
    let f = shell_fake(vec![Step::Sleep(4000)]);
    let port = f.addr.port().to_string();
    let (o, took) = run(
        &args(&port, &["--idle-timeout", "1"], &["shell", "sleep 30"]),
        &t,
    );
    assert!(took < BOUND, "{took:?}");
    assert_eq!(o.status.code(), Some(124));
    assert_eq!(o.stdout, b"part\n");
    assert_eq!(stderr(&o), "adb2: timed out: no data for 1 s\n");
    assert!(!marker.exists());
}

#[test]
fn plain_mode_without_the_flag_waits_as_long_as_stock_does() {
    // silent for 2.2 s, longer than the flag's 1 s limit in the tests above: no default in plain mode
    let t = tempdir("pnone");
    let f = exec_fake(vec![Step::Sleep(2200), send(b"-late")]);
    let port = f.addr.port().to_string();
    let (o, took) = run(&args(&port, &[], &["exec-out", "sleep", "30"]), &t);
    assert!(took >= Duration::from_millis(2100), "{took:?}");
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(o.stdout, b"partial-late");
    assert_eq!(stderr(&o), "");
}

#[test]
fn a_stream_that_keeps_moving_is_not_idle_and_zero_turns_the_limit_off() {
    let t = tempdir("move");
    let f = exec_fake(vec![
        Step::Sleep(700),
        send(b"-a"),
        Step::Sleep(700),
        send(b"-b"),
    ]);
    let port = f.addr.port().to_string();
    let (o, _) = run(
        &args(
            &port,
            &["--idle-timeout", "1"],
            &["exec-out", "sleep", "30"],
        ),
        &t,
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(o.stdout, b"partial-a-b");
    let t = tempdir("zero");
    let f = exec_fake(vec![Step::Sleep(1500), send(b"-z")]);
    let port = f.addr.port().to_string();
    let (o, _) = run(
        &args(
            &port,
            &["--idle-timeout", "0"],
            &["exec-out", "sleep", "30"],
        ),
        &t,
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(o.stdout, b"partial-z");
}

#[test]
fn a_bad_idle_timeout_is_a_usage_error_in_both_modes() {
    let t = tempdir("bad");
    for v in ["abc", "-1", "", "1.5"] {
        let (o, _) = run(&["--idle-timeout", v, "exec-out", "true"], &t);
        assert_eq!(o.status.code(), Some(2), "{v}");
        assert!(
            stderr(&o).starts_with("adb2: --idle-timeout"),
            "{}",
            stderr(&o)
        );
        let (o, _) = run(&["--json", "--idle-timeout", v, "exec-out", "true"], &t);
        assert_eq!(o.status.code(), Some(2), "{v}");
        assert_eq!(envelope(&o)["error"]["kind"], "usage");
    }
    let (o, _) = run(
        &[
            "--idle-timeout",
            "1",
            "--idle-timeout",
            "2",
            "exec-out",
            "x",
        ],
        &t,
    );
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn the_flag_on_a_command_with_no_native_stream_is_refused_not_silently_ignored() {
    let t = tempdir("refuse");
    let marker = tripwire(&t);
    let (o, _) = run(&["--idle-timeout", "5", "logcat"], &t);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("--idle-timeout"), "{}", stderr(&o));
    let (o, _) = run(&["--json", "--idle-timeout", "5", "pull", "/a", "/b"], &t);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(envelope(&o)["error"]["kind"], "usage");
    assert!(!marker.exists());
}

/// An upload through shell stdin is progress even though the device prints nothing until stdin
/// closes (`cat > f`): stdin moves every 400 ms for 2 s under a 1 s idle limit (review of #155).
#[test]
fn stdin_that_keeps_flowing_is_not_idle() {
    use std::io::Write as _;
    let t = tempdir("stdin");
    let pkt = b"\x00\x01\0\0\0a";
    let mut s = vec![
        expect(TPORT_REQ),
        send(TPORT_OK),
        expect(&svc("shell,v2,TERM=xterm,raw:cat > /dev/null")),
        send(b"OKAY"),
    ];
    for _ in 0..5 {
        s.push(expect(pkt));
    }
    s.extend([
        expect(CLOSE),
        send(b"\x01\x05\0\0\0done\n"),
        send(b"\x03\x01\0\0\0\0"),
    ]);
    let f = Fake::start_v(vec![vec![expect(FEATURES_REQ), send(FEATURES_OK)], s]);
    let port = f.addr.port().to_string();
    let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
    c.args(args(
        &port,
        &["--idle-timeout", "1"],
        &["shell", "cat > /dev/null"],
    ))
    .env("ANDROID_ADB_SERVER_PORT", closed_port())
    .env_remove("ADB2_JSON")
    .env_remove("ANDROID_SERIAL")
    .env("PATH", format!("{}:/bin:/usr/bin", t.display()))
    .env("TERM", "xterm")
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = c.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(400));
        if stdin.write_all(b"a").and_then(|()| stdin.flush()).is_err() {
            break;
        }
    }
    drop(stdin);
    let o = child.wait_with_output().unwrap();
    assert_eq!(o.status.code(), Some(0), "stderr: {}", stderr(&o));
    assert_eq!(o.stdout, b"done\n");
}

/// One rule on every route that has no native stream timer (review of #155, F2): an explicit
/// limit is a usage error and never reaches stock or a resident agent; `0` stays accepted.
#[test]
fn an_explicit_limit_is_refused_on_every_route_that_cannot_enforce_it() {
    let t = tempdir("every");
    let marker = tripwire(&t);
    for cmd in [
        &["devices"][..],
        &["-s", SERIAL, "agent", "status"],
        &["-s", SERIAL, "agent", "getprop", "ro.x"],
        &["serve", "--stdio"],
        &["logcat", "-d"],
        &["--via", "stock", "-s", SERIAL, "exec-out", "ls"],
    ] {
        let mut a = vec!["--idle-timeout", "5"];
        a.extend(cmd);
        let (o, _) = run(&a, &t);
        assert_eq!(o.status.code(), Some(2), "{cmd:?}: {}", stderr(&o));
        assert!(stderr(&o).contains("--idle-timeout"), "{cmd:?}");
        let mut a = vec!["--json", "--idle-timeout", "5"];
        a.extend(cmd);
        let (o, _) = run(&a, &t);
        assert_eq!(o.status.code(), Some(2), "{cmd:?}");
        let v = envelope(&o);
        assert_eq!(v["error"]["kind"], "usage", "{cmd:?}");
        // the op is the command the caller typed, not a recipe it would have run through
        assert_eq!(
            v["op"],
            cmd.iter()
                .find(|w| !w.starts_with('-') && **w != SERIAL && **w != "stock")
                .map_or("", |w| w),
            "{cmd:?}"
        );
    }
    assert!(!marker.exists(), "stock ran");
    // 0 is accepted on every route: it reaches stock (the tripwire, exit 9)
    let (o, _) = run(&["--idle-timeout", "0", "devices"], &t);
    assert_ne!(o.status.code(), Some(2), "{}", stderr(&o));
}

fn fail(msg: &str) -> Vec<u8> {
    format!("FAIL{:04x}{msg}", msg.len()).into_bytes()
}

/// A port nothing listens on: the server is down.
fn dead_port() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port().to_string()
}

/// Native declines at runtime before the stream opens (no `shell_v2`, server down): an explicit
/// limit is refused (status 2, a `usage` envelope with no `via` and no `serial`, as a static
/// refusal), never run unbounded through stock; the JSON default hands over and says so in
/// `fallback_reason` (review N2, L1, L2 of #155).
#[test]
fn a_runtime_decline_refuses_an_explicit_limit_and_names_the_default_hand_over() {
    let t = tempdir("nov2");
    let marker = tripwire(&t);
    let no_v2 = || {
        let f = Fake::start_v(vec![vec![
            expect(FEATURES_REQ),
            send(b"OKAY000fcmd,stat_v2,abb"),
        ]]);
        let port = f.addr.port().to_string();
        (Some(f), port)
    };
    let down = || (None, dead_port());
    // (what declines, command)
    type Setup<'a> = &'a dyn Fn() -> (Option<Fake>, String);
    let cases: [(&str, Setup, &[&str]); 3] = [
        ("shell without shell_v2", &no_v2, &["shell", "ls"]),
        ("shell, server down", &down, &["shell", "ls"]),
        ("exec-out, server down", &down, &["exec-out", "ls"]),
    ];
    for (name, mk, cmd) in cases {
        let (_f, port) = mk();
        let (o, _) = run(&args(&port, &["--idle-timeout", "5"], cmd), &t);
        assert_eq!(o.status.code(), Some(2), "{name}: {}", stderr(&o));
        assert!(
            stderr(&o).starts_with(
                "adb2: --idle-timeout cannot be enforced: the native path did not serve this command ("
            ) && stderr(&o).ends_with(
                ") and stock adb has no idle timer; use --timeout <ms> or --idle-timeout 0\n"
            ),
            "{name}: {}",
            stderr(&o)
        );
        let (_f, port) = mk();
        let (o, _) = run(&args(&port, &["--json", "--idle-timeout", "5"], cmd), &t);
        assert_eq!(o.status.code(), Some(2), "{name}");
        let v = envelope(&o);
        assert_eq!(v["error"]["kind"], "usage", "{name}");
        assert!(
            v["error"]["message"]
                .as_str()
                .unwrap()
                .contains("cannot be enforced")
        );
        // nothing ran: like the static refusal there is no `via` and no `serial`
        assert!(
            v.get("via").is_none() && v.get("serial").is_none(),
            "{name}: {v}"
        );
        assert!(!marker.exists(), "{name}: stock ran with an explicit limit");
        // no explicit flag: stock takes the command, and the envelope says the 60 s limit was not applied
        let (_f, port) = mk();
        let (o, _) = run(&args(&port, &["--json"], cmd), &t);
        let v: Value = serde_json::from_slice(&o.stdout).unwrap();
        assert_eq!(v["via"], "stock-adb", "{name}");
        assert!(
            v["fallback_reason"]
                .as_str()
                .is_some_and(|r| r.contains("idle")),
            "{name}: {v}"
        );
        let _ = std::fs::remove_file(&marker);
        // `--idle-timeout 0` keeps handing over silently
        let (_f, port) = mk();
        let (o, _) = run(&args(&port, &["--idle-timeout", "0"], cmd), &t);
        assert_eq!(o.status.code(), Some(9), "{name}");
        let _ = std::fs::remove_file(&marker);
    }
}

/// With an explicit limit stock never runs on native shell/exec-out. A device error (`FAIL` from
/// `host:features` / `host:tport:`) ends natively as that error, with the exit code stock gives
/// without the flag (shell 1, exec-out 255; JSON the classified kind), and a stalled setup ends
/// as a timeout (plain 124, JSON 30) (rounds 4-5 of the review of #155).
#[test]
fn a_device_error_or_stalled_setup_ends_natively_with_an_explicit_limit() {
    let t = tempdir("deverr");
    let marker = tripwire(&t); // stock stand-in: exits 9
    let nf = fail("device 'emulator-5572' not found");
    let off = fail("device offline");
    type Mk<'a> = &'a (dyn Fn() -> Fake + Sync);
    let shell_nf = || {
        Fake::start_v(vec![
            vec![expect(FEATURES_REQ), send(FEATURES_OK)],
            vec![expect(TPORT_REQ), send(&nf)],
        ])
    };
    let shell_off = || Fake::start_v(vec![vec![expect(FEATURES_REQ), send(&off)]]);
    let shell_features_fail = || Fake::start_v(vec![vec![expect(FEATURES_REQ), send(&nf)]]);
    let exec_nf = || Fake::start_v(vec![vec![expect(TPORT_REQ), send(&nf)]]);
    let shell_tport_stall = || {
        Fake::start_v(vec![
            vec![expect(FEATURES_REQ), send(FEATURES_OK)],
            vec![expect(TPORT_REQ), Step::Sleep(8000)],
        ])
    };
    let shell_features_stall =
        || Fake::start_v(vec![vec![expect(FEATURES_REQ), Step::Sleep(8000)]]);
    let exec_tport_stall = || Fake::start_v(vec![vec![expect(TPORT_REQ), Step::Sleep(8000)]]);
    // (name, fake, command, plain exit, JSON status, JSON kind)
    type Case<'a> = (&'a str, Mk<'a>, &'a [&'a str], i32, i32, &'a str);
    let cases: [Case; 7] = [
        (
            "shell tport FAIL",
            &shell_nf,
            &["shell", "ls"],
            1,
            10,
            "device_not_found",
        ),
        (
            "shell features offline",
            &shell_off,
            &["shell", "ls"],
            1,
            13,
            "offline",
        ),
        (
            "shell features FAIL",
            &shell_features_fail,
            &["shell", "ls"],
            1,
            10,
            "device_not_found",
        ),
        (
            "exec-out wrong serial",
            &exec_nf,
            &["exec-out", "ls"],
            255,
            10,
            "device_not_found",
        ),
        (
            "shell tport stalls",
            &shell_tport_stall,
            &["shell", "ls"],
            124,
            30,
            "timeout",
        ),
        (
            "shell features stall",
            &shell_features_stall,
            &["shell", "ls"],
            124,
            30,
            "timeout",
        ),
        (
            "exec-out tport stalls",
            &exec_tport_stall,
            &["exec-out", "ls"],
            124,
            30,
            "timeout",
        ),
    ];
    // the stalled cases wait out the 5 s setup cap: run the cases side by side
    std::thread::scope(|sc| {
        for (name, mk, cmd, plain_rc, json_rc, kind) in cases {
            let (t, marker) = (&t, &marker);
            sc.spawn(move || {
                let f = mk();
                let port = f.addr.port().to_string();
                let (o, _) = run(&args(&port, &["--idle-timeout", "5"], cmd), t);
                assert_eq!(o.status.code(), Some(plain_rc), "{name}: {}", stderr(&o));
                // the exact plain-mode line. For shell the stage matters: a FAIL of the feature
                // query is `error_exit` (`adb: `, client/commandline.cpp:709, :1464-1471
                // (android-17.0.0_r2)); a FAIL of `host:tport:` inside `adb_connect` reaches
                // `RemoteShell`'s `error: ` (:649-651). exec-out prints `error: `; a stalled setup
                // is our own timeout line.
                let want = if plain_rc == 124 {
                    "adb2: timed out: the server did not answer a setup request within 5 s\n"
                } else if cmd[0] == "exec-out" || name.contains("tport FAIL") {
                    "error: device 'emulator-5572' not found\n"
                } else if name.contains("offline") {
                    "adb: device offline\n"
                } else {
                    "adb: device 'emulator-5572' not found\n"
                };
                assert_eq!(stderr(&o), want, "{name}");
                assert!(
                    !marker.exists(),
                    "{name}: stock ran with an explicit limit (plain)"
                );
                let f = mk();
                let port = f.addr.port().to_string();
                let (o, _) = run(&args(&port, &["--json", "--idle-timeout", "5"], cmd), t);
                assert_eq!(o.status.code(), Some(json_rc), "{name}");
                assert_eq!(envelope(&o)["error"]["kind"], kind, "{name}");
                assert!(
                    !marker.exists(),
                    "{name}: stock ran with an explicit limit (json)"
                );
            });
        }
    });
    // without the flag plain mode still hands a device error to stock
    let f = shell_nf();
    let port = f.addr.port().to_string();
    let (o, _) = run(&args(&port, &[], &["shell", "ls"]), &t);
    assert_eq!(o.status.code(), Some(9));
    assert!(marker.exists());
}

/// Guard for the static refusal: it must run before every early-return route in `main`, so no
/// route (the `info` / `settings` helpers, `serve`, the agent commands, host-only commands) can
/// run stock or anything else with an explicit limit it cannot enforce (review of #155, round 6).
/// Add a route to this list when `main` grows one.
#[test]
fn an_explicit_limit_is_refused_before_every_early_route() {
    let t = tempdir("early");
    let marker = tripwire(&t);
    let routes: &[&[&str]] = &[
        &["info"],
        &["-s", SERIAL, "info"],
        &["settings", "get", "global", "x"],
        &["-s", SERIAL, "settings", "put", "global", "x=1"],
        &["-s", SERIAL, "agent", "status"],
        &["-s", SERIAL, "agent", "getprop", "ro.x"],
        &["-s", SERIAL, "agent", "up"],
        &["serve", "--stdio"],
        &["devices"],
        &["version"],
        &["--adb2-version"],
        &["help"],
        &["kill-server"],
        &["logcat", "-d"],
        &["pull", "/a", "/b"],
    ];
    for cmd in routes {
        for json in [false, true] {
            let mut a = vec!["--idle-timeout", "5"];
            if json {
                a.insert(0, "--json");
            }
            a.extend(*cmd);
            let (o, _) = run(&a, &t);
            assert_eq!(
                o.status.code(),
                Some(2),
                "{cmd:?} json={json}: {}",
                stderr(&o)
            );
            // the refusal itself, not an argument error of the command (valid arguments above)
            let want = "--idle-timeout bounds the native exec-out and shell streams only; this command cannot enforce it (stock adb, devices, agent and serve have no idle timer). Use --timeout <ms> to bound the whole run, or --idle-timeout 0";
            if json {
                assert_eq!(
                    envelope(&o)["error"]["message"],
                    want,
                    "{cmd:?} json={json}"
                );
            } else {
                assert_eq!(stderr(&o), format!("adb2: {want}\n"), "{cmd:?}");
            }
            assert!(!marker.exists(), "{cmd:?} json={json}: stock ran");
        }
    }
}

/// `FeatureQuery` must delegate `is_timeout`: when the budget runs out before the 5 s setup cap, a
/// stalled feature query under `--timeout` is the budget's timeout (plain: `adb2: timed out after
/// 1500 ms`, 124). If the cap fires first the setup line prints. Only the plain `shell` path tags
/// the feature query (`tag_feature_query_failures`), so JSON mode never sees `FeatureQuery`.
#[test]
fn a_stalled_feature_query_under_a_budget_reports_the_budget() {
    let t = tempdir("fq");
    let marker = tripwire(&t);
    let stall = || Fake::start_v(vec![vec![expect(FEATURES_REQ), Step::Sleep(8000)]]);
    let f = stall();
    let port = f.addr.port().to_string();
    let (o, took) = run(
        &args(
            &port,
            &["--timeout", "1500", "--idle-timeout", "5"],
            &["shell", "ls"],
        ),
        &t,
    );
    assert_eq!(o.status.code(), Some(124), "{}", stderr(&o));
    assert_eq!(stderr(&o), "adb2: timed out after 1500 ms\n");
    assert!(took < Duration::from_millis(4500), "{took:?}");
    assert!(!marker.exists());
}

/// A bad idle value is a usage error on every route, `--adb2-version` included (review round 7).
#[test]
fn a_bad_idle_value_is_a_usage_error_even_with_adb2_version() {
    let t = tempdir("badidle");
    for a in [
        &["--idle-timeout", "abc", "--adb2-version"][..],
        &["--idle-timeout", "1", "--idle-timeout=2", "--adb2-version"],
        &["--json", "--idle-timeout", "-1", "--adb2-version"],
    ] {
        let (o, _) = run(a, &t);
        assert_eq!(o.status.code(), Some(2), "{a:?}: {}", stderr(&o));
    }
    // `0` is a valid value and `--adb2-version` still answers
    let (o, _) = run(&["--idle-timeout", "0", "--adb2-version"], &t);
    assert_eq!(o.status.code(), Some(0));
}
