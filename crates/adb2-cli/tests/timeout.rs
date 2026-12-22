#![cfg(unix)]
//! `--timeout <ms>` (ticket #31): bounds the whole run in plain and JSON mode, for native streams
//! (scripted fake server that sends some output and goes silent) and for stock passthrough (fake
//! stock shell scripts that sleep). Plain mode without the flag is untouched (the other suites).
//! Envelopes are parsed with serde_json; wire bytes follow `bench/probes/captures` (see
//! json_mode.rs for their provenance).

#[path = "../../adb2-core/tests/fake_server.rs"]
mod fake_server;

#[path = "support/hermetic.rs"]
mod hermetic;
use fake_server::*;
use hermetic::Hermetic;
use serde_json::{Value, json};
use std::io::Write;
#[cfg(unix)]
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
    let d = std::env::temp_dir().join(format!("adb2-timeout-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

/// A stock stand-in running `body` (a /bin/sh script).
#[cfg(unix)]
fn stock(dir: &Path, body: &str) {
    let p = dir.join("adb");
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn command(args: &[&str], envs: &[(&str, &str)], stock_dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
    c.hermetic();
    c.args(args)
        .env_remove("ADB_SERVER_SOCKET")
        .env_remove("ANDROID_ADB_SERVER_ADDRESS")
        .env_remove("ANDROID_SERIAL")
        .env_remove("ADB2_JSON")
        .env_remove("ADB2_TIMEOUT_MS")
        .path_stock()
        .env("HOME", "/nonexistent-home") // no real SDK adb may be found (#105)
        .env_remove("ANDROID_HOME")
        .env("LOCALAPPDATA", "/nonexistent-localappdata")
        .env_remove("ANDROID_SDK_ROOT")
        .env_remove("ADB2_VIA_LOG")
        .env("PATH", format!("{}:/bin:/usr/bin", stock_dir.display()))
        .env("TERM", "xterm")
        .envs(envs.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    c
}

/// Run to completion; returns the output and how long it took.
fn run(args: &[&str], envs: &[(&str, &str)], stock_dir: &Path) -> (Output, Duration) {
    let t = Instant::now();
    let o = command(args, envs, stock_dir).output().unwrap();
    (o, t.elapsed())
}

/// As [`run`], with stdout and stderr in files: a grandchild of the fake stock (its `sleep`) keeps
/// inherited pipes open after adb2 is gone, and the time to measure is adb2's own.
fn run_to_files(args: &[&str], envs: &[(&str, &str)], dir: &Path) -> (Output, Duration) {
    let (so, se) = (dir.join("so"), dir.join("se"));
    let mut c = command(args, envs, dir);
    c.stdout(std::fs::File::create(&so).unwrap())
        .stderr(std::fs::File::create(&se).unwrap());
    let t = Instant::now();
    let status = c.spawn().unwrap().wait().unwrap();
    let took = t.elapsed();
    let o = Output {
        status,
        stdout: std::fs::read(&so).unwrap(),
        stderr: std::fs::read(&se).unwrap(),
    };
    (o, took)
}

fn envelope(o: &Output) -> Value {
    assert!(
        o.stderr.is_empty(),
        "stderr: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(o.stdout.last(), Some(&b'\n'));
    let v: Value = serde_json::from_slice(&o.stdout[..o.stdout.len() - 1]).expect("one object");
    assert_eq!(v["schema"], 1);
    v
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn svc(s: &str) -> Vec<u8> {
    format!("{:04x}{s}", s.len()).into_bytes()
}

/// shell,v2 `sleep 30` on the fake: some output, then silence.
fn stalled_shell() -> Fake {
    Fake::start_v(vec![
        vec![expect(FEATURES_REQ), send(FEATURES_OK)],
        vec![
            expect(TPORT_REQ),
            send(TPORT_OK),
            expect(&svc("shell,v2,TERM=xterm,raw:sleep 30")),
            send(b"OKAY"),
            expect(CLOSE),
            send(b"\x01\x05\0\0\0part\n"),
            Step::Sleep(4000),
        ],
    ])
}

fn stalled_exec() -> Fake {
    Fake::start_v(vec![vec![
        expect(TPORT_REQ),
        send(TPORT_OK),
        expect(&svc("exec:sleep '30'")),
        send(b"OKAY"),
        send(b"partial"),
        Step::Sleep(4000),
    ]])
}

/// A stock that must never run: it leaves a marker.
#[cfg(unix)]
fn tripwire(dir: &Path) -> PathBuf {
    let marker = dir.join("stock-ran");
    stock(dir, &format!("touch {}\nexit 9", marker.display()));
    marker
}

const BOUND: Duration = Duration::from_millis(3500);

// ---- JSON mode, native ----------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn json_native_shell_timeout_keeps_the_partial_output_and_never_runs_stock() {
    let t = tempdir("jns");
    let marker = tripwire(&t);
    let f = stalled_shell();
    let port = f.addr.port().to_string();
    let (o, took) = run(
        &[
            "--json",
            "--timeout",
            "500",
            "-P",
            &port,
            "-s",
            SERIAL,
            "shell",
            "sleep",
            "30",
        ],
        &[],
        &t,
    );
    assert!(
        took >= Duration::from_millis(400) && took < BOUND,
        "{took:?}"
    );
    assert_eq!(o.status.code(), Some(30));
    let v = envelope(&o);
    assert_eq!(
        (&v["ok"], &v["via"], &v["error"]["kind"], &v["status"]),
        (
            &json!(false),
            &json!("native"),
            &json!("timeout"),
            &json!(30)
        )
    );
    assert_eq!(v["stdout"], "part\n");
    assert_eq!(v["truncated"], true);
    assert!(
        v["error"]["message"].as_str().unwrap().contains("500 ms"),
        "{v}"
    );
    assert!(
        !marker.exists(),
        "a timeout after the service request must not fall back"
    );
    assert_eq!(
        *f.errors.lock().unwrap(),
        Vec::<String>::new(),
        "the fake saw other bytes"
    );
    drop(f);
}

#[cfg(unix)]
#[test]
fn json_native_exec_out_timeout_keeps_the_partial_output() {
    let t = tempdir("jne");
    let marker = tripwire(&t);
    let f = stalled_exec();
    let port = f.addr.port().to_string();
    let (o, took) = run(
        &[
            "--json",
            "--timeout=500",
            "-P",
            &port,
            "-s",
            SERIAL,
            "exec-out",
            "sleep",
            "30",
        ],
        &[],
        &t,
    );
    assert!(took < BOUND, "{took:?}");
    assert_eq!(o.status.code(), Some(30));
    let v = envelope(&o);
    assert_eq!(v["error"]["kind"], "timeout");
    assert_eq!(v["stdout"], "partial");
    assert_eq!(v["truncated"], true);
    assert!(!marker.exists());
    assert_eq!(
        *f.errors.lock().unwrap(),
        Vec::<String>::new(),
        "the fake saw other bytes"
    );
    drop(f);
}

#[cfg(unix)]
#[test]
fn json_timeout_that_is_not_hit_changes_nothing() {
    let t = tempdir("jok");
    let f = Fake::start_v(vec![
        vec![expect(FEATURES_REQ), send(FEATURES_OK)],
        vec![
            expect(TPORT_REQ),
            send(TPORT_OK),
            expect(&svc("shell,v2,TERM=xterm,raw:true")),
            send(b"OKAY"),
            expect(CLOSE),
            send(b"\x03\x01\0\0\0\0"),
        ],
    ]);
    let port = f.addr.port().to_string();
    let (o, _) = run(
        &[
            "--json",
            "--timeout",
            "20000",
            "-P",
            &port,
            "-s",
            SERIAL,
            "shell",
            "true",
        ],
        &[],
        &t,
    );
    assert_eq!(o.status.code(), Some(0));
    let v = envelope(&o);
    assert_eq!((&v["ok"], &v["exit_code"]), (&json!(true), &json!(0)));
    f.finish();
}

// ---- JSON mode, passthrough ----------------------------------------------------------------

#[cfg(unix)]
#[test]
fn json_passthrough_timeout_kills_stock_and_keeps_its_output() {
    let t = tempdir("jp");
    let marker = t.join("done");
    stock(
        &t,
        &format!("echo started\nsleep 2\ntouch {}", marker.display()),
    );
    let (o, took) = run(&["--json", "--timeout", "400", "install", "x"], &[], &t);
    assert!(
        took >= Duration::from_millis(350) && took < Duration::from_millis(1800),
        "{took:?}"
    );
    assert_eq!(o.status.code(), Some(30));
    let v = envelope(&o);
    assert_eq!(
        (&v["ok"], &v["via"], &v["error"]["kind"], &v["status"]),
        (
            &json!(false),
            &json!("stock-adb"),
            &json!("timeout"),
            &json!(30)
        )
    );
    assert_eq!(v["stdout"], "started\n");
    assert_eq!(v["truncated"], true);
    std::thread::sleep(Duration::from_millis(2300));
    assert!(!marker.exists(), "stock kept running after the timeout");
}

#[cfg(unix)]
#[test]
fn a_stock_that_ignores_sigterm_is_killed_after_the_grace() {
    let t = tempdir("jk");
    // the trap survives SIGTERM; `sleep` is a grandchild that keeps the pipes open after stock dies
    stock(&t, "trap '' TERM\necho started\nsleep 30");
    let (o, took) = run(&["--json", "--timeout", "300", "install", "x"], &[], &t);
    assert!(
        took >= Duration::from_millis(750) && took < BOUND,
        "{took:?}"
    );
    assert_eq!(o.status.code(), Some(30));
    assert_eq!(envelope(&o)["error"]["kind"], "timeout");
}

// ---- plain mode, native ----------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn plain_native_shell_timeout_streams_then_says_so_and_exits_124() {
    let t = tempdir("pns");
    let marker = tripwire(&t);
    let f = stalled_shell();
    let port = f.addr.port().to_string();
    let (o, took) = run(
        &[
            "--timeout",
            "500",
            "-P",
            &port,
            "-s",
            SERIAL,
            "shell",
            "sleep",
            "30",
        ],
        &[],
        &t,
    );
    assert!(
        took >= Duration::from_millis(400) && took < BOUND,
        "{took:?}"
    );
    assert_eq!(o.status.code(), Some(124));
    assert_eq!(o.stdout, b"part\n");
    assert_eq!(stderr(&o), "adb2: timed out after 500 ms\n");
    assert!(!marker.exists());
    assert_eq!(
        *f.errors.lock().unwrap(),
        Vec::<String>::new(),
        "the fake saw other bytes"
    );
    drop(f);
}

#[cfg(unix)]
#[test]
fn plain_native_exec_out_timeout_exits_124() {
    let t = tempdir("pne");
    let marker = tripwire(&t);
    let f = stalled_exec();
    let port = f.addr.port().to_string();
    let (o, took) = run(
        &[
            "--timeout",
            "500",
            "-P",
            &port,
            "-s",
            SERIAL,
            "exec-out",
            "sleep",
            "30",
        ],
        &[],
        &t,
    );
    assert!(took < BOUND, "{took:?}");
    assert_eq!(o.status.code(), Some(124));
    assert_eq!(o.stdout, b"partial");
    assert_eq!(stderr(&o), "adb2: timed out after 500 ms\n");
    assert!(!marker.exists());
    assert_eq!(
        *f.errors.lock().unwrap(),
        Vec::<String>::new(),
        "the fake saw other bytes"
    );
    drop(f);
}

#[cfg(unix)]
#[test]
fn plain_silent_server_is_a_timeout_at_the_budget_not_a_hand_over_to_stock() {
    let t = tempdir("psilent");
    let marker = tripwire(&t);
    let f = Fake::start(vec![vec![Step::Sleep(4000)]]);
    let port = f.addr.port().to_string();
    let (o, took) = run(&["--timeout", "400", "-P", &port, "devices"], &[], &t);
    assert!(
        took >= Duration::from_millis(350) && took < BOUND,
        "{took:?}"
    );
    assert_eq!(o.status.code(), Some(124));
    assert_eq!(stderr(&o), "adb2: timed out after 400 ms\n");
    assert!(
        !marker.exists(),
        "the budget is spent: stock must not get a fresh one"
    );
    assert_eq!(
        *f.errors.lock().unwrap(),
        Vec::<String>::new(),
        "the fake saw other bytes"
    );
    drop(f);
}

// ---- plain mode, passthrough -----------------------------------------------------------------

#[cfg(unix)]
#[test]
fn plain_passthrough_timeout_kills_stock_and_exits_124() {
    let t = tempdir("ppt");
    let marker = t.join("done");
    stock(
        &t,
        &format!("echo started\nsleep 2\ntouch {}", marker.display()),
    );
    let (o, took) = run_to_files(&["--timeout", "400", "install", "x"], &[], &t);
    assert!(
        took >= Duration::from_millis(350) && took < Duration::from_millis(1800),
        "{took:?}"
    );
    assert_eq!(o.status.code(), Some(124));
    assert_eq!(o.stdout, b"started\n");
    assert_eq!(stderr(&o), "adb2: timed out after 400 ms\n");
    std::thread::sleep(Duration::from_millis(2300));
    assert!(!marker.exists());
}

#[cfg(unix)]
#[test]
fn plain_passthrough_with_a_timeout_is_stock_exact_when_it_is_not_hit() {
    let t = tempdir("ppx");
    stock(
        &t,
        "echo STOCK\nfor a in \"$@\"; do echo \"arg:$a\"; done\necho oops >&2\nexit 9",
    );
    let (o, _) = run(
        &["--timeout", "20000", "-s", "x", "get-state", "a b"],
        &[],
        &t,
    );
    assert_eq!(o.status.code(), Some(9));
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "STOCK\narg:-s\narg:x\narg:get-state\narg:a b\n"
    );
    assert_eq!(stderr(&o), "oops\n");
}

#[cfg(unix)]
#[test]
fn plain_passthrough_forwards_stdin_to_stock() {
    let t = tempdir("pps");
    stock(&t, "cat");
    let mut c = command(&["--timeout", "20000", "push", "x"], &[], &t);
    c.stdin(Stdio::piped());
    let mut child = c.spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"hello").unwrap();
    let o = child.wait_with_output().unwrap();
    assert_eq!(o.stdout, b"hello");
}

#[cfg(unix)]
#[test]
fn plain_passthrough_dying_by_a_signal_makes_adb2_die_by_it_too() {
    use std::os::unix::process::ExitStatusExt;
    let t = tempdir("pps2");
    stock(&t, "kill -TERM $$");
    let (o, _) = run(&["--timeout", "20000", "install", "x"], &[], &t);
    assert_eq!(o.status.signal(), Some(15), "{:?}", o.status);
}

#[cfg(unix)]
#[test]
fn plain_passthrough_sigterm_to_adb2_reaches_stock() {
    use std::os::unix::process::ExitStatusExt;
    let t = tempdir("ppsig");
    let marker = t.join("done");
    stock(&t, &format!("sleep 2\ntouch {}", marker.display()));
    let child = command(&["--timeout", "20000", "install", "x"], &[], &t)
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(400));
    // SAFETY: plain kill(2) on the pid of the child this test spawned.
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    let o = child.wait_with_output().unwrap();
    std::thread::sleep(Duration::from_millis(2300));
    assert!(!marker.exists(), "stock kept running after SIGTERM to adb2");
    assert_eq!(o.status.signal(), Some(15), "{:?}", o.status);
}

// ---- captured runs: what stock leaves behind holding a pipe (#69) ----------------------------

/// Without a limit the wait is for the pipes, on purpose: `inc-server` keeps stderr until the
/// device has all of an incremental install, and losing it before then can delete the app.
#[cfg(unix)]
#[test]
fn a_captured_run_waits_for_whoever_holds_the_pipes() {
    let t = tempdir("holder");
    stock(&t, "(sleep 2; echo late >&2) & echo Success; exit 0");
    for args in [
        &["--json", "install", "x"][..],
        &["--json", "--timeout", "20000", "install", "x"],
    ] {
        let (o, took) = run(args, &[], &t);
        assert!(took >= Duration::from_secs(2), "{args:?} {took:?}");
        let v = envelope(&o);
        assert_eq!(v["stderr"], json!("late\n"), "{args:?} {v}");
        assert_eq!(v["truncated"], json!(null), "{args:?} {v}");
    }
}

/// `--timeout` ends a wait for pipes that stay open after stock has exited, quiet or not. The
/// result is stock's, keeps what was written, and says that more may have followed.
#[cfg(unix)]
#[test]
fn the_time_limit_bounds_the_wait_after_stock_has_exited() {
    let t = tempdir("chatty");
    let quiet = "sleep 20 & echo Success; exit 0";
    let chatty = r#"perl -e 'for (1..500) { select undef,undef,undef,0.02; print STDERR "x\n" }' >/dev/null &
echo Success; exit 0"#;
    for (body, command) in [(quiet, &["install", "x"][..]), (chatty, &["mdns", "check"])] {
        stock(&t, body);
        let args = [&["--json", "--timeout", "1500"][..], command].concat();
        let (o, took) = run(&args, &[], &t);
        assert!(took < Duration::from_secs(5), "{command:?} {took:?}");
        let v = envelope(&o);
        assert_eq!(
            (&v["ok"], &v["status"], &v["stdout"]),
            (&json!(true), &json!(0), &json!("Success\n"))
        );
        assert_eq!(v["truncated"], json!(true), "{command:?} {v}");
    }
}

#[cfg(unix)]
#[test]
fn cutting_the_wait_loses_nothing_stock_had_written() {
    let t = tempdir("burst");
    stock(
        &t,
        "sleep 20 & head -c 3000000 /dev/zero | tr '\\0' a; printf end; exit 0",
    );
    let (o, took) = run(&["--json", "--timeout", "5000", "install", "x"], &[], &t);
    assert!(took < Duration::from_secs(10), "{took:?}");
    let v = envelope(&o);
    let out = v["stdout"].as_str().unwrap();
    assert_eq!((out.len(), out.ends_with("aaaend")), (3_000_003, true));
    assert_eq!(v["truncated"], json!(true), "{}", v["status"]);
}

/// The recipe's values each end in a sentinel line, so they are whole; the mark is the same as on
/// any captured stock run.
#[cfg(unix)]
#[test]
fn getprop_through_stock_says_when_the_wait_was_cut() {
    let t = tempdir("getprop");
    stock(
        &t,
        "getprop() { echo v; }\nfor a in \"$@\"; do last=\"$a\"; done\nsleep 5 & eval \"$last\"",
    );
    let (o, _) = run(
        &[
            "--json",
            "-s",
            "e",
            "--timeout",
            "1000",
            "agent",
            "getprop",
            "ro.a",
        ],
        &[("ADB2_RESIDENT", "off")],
        &t,
    );
    let v = envelope(&o);
    assert_eq!(
        (&v["ok"], &v["truncated"]),
        (&json!(true), &json!(true)),
        "{v}"
    );
}

/// Without its sentinel line a value is cut: that is the limit's doing, not stock's protocol.
#[cfg(unix)]
#[test]
fn a_getprop_value_the_time_limit_cut_is_a_timeout() {
    let t = tempdir("getpropcut");
    stock(&t, "printf v; (sleep 2; echo alue) & exit 0");
    let (o, took) = run(
        &[
            "--json",
            "-s",
            "e",
            "--timeout",
            "1000",
            "agent",
            "getprop",
            "ro.a",
        ],
        &[("ADB2_RESIDENT", "off")],
        &t,
    );
    assert!(took < Duration::from_secs(3), "{took:?}");
    let v = envelope(&o);
    assert_eq!(
        (&v["status"], &v["error"]["kind"], &v["truncated"]),
        (&json!(30), &json!("timeout"), &json!(true)),
        "{v}"
    );
}

/// The signal ends the wait 200 ms later, which is past the limit: still the signal's end.
#[cfg(unix)]
#[test]
fn a_wait_ended_by_a_signal_is_not_marked_truncated() {
    let t = tempdir("sigcut");
    stock(&t, "sleep 6 & echo Success; exit 0");
    let child = command(&["--json", "--timeout", "2000", "install", "x"], &[], &t)
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(1880));
    // SAFETY: plain kill(2) on the pid of the child this test spawned.
    unsafe { libc::kill(child.id() as i32, libc::SIGINT) };
    let v = envelope(&child.wait_with_output().unwrap());
    assert_eq!(
        (&v["status"], &v["truncated"]),
        (&json!(130), &json!(null)),
        "{v}"
    );
}

