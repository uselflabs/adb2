//! `adb2 wait boot` and `adb2 wait log` (issue #35, PR 1), through the binary. Two stand-ins: a
//! stock `adb` shell stub that answers its Nth call from a script of answers and logs its argv, and
//! the scripted fake adb server for the native one-stream route. Device output literals are
//! captures (`adb2-core/tests/fixtures/wait/`, Android 17 emulator).
#![cfg(unix)]

#[path = "support/envelope.rs"]
mod envelope;
#[path = "../../adb2-core/tests/fake_server.rs"]
mod fake_server;
#[path = "support/hermetic.rs"]
mod hermetic;

use adb2_core::wait::{Kind, LogSpec, loop_script, native_script, rounds_for};
use fake_server::*;
use hermetic::Hermetic;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SENTINEL: &str = "@@test-sentinel@@";
const FEATURES_REQ: &[u8] = b"0022host-serial:emulator-5572:features";
const FEATURES_OK: &[u8] = b"OKAY0015shell_v2,cmd,stat_v2,abb";
const TPORT_REQ: &[u8] = b"001fhost:tport:serial:emulator-5572";
const TPORT_OK: &[u8] = b"OKAY\x01\0\0\0\0\0\0\0";
const CLOSE: &[u8] = b"\x04\0\0\0\0";
const T0: &str = "1797858683.766410776";
const LINE: &str = "12-21 20:11:23.789  5223  5223 I adb2wait: mark-fixture-1";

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
    let d = std::env::temp_dir().join(format!("adb2-wait-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

fn fixture(p: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../adb2-core/tests/fixtures/wait/{p}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// One stock answer: stdout, stderr, exit status.
type Answer<'a> = (&'a str, &'a str, i32);

/// A stock `adb` that logs its argv (one line per call, args joined by `|`) and answers its Nth
/// call with the Nth answer, the last one for every call after that.
fn stock_stub(dir: &Path, answers: &[Answer]) {
    let mut body = format!(
        "#!/bin/sh\nPATH=/usr/bin:/bin\nIFS='|'; printf '%s\\n' \"$*\" >> '{0}/calls.log'\nunset IFS\nn=$(wc -l < '{0}/calls.log' | tr -d ' ')\ncase $n in\n",
        dir.display()
    );
    for (i, (out, err, rc)) in answers.iter().enumerate() {
        std::fs::write(dir.join(format!("a{i}.out")), out).unwrap();
        std::fs::write(dir.join(format!("a{i}.err")), err).unwrap();
        let pat = if i + 1 == answers.len() {
            "*".to_owned()
        } else {
            (i + 1).to_string()
        };
        body.push_str(&format!(
            "{pat}) cat '{0}/a{i}.out'; cat '{0}/a{i}.err' >&2; exit {rc};;\n",
            dir.display()
        ));
    }
    body.push_str("esac\n");
    install(dir, &body);
}

fn install(dir: &Path, body: &str) {
    let p = dir.join("adb");
    std::fs::write(&p, body).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn calls(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("calls.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn adb2(args: &[&str], stock_dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(args)
        .path_stock()
        .env("PATH", stock_dir)
        .env("ADB2_TEST_SENTINEL", SENTINEL)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn env_json(o: &Output) -> Value {
    envelope::assert_no_duplicate_keys(&o.stdout, "wait envelope");
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| {
        panic!(
            "not one JSON object: {e}: {} / {}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    })
}

fn packet(id: u8, data: &[u8]) -> Vec<u8> {
    let mut v = vec![id];
    v.extend_from_slice(&(data.len() as u32).to_le_bytes());
    v.extend_from_slice(data);
    v
}

fn svc(cmd: &str) -> Vec<u8> {
    let s = format!("shell,v2,raw:{cmd}");
    format!("{:04x}{s}", s.len()).into_bytes()
}

fn round(out: &str) -> Vec<u8> {
    packet(
        1,
        format!("{SENTINEL} B boot\n{out}\n{SENTINEL} E boot 0\n").as_bytes(),
    )
}

fn boot_loop(timeout_ms: u64, interval_ms: u64) -> String {
    loop_script(
        SENTINEL,
        &[("boot", "getprop sys.boot_completed")],
        rounds_for(timeout_ms, interval_ms),
        interval_ms,
    )
}

/// version check, features, then the shell connection: `body` is what the server does after OKAY.
fn native_conns(cmd: &str, body: Vec<Step>) -> Vec<Vec<Step>> {
    let mut shell = vec![
        expect(TPORT_REQ),
        send(TPORT_OK),
        Step::Expect(svc(cmd)),
        send(b"OKAY"),
        expect(CLOSE),
    ];
    shell.extend(body);
    vec![vec![expect(FEATURES_REQ), send(FEATURES_OK)], shell]
}

const STOCK_BOOT: &str = "-s|emu-1|shell|-n|getprop sys.boot_completed";

// ---- usage: nothing runs ----

#[test]
fn usage_errors_run_nothing_and_say_where_global_options_go() {
    let t = tempdir("u");
    stock_stub(&t, &[("1\n", "", 0)]);
    let cases: &[&[&str]] = &[
        &["wait"],
        &["wait", "nope"],
        &["wait", "boot", "extra"],
        &["wait", "boot", "--timeout", "5"],
        &["wait", "boot", "--interval-ms", "10"],
        &["wait", "boot", "--interval-ms", "x"],
        &["wait", "log"],
        &["wait", "log", "a", "b"],
        &["wait", "log", ""],
        &["wait", "log", "--tag", "a b", "x"],
        &["wait", "log", "--tag"],
        &["wait", "log", "-x"],
        &["wait", "log", "x", "--tag", "adbd"],
        &["wait", "log", "x", "--tag", "adbd:V"],
        &["--via", "agent", "wait", "boot"],
    ];
    for args in cases {
        let o = adb2(args, &t);
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        let mut j: Vec<&str> = vec!["--json"];
        j.extend(*args);
        let o = adb2(&j, &t);
        assert_eq!(o.status.code(), Some(2), "{j:?}");
        let v = env_json(&o);
        assert_eq!(
            (v["ok"].clone(), v["error"]["kind"].clone()),
            (json!(false), json!("usage")),
            "{j:?}"
        );
    }
    let o = adb2(&["--json", "wait", "boot", "--timeout", "5"], &t);
    let m = env_json(&o)["error"]["message"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        m.contains("global options such as --timeout go before `wait`"),
        "{m}"
    );
    let o = adb2(&["--json", "wait", "log", "x", "--tag", "adbd"], &t);
    let m = env_json(&o)["error"]["message"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(m.contains("adbd logs every service request"), "{m}");
    assert!(
        calls(&t).is_empty(),
        "usage errors ran stock: {:?}",
        calls(&t)
    );
}

#[test]
fn a_regex_that_starts_with_a_dash_follows_a_double_dash() {
    let t = tempdir("dd");
    stock_stub(
        &t,
        &[
            (&format!("{T0}\n"), "", 0),
            (
                std::str::from_utf8(&fixture("emulator/logcat_match.txt")).unwrap(),
                "",
                0,
            ),
        ],
    );
    let o = adb2(&["--via", "stock", "wait", "log", "--", "-x-y"], &t);
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&o.stdout), format!("{LINE}\n"));
}

#[test]
fn under_the_name_adb_wait_goes_to_stock_untouched() {
    use std::os::unix::process::CommandExt;
    let t = tempdir("a0");
    stock_stub(&t, &[("stock says hi\n", "", 0)]);
    let o = Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .arg0("adb")
        .args(["wait", "boot"])
        .path_stock()
        .env("PATH", &*t)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "stock says hi\n");
    assert_eq!(calls(&t), vec!["wait|boot".to_owned()]);
}

/// Under the name `adb`, `wait` has no row of its own: it is the `*` stock hand-off, so the
/// envelope is `op` `wait`, `via` `stock-adb`, status 20 with no `fallback_reason` (in particular
/// none that points at `--via agent`, which `wait` does not have).
#[test]
fn under_the_name_adb_wait_is_a_plain_stock_hand_off_envelope() {
    use std::os::unix::process::CommandExt;
    let t = tempdir("a1");
    stock_stub(&t, &[("", "adb: unknown command wait\n", 1)]);
    let o = Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .arg0("adb")
        .args(["--json", "wait", "boot"])
        .path_stock()
        .env("PATH", &*t)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    // `wait` has no row of its own under this name: it is the `*` stock hand-off, with no
    // `fallback_reason` (stock is that row's own route)
    let v = env_json(&o);
    assert_eq!(
        (v["op"].clone(), v["via"].clone(), v["status"].clone()),
        (json!("wait"), json!("stock-adb"), json!(20)),
        "{v}"
    );
    assert!(v.get("fallback_reason").is_none(), "{v}");
    assert_eq!(calls(&t), vec!["wait|boot".to_owned()]);
}

// ---- wait boot, stock route ----

#[test]
fn boot_polls_until_the_property_is_one_and_waits_for_a_device_that_is_not_there_yet() {
    let t = tempdir("b1");
    stock_stub(
        &t,
        &[
            ("", "adb: device 'emu-1' not found\n", 1),
            ("0\n", "", 0),
            ("1\n", "", 0),
        ],
    );
    let o = adb2(
        &[
            "--json",
            "-s",
            "emu-1",
            "--timeout",
            "10000",
            "wait",
            "boot",
            "--interval-ms",
            "50",
        ],
        &t,
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = env_json(&o);
    assert_eq!(v["op"], "wait boot");
    assert_eq!(v["ok"], true);
    assert_eq!(v["via"], "stock-adb");
    assert!(
        v["fallback_reason"]
            .as_str()
            .unwrap()
            .contains("stock poll recipe")
    );
    assert_eq!(
        (v["serial"].clone(), v["boot_completed"].clone()),
        (json!("emu-1"), json!(true))
    );
    assert_eq!(
        (
            v["polls"].clone(),
            v["interval_ms"].clone(),
            v["status"].clone()
        ),
        (json!(3), json!(50), json!(0))
    );
    assert!(v["waited_ms"].as_u64().unwrap() >= 100, "{v}");
    assert_eq!(calls(&t), vec![STOCK_BOOT; 3]);
}

#[test]
fn boot_plain_mode_prints_nothing_and_exits_zero() {
    let t = tempdir("b2");
    stock_stub(&t, &[("1\n", "", 0)]);
    let o = adb2(&["-s", "emu-1", "wait", "boot"], &t);
    assert_eq!(
        (o.status.code(), o.stdout.len(), o.stderr.len()),
        (Some(0), 0, 0)
    );
}

#[test]
fn boot_timeout_is_30_in_json_and_124_in_plain_with_the_last_round() {
    let t = tempdir("b3");
    stock_stub(&t, &[("0\n", "", 0)]);
    let o = adb2(
        &[
            "--json",
            "-s",
            "emu-1",
            "--timeout",
            "400",
            "wait",
            "boot",
            "--interval-ms",
            "100",
        ],
        &t,
    );
    assert_eq!(o.status.code(), Some(30));
    let v = env_json(&o);
    assert_eq!(
        (
            v["ok"].clone(),
            v["error"]["kind"].clone(),
            v["status"].clone()
        ),
        (json!(false), json!("timeout"), json!(30))
    );
    assert_eq!(v["last"], json!({"boot_completed": false}));
    assert!(v["polls"].as_u64().unwrap() >= 2, "{v}");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("timed out after 400 ms")
    );
    let o = adb2(
        &[
            "-s",
            "emu-1",
            "--timeout",
            "400",
            "wait",
            "boot",
            "--interval-ms",
            "100",
        ],
        &t,
    );
    assert_eq!(o.status.code(), Some(124));
    assert!(String::from_utf8_lossy(&o.stderr).contains("timed out after 400 ms"));
}

#[test]
fn boot_without_a_timeout_says_which_default_applied() {
    let t = tempdir("b4");
    stock_stub(&t, &[("0\n", "", 0)]);
    // ADB2_TIMEOUT_MS is the override channel; without it the per-kind default (180 s) applies
    let o = Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(["--json", "-s", "emu-1", "wait", "boot"])
        .path_stock()
        .env("PATH", &*t)
        .env("ADB2_TIMEOUT_MS", "300")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(30));
    // the env value is an explicit budget: no default note
    assert_eq!(env_json(&o)["error"]["message"], "timed out after 300 ms");
}

#[test]
fn boot_stops_at_once_on_errors_that_waiting_cannot_fix() {
    let t = tempdir("b5");
    stock_stub(&t, &[("", "adb: more than one device/emulator\n", 1)]);
    let o = adb2(&["--json", "wait", "boot"], &t);
    assert_eq!(o.status.code(), Some(11));
    assert_eq!(env_json(&o)["error"]["kind"], "multiple_devices");
    assert_eq!(calls(&t).len(), 1);
}

/// `absent()` decides which typed selection errors `wait boot` waits out: the device may still
/// appear (no device, not found, offline), but nothing waits fixes an unauthorized or ambiguous one.
#[test]
fn boot_waits_out_absent_kinds_and_stops_at_once_on_the_others() {
    let keep_waiting: &[&str] = &[
        "error: no devices/emulators found\n",
        "adb: device 'emu-1' not found\n",
        "error: device offline\n",
    ];
    for err in keep_waiting {
        let t = tempdir("ab1");
        stock_stub(&t, &[("", err, 1), ("1\n", "", 0)]);
        let o = adb2(
            &[
                "--json",
                "-s",
                "emu-1",
                "wait",
                "boot",
                "--interval-ms",
                "50",
            ],
            &t,
        );
        assert_eq!(
            o.status.code(),
            Some(0),
            "{err}: {}",
            String::from_utf8_lossy(&o.stdout)
        );
        assert_eq!(calls(&t).len(), 2, "{err}");
    }
    let stop_now: &[(&str, i32, &str)] = &[
        (
            "error: device unauthorized.\nThis adb server's $ADB_VENDOR_KEYS is not set\nTry 'adb kill-server' if that seems wrong.\nOtherwise check for a confirmation dialog on your device.\n",
            12,
            "unauthorized",
        ),
        (
            "adb: more than one device/emulator\n",
            11,
            "multiple_devices",
        ),
    ];
    for (err, status, kind) in stop_now {
        let t = tempdir("ab2");
        stock_stub(&t, &[("", err, 1), ("1\n", "", 0)]);
        let o = adb2(
            &[
                "--json",
                "-s",
                "emu-1",
                "wait",
                "boot",
                "--interval-ms",
                "50",
            ],
            &t,
        );
        assert_eq!(o.status.code(), Some(*status), "{kind}");
        assert_eq!(env_json(&o)["error"]["kind"], *kind);
        assert_eq!(calls(&t).len(), 1, "{kind}");
    }
}

// ---- wait log, stock route ----

#[test]
fn log_takes_the_device_clock_then_polls_since_it_and_prints_the_line() {
    let t = tempdir("l1");
    let hit = String::from_utf8(fixture("emulator/logcat_match.txt")).unwrap();
    stock_stub(
        &t,
        &[
            (&format!("{T0}\n"), "", 0),
            ("--------- beginning of main\n", "", 0),
            (&hit, "", 0),
        ],
    );
    let o = adb2(
        &[
            "--json",
            "-s",
            "emu-1",
            "--via",
            "stock",
            "wait",
            "log",
            "mark-fixture-1",
            "--tag",
            "adb2wait",
            "--interval-ms",
            "50",
        ],
        &t,
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = env_json(&o);
    assert_eq!(v["op"], "wait log");
    assert_eq!(v["fallback_reason"], "--via stock");
    assert_eq!(
        (
            v["line"].clone(),
            v["tag"].clone(),
            v["message"].clone(),
            v["since"].clone(),
            v["polls"].clone()
        ),
        (
            json!(LINE),
            json!("adb2wait"),
            json!("mark-fixture-1"),
            json!(T0),
            json!(2)
        )
    );
    let log = calls(&t);
    assert_eq!(log[0], "-s|emu-1|shell|-n|date +%s.%N");
    // the poll is anchored at the device clock of the first call and does not carry the regex text
    let mut text = String::new();
    for ch in "mark-fixture-1".bytes() {
        text.push_str(&format!("\\x{ch:02x}"));
    }
    assert_eq!(
        log[1],
        format!(
            "-s|emu-1|shell|-n|R=$(printf '{text}'); logcat -d -T '{T0}' -s 'adb2wait' -e \"$R\" -m 1"
        )
    );
    assert_eq!(log.len(), 3);
}

/// [M] adbd logs every service string, so a regex whose text is on the command line matched adbd's
/// own line at once. The stub plays adbd: it "logs" every command it is given and a poll prints
/// the logged line whenever the command text contains the marker.
#[test]
fn a_regex_that_matches_its_own_command_line_does_not_end_the_wait() {
    let t = tempdir("l2");
    install(
        &t,
        &format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\nIFS='|'; printf '%s\\n' \"$*\" >> '{0}/calls.log'; unset IFS\nfor last; do :; done\ncase \"$last\" in\n'date +%s.%N') echo {T0};;\n*adb2wait-mark*) echo \"{LINE}\";;\nesac\n",
            t.display()
        ),
    );
    let o = adb2(
        &[
            "--json",
            "-s",
            "emu-1",
            "--via",
            "stock",
            "--timeout",
            "500",
            "wait",
            "log",
            "adb2wait-mark",
            "--interval-ms",
            "100",
        ],
        &t,
    );
    assert_eq!(
        o.status.code(),
        Some(30),
        "self-matched: {}",
        String::from_utf8_lossy(&o.stdout)
    );
    for c in calls(&t) {
        assert!(!c.contains("adb2wait-mark"), "{c}");
    }
}

/// [M] adbd logs every service string, so a poll's own command line is in the log it reads. The
/// stub plays adbd: a poll whose command does not silence the `adbd` tag "finds" adbd's line for
/// that very command, whatever regex was asked for.
#[test]
fn a_regex_that_matches_adbds_own_log_of_the_poll_does_not_end_the_wait() {
    let t = tempdir("l2b");
    install(
        &t,
        &format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\nIFS='|'; printf '%s\\n' \"$*\" >> '{0}/calls.log'; unset IFS\nfor last; do :; done\ncase \"$last\" in\n'date +%s.%N') echo {T0};;\n*adbd:S*) ;;\n*) echo \"12-21 20:11:15.296   486   486 I adbd    : adbd service requested 'shell,v2,raw:$last'\";;\nesac\n",
            t.display()
        ),
    );
    for re in ["printf", "logcat", "service requested"] {
        let o = adb2(
            &[
                "--json",
                "-s",
                "emu-1",
                "--via",
                "stock",
                "--timeout",
                "400",
                "wait",
                "log",
                re,
                "--interval-ms",
                "100",
            ],
            &t,
        );
        assert_eq!(
            o.status.code(),
            Some(30),
            "{re}: {}",
            String::from_utf8_lossy(&o.stdout)
        );
    }
}

#[test]
fn a_failing_logcat_is_status_20_with_its_exit_code() {
    let t = tempdir("l3");
    stock_stub(&t, &[(&format!("{T0}\n"), "", 0), ("", "", 1)]);
    let o = adb2(
        &[
            "--json", "-s", "emu-1", "--via", "stock", "wait", "log", "x",
        ],
        &t,
    );
    // the stub stands in for a failing logcat (a bad regex aborts it with 134 on the device, [M]):
    // a non-zero logcat exit is no "not yet"
    assert_eq!(
        o.status.code(),
        Some(20),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = env_json(&o);
    assert_eq!(
        (v["ok"].clone(), v["exit_code"].clone()),
        (json!(false), json!(1))
    );
}

// ---- native route on the fake server ----

fn native_args<'a>(port: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let mut a = vec![
        "-P",
        port,
        "-s",
        "emulator-5572",
        "--via",
        "native",
        "--json",
    ];
    a.extend(extra);
    a
}

#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn boot_native_is_one_stream_that_the_client_closes_after_the_verdict() {
    let t = tempdir("n1");
    stock_stub(&t, &[("1\n", "", 0)]); // must stay unused
    let body = vec![
        send(&round("0")),
        Step::Sleep(60),
        send(&round("0")),
        Step::Sleep(60),
        send(&round("1")),
        // no exit packet: the client has to hang up by itself
        Step::ReadToEof,
    ];
    let f = Fake::start_v(native_conns(&boot_loop(10_000, 1000), body));
    let port = f.addr.port().to_string();
    let o = adb2(
        &native_args(
            &port,
            &[
                "--timeout",
                "10000",
                "wait",
                "boot",
                "--interval-ms",
                "1000",
            ],
        ),
        &t,
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = env_json(&o);
    assert_eq!(
        (v["via"].as_str(), v.get("fallback_reason")),
        (Some("native"), None)
    );
    assert_eq!(
        (
            v["boot_completed"].clone(),
            v["polls"].clone(),
            v["transport_id"].clone()
        ),
        (json!(true), json!(3), json!(1))
    );
    assert!(calls(&t).is_empty(), "native must not start stock");
    f.finish();
}

#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn boot_native_timeout_is_final_never_stock_never_reopened() {
    let t = tempdir("n2");
    stock_stub(&t, &[("1\n", "", 0)]);
    let body = vec![send(&round("0")), Step::ReadToEof];
    let f = Fake::start_v(native_conns(&boot_loop(600, 50), body));
    let port = f.addr.port().to_string();
    let o = adb2(
        &native_args(
            &port,
            &["--timeout", "600", "wait", "boot", "--interval-ms", "50"],
        ),
        &t,
    );
    assert_eq!(
        o.status.code(),
        Some(30),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = env_json(&o);
    assert_eq!(
        (
            v["error"]["kind"].clone(),
            v["via"].clone(),
            v["polls"].clone(),
            v["last"].clone()
        ),
        (
            json!("timeout"),
            json!("native"),
            json!(1),
            json!({"boot_completed": false})
        )
    );
    assert!(calls(&t).is_empty());
    f.finish();
}

#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn boot_native_cut_stream_is_protocol_14_and_is_not_reopened() {
    let t = tempdir("n3");
    stock_stub(&t, &[("1\n", "", 0)]);
    // the server hangs up after half a round: no exit packet, no verdict
    let f = Fake::start_v(native_conns(
        &boot_loop(10_000, 1000),
        vec![
            send(&round("0")),
            send(format!("{SENTINEL} B boot\n").as_bytes()),
        ],
    ));
    let port = f.addr.port().to_string();
    let o = adb2(
        &native_args(
            &port,
            &[
                "--timeout",
                "10000",
                "wait",
                "boot",
                "--interval-ms",
                "1000",
            ],
        ),
        &t,
    );
    assert_eq!(
        o.status.code(),
        Some(14),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = env_json(&o);
    assert_eq!(v["error"]["kind"], "protocol");
    assert_eq!(v["polls"], 1);
    assert!(calls(&t).is_empty());
    f.finish();
}

#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn boot_native_loop_that_exits_early_is_a_device_failure_not_a_timeout() {
    // review of #166, B2: the device loop was killed (143) long before the budget; the loop ending
    // on its own (exit 0) is the only exit that means "rounds ran out"
    for code in [143u8, 1] {
        let t = tempdir("n5");
        stock_stub(&t, &[("1\n", "", 0)]);
        let f = Fake::start_v(native_conns(
            &boot_loop(30_000, 1000),
            vec![send(&round("0")), send(&packet(3, &[code]))],
        ));
        let port = f.addr.port().to_string();
        let o = adb2(
            &native_args(
                &port,
                &[
                    "--timeout",
                    "30000",
                    "wait",
                    "boot",
                    "--interval-ms",
                    "1000",
                ],
            ),
            &t,
        );
        let out = String::from_utf8_lossy(&o.stdout).into_owned();
        assert_eq!(o.status.code(), Some(20), "{out}");
        let v = env_json(&o);
        assert_eq!(v["exit_code"], i64::from(code), "{out}");
        assert!(v.get("error").is_none(), "{out}");
        let m = v["message"].as_str().unwrap();
        assert!(m.contains(&format!("exited {code}")), "{m}");
        assert!(!m.contains("timed out"), "{m}");
        assert_eq!(v["polls"], 1);
        assert!(calls(&t).is_empty());
        f.finish();
    }
}

#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn boot_native_retries_setup_while_the_device_is_absent() {
    let t = tempdir("n4");
    let mut scripts = vec![
        version_conn(),
        // the server's own answer for a serial that is not connected yet, before any service request
        vec![
            expect(FEATURES_REQ),
            send(b"FAIL0020device 'emulator-5572' not found"),
        ],
        version_conn(),
    ];
    scripts.extend(native_conns(
        &boot_loop(10_000, 1000),
        vec![send(&round("1")), Step::ReadToEof],
    ));
    let f = Fake::start(scripts);
    let port = f.addr.port().to_string();
    let o = adb2(
        &native_args(
            &port,
            &[
                "--timeout",
                "10000",
                "wait",
                "boot",
                "--interval-ms",
                "1000",
            ],
        ),
        &t,
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    // the absent round counts as a poll, as it does on the stock route, and the clock started with the
    // wait, not with the attempt that found the device (stock: boot_polls_until_... above)
    let v = env_json(&o);
    assert_eq!(v["polls"], 2);
    assert!(
        v["waited_ms"].as_u64().unwrap() >= 100,
        "the 100 ms retry pause is in waited_ms: {v}"
    );
    f.finish();
}

#[test]
fn native_with_a_closed_port_is_a_server_error_and_does_not_hand_over() {
    let t = tempdir("n5");
    stock_stub(&t, &[("1\n", "", 0)]);
    let o = adb2(
        &[
            "--json",
            "--via",
            "native",
            "-s",
            "emulator-5572",
            "--timeout",
            "2000",
            "wait",
            "log",
            "x",
        ],
        &t,
    );
    assert_eq!(
        o.status.code(),
        Some(14),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    assert!(calls(&t).is_empty());
}

fn log_cmd(regex: &str, tag: Option<&str>, timeout_ms: u64, interval_ms: u64) -> String {
    let spec = LogSpec {
        regex: regex.into(),
        tag: tag.map(Into::into),
    };
    native_script(
        SENTINEL,
        &Kind::Log {
            spec,
            since: String::new(),
        },
        rounds_for(timeout_ms, interval_ms),
        interval_ms,
    )
}

fn log_round(out: &str, code: i32) -> Vec<u8> {
    packet(
        1,
        format!("{SENTINEL} B log\n{out}\n{SENTINEL} E log {code}\n").as_bytes(),
    )
}

fn start_line() -> Vec<u8> {
    packet(1, format!("{SENTINEL} T {T0}\n").as_bytes())
}

#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn log_native_polls_on_the_device_and_gives_the_same_envelope_as_stock() {
    let t = tempdir("n6");
    let hit = fixture("emulator/logcat_match.txt");
    let hit_text = std::str::from_utf8(&hit).unwrap();
    let body = || {
        vec![
            send(&start_line()),
            send(&log_round("--------- beginning of main\n", 0)),
            Step::Sleep(60),
            send(&log_round(hit_text, 0)),
            Step::ReadToEof,
        ]
    };
    let f = Fake::start_v(native_conns(
        &log_cmd("mark-fixture-1", Some("adb2wait"), 10_000, 1000),
        body(),
    ));
    let port = f.addr.port().to_string();
    let args = [
        "--timeout",
        "10000",
        "wait",
        "log",
        "mark-fixture-1",
        "--tag",
        "adb2wait",
        "--interval-ms",
        "1000",
    ];
    let n = adb2(&native_args(&port, &args), &t);
    assert_eq!(
        n.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&n.stdout)
    );
    f.finish();
    let nv = env_json(&n);
    assert_eq!(
        (nv["via"].clone(), nv["polls"].clone(), nv["since"].clone()),
        (json!("native"), json!(2), json!(T0))
    );
    // stock, same answers: t0, an empty poll, then the line
    stock_stub(
        &t,
        &[
            (&format!("{T0}\n"), "", 0),
            ("--------- beginning of main\n", "", 0),
            (hit_text, "", 0),
        ],
    );
    let s = adb2(
        &[
            "--json",
            "-s",
            "emu-1",
            "--via",
            "stock",
            "--timeout",
            "10000",
            "wait",
            "log",
            "mark-fixture-1",
            "--tag",
            "adb2wait",
            "--interval-ms",
            "1000",
        ],
        &t,
    );
    let sv = env_json(&s);
    assert_eq!(sv["polls"], 2);
    // the routes differ only in who ran and how long it took
    let strip = |mut v: Value| {
        for k in [
            "via",
            "fallback_reason",
            "duration_ms",
            "waited_ms",
            "transport_id",
            "serial",
        ] {
            v.as_object_mut().unwrap().remove(k);
        }
        v
    };
    assert_eq!(strip(nv), strip(sv));
    // and the lines are byte equal in plain mode
    let f = Fake::start_v(native_conns(
        &log_cmd("mark-fixture-1", Some("adb2wait"), 10_000, 1000),
        body(),
    ));
    let port = f.addr.port().to_string();
    let mut a = vec!["-P", &port, "-s", "emulator-5572", "--via", "native"];
    a.extend(args);
    let pn = adb2(&a, &t);
    assert_eq!(String::from_utf8_lossy(&pn.stdout), format!("{LINE}\n"));
    f.finish();
}

#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn log_native_timeout_and_a_failing_logcat_end_the_wait_without_stock() {
    let t = tempdir("n7");
    stock_stub(&t, &[("1\n", "", 0)]);
    // no line before the budget: 30, final
    let f = Fake::start_v(native_conns(
        &log_cmd("x", None, 600, 50),
        vec![
            send(&start_line()),
            send(&log_round("", 0)),
            Step::ReadToEof,
        ],
    ));
    let port = f.addr.port().to_string();
    let o = adb2(
        &native_args(
            &port,
            &[
                "--timeout",
                "600",
                "wait",
                "log",
                "x",
                "--interval-ms",
                "50",
            ],
        ),
        &t,
    );
    assert_eq!(
        o.status.code(),
        Some(30),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = env_json(&o);
    assert_eq!(
        (v["polls"].clone(), v["last"].clone()),
        (json!(1), json!({"since": T0}))
    );
    f.finish();
    // logcat itself failed (a bad regex): 20 with exit_code
    let f = Fake::start_v(native_conns(
        &log_cmd("x", None, 3000, 500),
        vec![
            send(&start_line()),
            send(&log_round("", 1)),
            Step::ReadToEof,
        ],
    ));
    let port = f.addr.port().to_string();
    let o = adb2(
        &native_args(&port, &["--timeout", "3000", "wait", "log", "x"]),
        &t,
    );
    assert_eq!(
        o.status.code(),
        Some(20),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = env_json(&o);
    assert_eq!(v["exit_code"], 1);
    assert!(v["message"].as_str().unwrap().contains("logcat exited 1"));
    assert!(calls(&t).is_empty());
    f.finish();
}
