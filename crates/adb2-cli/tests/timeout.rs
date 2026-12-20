#![cfg(unix)]
//! `--timeout <ms>` (ticket #31): bounds the whole run in plain and JSON mode, for native streams
//! (scripted fake server that sends some output and goes silent) and for stock passthrough (fake
//! stock shell scripts that sleep). Plain mode without the flag is untouched (the other suites).
//! Envelopes are parsed with serde_json; wire bytes follow `bench/probes/captures` (see
//! json_mode.rs for their provenance).

#[path = "../../adb2-core/tests/fake_server.rs"]
mod fake_server;

use fake_server::*;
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
    c.args(args)
        .env_remove("ADB_SERVER_SOCKET")
        .env_remove("ANDROID_ADB_SERVER_ADDRESS")
        .env_remove("ANDROID_ADB_SERVER_PORT")
        .env_remove("ANDROID_SERIAL")
        .env_remove("ADB2_JSON")
        .env_remove("ADB2_TIMEOUT_MS")
        .env_remove("ADB2_STOCK_ADB")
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
fn adb2_timeout_ms_does_not_cut_an_interactive_or_unbounded_plan_but_the_flag_does() {
    let t = tempdir("envint");
    stock(&t, "sleep 1\necho done");
    for args in [&["logcat"][..], &["shell"][..], &["track-devices"][..]] {
        let (o, took) = run_to_files(args, &[("ADB2_TIMEOUT_MS", "300")], &t);
        assert_eq!(o.status.code(), Some(0), "{args:?}: {}", stderr(&o));
        assert_eq!(o.stdout, b"done\n", "{args:?}");
        assert!(took >= Duration::from_millis(900), "{args:?} {took:?}");
    }
    // a bounded form is still bounded by the environment, and the flag cuts any plan
    let (o, _) = run_to_files(&["get-state"], &[("ADB2_TIMEOUT_MS", "300")], &t);
    assert_eq!(o.status.code(), Some(124));
    let (o, _) = run_to_files(&["--timeout", "300", "logcat"], &[], &t);
    assert_eq!(o.status.code(), Some(124));
}

#[test]
fn every_default_terminating_signal_is_forwarded_to_stock() {
    for (name, sig) in [
        ("USR1", libc::SIGUSR1),
        ("USR2", libc::SIGUSR2),
        ("QUIT", libc::SIGQUIT),
        ("ALRM", libc::SIGALRM),
    ] {
        let t = tempdir(&format!("fwd{name}"));
        let marker = t.join("done");
        stock(&t, &format!("sleep 2\ntouch {}", marker.display()));
        let child = command(&["--timeout", "20000", "install", "x"], &[], &t)
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(400));
        // SAFETY: plain kill(2) on the pid of the child this test spawned.
        unsafe { libc::kill(child.id() as i32, sig) };
        let _ = child.wait_with_output().unwrap();
        std::thread::sleep(Duration::from_millis(2200));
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
    ] {
        let t = tempdir(&format!("core{name}"));
        stock(&t, &format!("kill -{name} $$"));
        let (o, _) = run(&["--timeout", "20000", "install", "x"], &[], &t);
        assert_eq!(o.status.signal(), None, "{name}: adb2 must not crash too");
        assert_eq!(o.status.code(), Some(code), "{name}");
    }
}

/// An interactive stock that put the tty in raw mode and is stopped by the timeout leaves nothing
/// to restore it: adb2 does, from what it saved before the spawn.
#[test]
fn a_timeout_restores_the_terminal_stock_left_raw() {
    let t = tempdir("tty");
    stock(&t, "stty raw -echo\nsleep 5");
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
    let lflag = |fd: i32| {
        // SAFETY: tcgetattr on an open tty fd into zeroed storage.
        unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            assert_eq!(libc::tcgetattr(fd, &mut t), 0);
            t.c_lflag
        }
    };
    let before = lflag(slave);
    assert!(before & libc::ICANON != 0 && before & libc::ECHO != 0);
    let mut c = command(&["--timeout", "800", "shell"], &[], &t);
    // SAFETY: the stdio takes ownership of a dup of the slave; the test keeps `slave` open.
    c.stdin(unsafe { <Stdio as std::os::fd::FromRawFd>::from_raw_fd(libc::dup(slave)) });
    let st = c.spawn().unwrap().wait().unwrap();
    assert_eq!(st.code(), Some(124));
    let after = lflag(slave);
    assert_eq!(
        (after & libc::ICANON != 0, after & libc::ECHO != 0),
        (true, true),
        "terminal left raw"
    );
    // SAFETY: closing the two fds opened above.
    unsafe {
        libc::close(master);
        libc::close(slave);
    }
}