// ---- the option itself ---------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn a_bad_value_is_a_usage_error_in_both_modes_and_nothing_runs() {
    let t = tempdir("bad");
    let marker = tripwire(&t);
    let (o, _) = run(&["--timeout", "abc", "shell", "true"], &[], &t);
    assert_eq!(o.status.code(), Some(2));
    assert!(o.stdout.is_empty());
    assert!(
        stderr(&o).starts_with("adb2: --timeout takes a whole number"),
        "{}",
        stderr(&o)
    );
    let (o, _) = run(&["--json", "--timeout=0", "shell", "true"], &[], &t);
    assert_eq!(o.status.code(), Some(2));
    let v = envelope(&o);
    assert_eq!(
        (&v["error"]["kind"], &v["status"]),
        (&json!("usage"), &json!(2))
    );
    assert!(!marker.exists());
}

#[cfg(unix)]
#[test]
fn adb2_timeout_ms_is_the_env_form() {
    let t = tempdir("env");
    stock(&t, "sleep 5");
    let (o, took) = run_to_files(&["install", "x"], &[("ADB2_TIMEOUT_MS", "300")], &t);
    assert_eq!(o.status.code(), Some(124));
    assert!(took < Duration::from_millis(2500), "{took:?}");
}

#[cfg(unix)]
#[test]
fn the_flag_is_not_ours_after_the_subcommand() {
    let t = tempdir("after");
    stock(&t, "for a in \"$@\"; do echo \"arg:$a\"; done");
    let (o, _) = run(&["shell-not-native-x", "--timeout", "5"], &[], &t);
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "arg:shell-not-native-x\narg:--timeout\narg:5\n"
    );
}

// ---- review of PR #51 -------------------------------------------------------------------------

#[test]
fn adb2_timeout_ms_does_not_cut_a_stream_but_does_bound_piped_shell_and_waits() {
    let t = tempdir("envint");
    stock(&t, "sleep 1\necho done");
    // streams: exempt (stdin is /dev/null here, not a terminal)
    for args in [&["logcat"][..], &["track-devices"][..]] {
        let (o, took) = run_to_files(args, &[("ADB2_TIMEOUT_MS", "300")], &t);
        assert_eq!(o.status.code(), Some(0), "{args:?}: {}", stderr(&o));
        assert_eq!(o.stdout, b"done\n", "{args:?}");
        assert!(took >= Duration::from_millis(900), "{args:?} {took:?}");
    }
    // not a terminal: `shell` ends with its input, waits end when the device comes: bounded
    for args in [&["shell"][..], &["wait-for-device"][..], &["get-state"][..]] {
        let (o, took) = run_to_files(args, &[("ADB2_TIMEOUT_MS", "300")], &t);
        assert_eq!(o.status.code(), Some(124), "{args:?}");
        assert!(took < Duration::from_millis(900), "{args:?} {took:?}");
    }
    // the flag cuts any plan
    let (o, _) = run_to_files(&["--timeout", "300", "logcat"], &[], &t);
    assert_eq!(o.status.code(), Some(124));
}

#[test]
fn a_bad_env_value_is_ignored_where_the_env_is_ignored_and_an_error_where_it_applies() {
    let t = tempdir("envbad");
    stock(&t, "echo done");
    let (o, _) = run(&["logcat"], &[("ADB2_TIMEOUT_MS", "abc")], &t);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(o.stdout, b"done\n");
    let (o, _) = run(&["get-state"], &[("ADB2_TIMEOUT_MS", "abc")], &t);
    assert_eq!(o.status.code(), Some(2));
    assert!(
        stderr(&o).starts_with("adb2: ADB2_TIMEOUT_MS takes"),
        "{}",
        stderr(&o)
    );
    // the flag's own bad value is always an error
    let (o, _) = run(&["--timeout", "abc", "logcat"], &[], &t);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn a_broken_stderr_does_not_turn_the_usage_error_into_a_panic() {
    let t = tempdir("brokenerr2");
    stock(&t, "true");
    let mut c = command(&["--timeout", "abc", "install", "x"], &[], &t);
    c.stderr(broken_pipe()).stdout(Stdio::null());
    let st = c.spawn().unwrap().wait().unwrap();
    assert_eq!(st.code(), Some(2), "{st:?}");
}

fn broken_pipe() -> Stdio {
    let mut fds = [0i32; 2];
    // SAFETY: pipe(2) fills two fds; the read end is closed at once so writes get EPIPE, and the
    // write end is handed to Stdio, which owns it.
    unsafe {
        assert_eq!(libc::pipe(fds.as_mut_ptr()), 0);
        libc::close(fds[0]);
        <Stdio as std::os::fd::FromRawFd>::from_raw_fd(fds[1])
    }
}

/// Every signal whose default action ends a process (SIGPIPE is ignored by the Rust runtime,
/// SIGKILL and SIGSTOP cannot be caught; macOS discards SIGIO by default).
fn terminating_signals() -> Vec<(&'static str, i32)> {
    let mut v = vec![
        ("INT", libc::SIGINT),
        ("TERM", libc::SIGTERM),
        ("HUP", libc::SIGHUP),
        ("QUIT", libc::SIGQUIT),
        ("USR1", libc::SIGUSR1),
        ("USR2", libc::SIGUSR2),
        ("ALRM", libc::SIGALRM),
        ("VTALRM", libc::SIGVTALRM),
        ("PROF", libc::SIGPROF),
        ("XCPU", libc::SIGXCPU),
        ("XFSZ", libc::SIGXFSZ),
    ];
    #[cfg(target_os = "macos")]
    v.push(("EMT", libc::SIGEMT));
    #[cfg(any(target_os = "linux", target_os = "android"))]
    v.extend([
        ("IO", libc::SIGIO),
        ("PWR", libc::SIGPWR),
        ("STKFLT", libc::SIGSTKFLT),
    ]);
    v
}

#[test]
fn every_default_terminating_signal_is_forwarded_to_stock() {
    let mut runs = Vec::new();
    for (name, sig) in terminating_signals() {
        let t = tempdir(&format!("fwd{name}"));
        let marker = t.join("done");
        // `wait` ends at once on a signal; a shell waiting for a foreground child would defer INT
        stock(
            &t,
            &format!("sleep 2 &\nwait $!\ntouch {}", marker.display()),
        );
        let child = command(&["--timeout", "20000", "install", "x"], &[], &t)
            .spawn()
            .unwrap();
        runs.push((name, sig, marker, child, t));
    }
    std::thread::sleep(Duration::from_millis(600));
    for (_, sig, _, child, _) in &runs {
        // SAFETY: plain kill(2) on the pid of a child this test spawned.
        unsafe { libc::kill(child.id() as i32, *sig) };
    }
    std::thread::sleep(Duration::from_millis(2600));
    for (name, _, marker, child, _) in runs {
        let _ = child.wait_with_output().unwrap();
        assert!(!marker.exists(), "SIG{name} left stock running");
    }
}

#[test]
fn a_broken_stderr_does_not_turn_the_timeout_into_a_panic() {
    let t = tempdir("brokenerr");
    stock(&t, "sleep 5");
    let mut fds = [0i32; 2];
    // SAFETY: pipe(2) fills two fds; the read end is closed at once so writes get EPIPE.
    let w = unsafe {
        assert_eq!(libc::pipe(fds.as_mut_ptr()), 0);
        libc::close(fds[0]);
        std::os::fd::OwnedFd::from_raw_fd_checked(fds[1])
    };
    let mut c = command(&["--timeout", "300", "install", "x"], &[], &t);
    c.stderr(Stdio::from(w)).stdout(Stdio::null());
    let st = c.spawn().unwrap().wait().unwrap();
    assert_eq!(st.code(), Some(124), "{st:?}");
}

trait FromRawFdChecked {
    unsafe fn from_raw_fd_checked(fd: i32) -> Self;
}
impl FromRawFdChecked for std::os::fd::OwnedFd {
    unsafe fn from_raw_fd_checked(fd: i32) -> Self {
        use std::os::fd::FromRawFd;
        // SAFETY: the caller passes an open fd that nothing else owns.
        unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) }
    }
}

#[test]
fn a_stock_that_dies_of_a_core_dumping_signal_is_not_re_raised_as_adb2() {
    use std::os::unix::process::ExitStatusExt;
    for (name, code) in [
        ("SEGV", 128 + libc::SIGSEGV),
        ("ABRT", 128 + libc::SIGABRT),
        ("BUS", 128 + libc::SIGBUS),
        ("XCPU", 128 + libc::SIGXCPU),
        ("XFSZ", 128 + libc::SIGXFSZ),
    ] {
        let t = tempdir(&format!("core{name}"));
        stock(&t, &format!("kill -{name} $$"));
        let (o, _) = run(&["--timeout", "20000", "install", "x"], &[], &t);
        assert_eq!(o.status.signal(), None, "{name}: adb2 must not crash too");
        assert_eq!(o.status.code(), Some(code), "{name}");
    }
}

/// Make the pty slave on fd 0 the child's controlling terminal and its process group the
/// foreground one (what a shell does for a job it runs in the foreground).
fn with_ctty(c: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: only async-signal-safe calls (setsid, ioctl) between fork and exec.
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            libc::ioctl(0, libc::TIOCSCTTY as _, 0);
            Ok(())
        });
    }
}

fn openpty() -> (i32, i32) {
    let (mut master, mut slave) = (0, 0);
    // SAFETY: openpty fills two fds we own from here on.
    unsafe {
        assert_eq!(
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            0
        );
    }
    (master, slave)
}

fn lflag(fd: i32) -> libc::tcflag_t {
    // SAFETY: tcgetattr on an open tty fd into zeroed storage.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        assert_eq!(libc::tcgetattr(fd, &mut t), 0);
        t.c_lflag
    }
}

fn set_raw(fd: i32) {
    // SAFETY: tcgetattr / cfmakeraw / tcsetattr on an open tty fd.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        assert_eq!(libc::tcgetattr(fd, &mut t), 0);
        libc::cfmakeraw(&mut t);
        assert_eq!(libc::tcsetattr(fd, libc::TCSANOW, &t), 0);
    }
}

fn stdio_of(fd: i32) -> Stdio {
    // SAFETY: the Stdio owns a dup of `fd`; the caller keeps `fd` open.
    unsafe { <Stdio as std::os::fd::FromRawFd>::from_raw_fd(libc::dup(fd)) }
}

/// Run `script` in a `sh` that is a session leader on the pty slave. A command it runs shares its
/// process group, the terminal's foreground one; with `set -m` a job gets a group of its own, which
/// is a background group (this non-interactive shell never hands the terminal over). The shell outlives the
/// job (the script ends with a `sleep`), because the terminal hangs up when its session leader exits.
fn tty_session(script: &str, t: &Path, slave: i32) -> std::process::Child {
    let mut sh = Command::new("/bin/sh");
    // The shell passes its environment to the adb2 its script runs.
    sh.hermetic()
        .path_stock()
        .arg("-c")
        .arg(script)
        .env("PATH", format!("{}:/bin:/usr/bin", t.display()))
        .stdin(stdio_of(slave))
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(t.join("holder.err")).unwrap());
    with_ctty(&mut sh);
    sh.spawn().unwrap()
}

fn wait_for(f: &Path) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f.exists() {
        let err = std::fs::read_to_string(f.with_file_name("holder.err")).unwrap_or_default();
        assert!(
            Instant::now() < end,
            "{} never appeared; shell said: {err}",
            f.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn close_pty(master: i32, slave: i32, mut holder: std::process::Child) {
    let _ = holder.kill();
    let _ = holder.wait();
    // SAFETY: closing the two fds opened by `openpty`.
    unsafe {
        libc::close(master);
        libc::close(slave);
    }
}

/// `stty` arguments giving exactly what this platform's `cfmakeraw` does, with VMIN 1 and VTIME 0:
/// the state stock's `stdin_raw_init` leaves (`commandline.cpp:277-289`).
#[cfg(target_os = "macos")]
const STOCK_RAW: &str = "-imaxbel -ixoff -inpck -brkint -parmrk -istrip -inlcr -igncr -icrnl -ixon -ignpar ignbrk -opost -echo -echoe -echok -echonl -icanon -isig -iexten -noflsh -tostop -pendin -parenb cs8 cread min 1 time 0";
#[cfg(not(target_os = "macos"))]
const STOCK_RAW: &str = "-ignbrk -brkint -parmrk -istrip -inlcr -igncr -icrnl -ixon -opost -echo -echonl -icanon -isig -iexten -parenb cs8 min 1 time 0";

/// An interactive stock that put the tty in raw mode and is stopped by the timeout leaves nothing
/// to restore it: adb2 does, from what it saved before the spawn (adb2 is the foreground job).
#[test]
fn a_timeout_restores_the_terminal_stock_left_raw() {
    let t = tempdir("tty");
    stock(&t, &format!("stty {STOCK_RAW}\nsleep 5"));
    let (master, slave) = openpty();
    let before = lflag(slave);
    assert!(before & libc::ICANON != 0 && before & libc::ECHO != 0);
    let adb2 = env!("CARGO_BIN_EXE_adb2");
    let done = t.join("done");
    let holder = tty_session(
        &format!(
            "'{adb2}' --timeout 800 shell\necho $? > '{}'\nsleep 10\n",
            done.display()
        ),
        &t,
        slave,
    );
    wait_for(&done);
    assert_eq!(std::fs::read_to_string(&done).unwrap().trim(), "124");
    let after = lflag(slave);
    assert_eq!(
        (after & libc::ICANON != 0, after & libc::ECHO != 0),
        (true, true),
        "terminal left raw"
    );
    close_pty(master, slave, holder);
}

/// A parent in the same process group that went raw after spawning adb2 (a Python `Popen` user,
/// an editor shelling out) owns the terminal: adb2 must not put the old state back when stock
/// (here `install`) never touched it.
#[test]
fn a_timeout_of_a_plan_that_never_touches_the_terminal_leaves_it_alone() {
    let t = tempdir("ttyparent");
    stock(&t, "sleep 5");
    let (master, slave) = openpty();
    let adb2 = env!("CARGO_BIN_EXE_adb2");
    let done = t.join("done");
    let holder = tty_session(
        &format!(
            "'{adb2}' --timeout 1000 install x\necho $? > '{}'\nsleep 10\n",
            done.display()
        ),
        &t,
        slave,
    );
    std::thread::sleep(Duration::from_millis(400));
    set_raw(slave); // the parent, same process group, goes raw
    wait_for(&done);
    assert_eq!(std::fs::read_to_string(&done).unwrap().trim(), "124");
    assert_eq!(
        lflag(slave) & libc::ICANON,
        0,
        "adb2 put the terminal back under its parent"
    );
    close_pty(master, slave, holder);
}

/// A background `adb2 --timeout` job must leave the terminal to the foreground program: here the
/// test plays the editor that put it in raw mode while adb2's timeout fires.
#[test]
fn a_background_job_timing_out_does_not_touch_the_terminal() {
    let t = tempdir("ttybg");
    stock(&t, "sleep 5");
    let (master, slave) = openpty();
    let adb2 = env!("CARGO_BIN_EXE_adb2");
    let done = t.join("done");
    let holder = tty_session(
        &format!(
            "set -m\n'{adb2}' --timeout 1000 install x &\nwait\necho ok > '{}'\nsleep 10\n",
            done.display()
        ),
        &t,
        slave,
    );
    std::thread::sleep(Duration::from_millis(400));
    set_raw(slave); // the "foreground editor"
    wait_for(&done);
    assert_eq!(
        lflag(slave) & libc::ICANON,
        0,
        "adb2 in the background put the terminal back under the foreground program"
    );
    close_pty(master, slave, holder);
}

// ---- third review: a stock that is stopped and continued (Ctrl-Z + bg/fg, SIGTTOU) -----------

/// Stop stock (only stock, as SIGTTOU or a debugger does) for 0.3 s; the budget must still hold.
fn stopped_and_continued(json: bool) -> (Option<i32>, Duration) {
    let t = tempdir(&format!("stopcont{json}"));
    stock(&t, "exec sleep 30");
    let mut args = vec!["--timeout", "1500", "install", "x"];
    if json {
        args.insert(0, "--json");
    }
    let started = Instant::now();
    let mut child = command(&args, &[], &t)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let kid: i32 = String::from_utf8(
        Command::new("pgrep")
            .args(["-P", &child.id().to_string()])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .parse()
    .unwrap();
    // SAFETY: plain kill(2) on the stock child of the adb2 this test spawned.
    unsafe { libc::kill(kid, libc::SIGSTOP) };
    std::thread::sleep(Duration::from_millis(300));
    // SAFETY: as above.
    unsafe { libc::kill(kid, libc::SIGCONT) };
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(st) = child.try_wait().unwrap() {
            return (st.code(), started.elapsed());
        }
        if Instant::now() > end {
            // SAFETY: cleanup of processes this test started.
            unsafe { libc::kill(kid, libc::SIGKILL) };
            let _ = child.kill();
            let _ = child.wait();
            return (None, started.elapsed());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn rv3_a_stopped_and_continued_stock_still_times_out_plain() {
    let (code, took) = stopped_and_continued(false);
    assert_eq!(code, Some(124), "still running after {took:?}");
}

#[test]
fn rv3_a_stopped_and_continued_stock_still_times_out_json() {
    let (code, took) = stopped_and_continued(true);
    assert_eq!(code, Some(30), "still running after {took:?}");
}
