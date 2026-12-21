//! The native `exec-out` and `devices [-l]` paths of the adb2 binary against a scripted fake adb
//! server, and their fall-back to stock adb. Wire bytes are captures of stock adb 1.0.41
//! (bench/probes/capture_stock.py, bench/probes/captures/{c,d,e,f,g}); expected stdout/stderr/exit
//! status are what stock printed in the same captures (`client/commandline.cpp:1491-1499`,
//! `:1750-1766`, `:1810-1835` at android-17.0.0_r2).

#[path = "../../adb2-core/tests/fake_server.rs"]
mod fake_server;

#[path = "support/hermetic.rs"]
mod hermetic;
use fake_server::*;
use hermetic::Hermetic;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const DEVICES_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/c/conn2.c2s");
const DEVICES_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/c/conn2.s2c");
const DEVICES_L_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/d/conn2.c2s");
const DEVICES_L_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/d/conn2.s2c");
const EXEC_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/e/conn2.c2s");
const EXEC_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/e/conn2.s2c");
const NOSUCH_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/f/conn2.c2s");
const NOSUCH_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/f/conn2.s2c");
const MULTI_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/g/conn2.c2s");
const MULTI_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/g/conn2.s2c");
const TPORT_LEN: usize = 4 + 31;
#[cfg(target_os = "macos")]
const STRERROR_0: &str = "Undefined error: 0";
#[cfg(all(unix, not(target_os = "macos")))]
const STRERROR_0: &str = "Success";
#[cfg(windows)]
const STRERROR_0: &str = "No error";
const EXEC_ARGS: [&str; 6] = ["-s", "emulator-5574", "exec-out", "echo", "a b", "c'd"];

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
    let d = std::env::temp_dir().join(format!("adb2-execdev-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

#[cfg(unix)]
fn fake_stock(dir: &Path) {
    let p = dir.join("adb");
    std::fs::write(
        &p,
        "#!/bin/sh\necho STOCK\nfor a in \"$@\"; do echo \"arg:$a\"; done\nexit 9\n",
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn adb2(args: &[&str], envs: &[(&str, &str)], stdin: &[u8], stock_dir: &Path) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
    c.hermetic();
    c.args(args)
        .env_remove("ADB_SERVER_SOCKET")
        .env_remove("ANDROID_ADB_SERVER_ADDRESS")
        .env_remove("ANDROID_SERIAL")
        .env_remove("ADB2_JSON")
        .env_remove("ADB2_STOCK_ADB")
        .env("HOME", "/nonexistent-home") // no real SDK adb may be found (#105)
        .env_remove("ANDROID_HOME")
        .env("LOCALAPPDATA", "/nonexistent-localappdata")
        .env_remove("ANDROID_SDK_ROOT")
        .env_remove("ADB2_VIA_LOG")
        .env("PATH", stock_dir)
        .envs(envs.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn().unwrap();
    let mut si = child.stdin.take().unwrap();
    let data = stdin.to_vec();
    let w = std::thread::spawn(move || {
        let _ = si.write_all(&data);
    });
    let o = child.wait_with_output().unwrap();
    let _ = w.join();
    o
}

/// The text part of a captured `OKAY{len:04x}{text}` reply.
fn text(reply: &[u8]) -> &[u8] {
    &reply[8..]
}

#[cfg(unix)]
fn closed_port() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port().to_string()
}

#[cfg(unix)]
fn assert_ran_stock(o: &Output, argv: &[&str]) {
    let mut want = String::from("STOCK\n");
    for a in argv {
        want += &format!("arg:{a}\n");
    }
    assert_eq!(String::from_utf8_lossy(&o.stdout), want);
    assert_eq!(o.status.code(), Some(9));
}

fn exec_script(after_request: Vec<Step>) -> Vec<Step> {
    let mut v = vec![
        expect(&EXEC_C2S[..TPORT_LEN]),
        send(&EXEC_S2C[..12]),
        expect(&EXEC_C2S[TPORT_LEN..]),
        send(b"OKAY"),
    ];
    v.extend(after_request);
    v
}

#[test]
fn exec_out_streams_binary_exactly_and_exits_zero() {
    let t = tempdir("exec1");
    let blob: Vec<u8> = (0..=255u8).cycle().take(200_000).collect();
    let f = Fake::start_v(vec![exec_script(vec![send(&blob)])]);
    let port = f.addr.port().to_string();
    let mut argv = vec!["-P", port.as_str()];
    argv.extend(EXEC_ARGS);
    let o = adb2(&argv, &[], b"", &t);
    assert_eq!(o.status.code(), Some(0));
    assert!(
        o.stdout == blob,
        "stdout differs ({} bytes)",
        o.stdout.len()
    );
    assert!(o.stderr.is_empty());
    f.finish();
}

#[test]
fn exec_out_ignores_stdin_like_stock() {
    // stock never reads stdin for exec-out (commandline.cpp:1830-1834): nothing may be sent
    let t = tempdir("exec2");
    let f = Fake::start_v(vec![exec_script(vec![
        Step::ExpectSilence(200),
        send(b"out"),
    ])]);
    let port = f.addr.port().to_string();
    let mut argv = vec!["-P", port.as_str()];
    argv.extend(EXEC_ARGS);
    let o = adb2(&argv, &[], b"this must not reach the device", &t);
    assert_eq!((o.status.code(), &o.stdout[..]), (Some(0), &b"out"[..]));
    f.finish();
}

#[test]
fn exec_out_device_selection_errors_are_stock_text_and_255() {
    // captures f and g; stock printed exactly `error: <server message>\n` and returned -1
    for (name, req, rep, args, msg) in [
        (
            "nosuch",
            NOSUCH_C2S,
            NOSUCH_S2C,
            vec!["-s", "nosuch", "exec-out", "true"],
            "error: device 'nosuch' not found\n",
        ),
        (
            "multi",
            MULTI_C2S,
            MULTI_S2C,
            vec!["exec-out", "true"],
            "error: more than one device/emulator\n",
        ),
    ] {
        let t = tempdir(name);
        #[cfg(unix)]
        fake_stock(&t);
        let f = Fake::start_v(vec![vec![expect(req), send(rep)]]);
        let port = f.addr.port().to_string();
        let log = t.join("via.log");
        let mut argv = vec!["-P", port.as_str()];
        argv.extend(args);
        let o = adb2(&argv, &[("ADB2_VIA_LOG", log.to_str().unwrap())], b"", &t);
        assert_eq!(String::from_utf8_lossy(&o.stderr), msg, "{name}");
        assert_eq!((o.status.code(), o.stdout.len()), (Some(255), 0), "{name}");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "native\n", "{name}");
        f.finish();
    }
}

#[test]
fn exec_out_failure_after_the_request_is_reported_not_retried() {
    for (name, after) in [
        ("fail", vec![send(b"FAIL000bunknown svc")]),
        ("eof", vec![]),
    ] {
        let t = tempdir(name);
        #[cfg(unix)]
        fake_stock(&t);
        let mut script = exec_script(vec![]);
        script.pop(); // no OKAY
        script.extend(after);
        let f = Fake::start_v(vec![script]);
        let port = f.addr.port().to_string();
        let mut argv = vec!["-P", port.as_str()];
        argv.extend(EXEC_ARGS);
        let o = adb2(&argv, &[], b"", &t);
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert_eq!(
            (name, o.status.code(), o.stdout.len()),
            (name, Some(255), 0)
        );
        // full text: stock's adb_status (adb_client.cpp:134-153); strerror(0) after a clean EOF
        let want = if name == "fail" {
            "error: unknown svc\n".to_owned()
        } else {
            format!("error: protocol fault (couldn't read status): {STRERROR_0}\n")
        };
        assert_eq!(err, want, "{name}");
        f.finish();
    }
}

#[test]
fn exec_out_cut_stream_still_exits_zero() {
    // stock ignores how the stream ended (copy_to_file result unused, commandline.cpp:1833-1835)
    let t = tempdir("exec5");
    let f = Fake::start_v(vec![exec_script(vec![send(b"partial")])]);
    let port = f.addr.port().to_string();
    let mut argv = vec!["-P", port.as_str()];
    argv.extend(EXEC_ARGS);
    let o = adb2(&argv, &[], b"", &t);
    assert_eq!((o.status.code(), &o.stdout[..]), (Some(0), &b"partial"[..]));
    f.finish();
}

#[cfg(unix)]
#[test]
fn exec_out_with_the_server_down_goes_to_stock() {
    let t = tempdir("exec6");
    fake_stock(&t);
    let port = closed_port();
    let mut argv = vec!["-P", port.as_str()];
    argv.extend(EXEC_ARGS);
    assert_ran_stock(&adb2(&argv, &[], b"", &t), &argv);
}

#[cfg(unix)]
#[test]
fn exec_out_usage_error_goes_to_stock() {
    let t = tempdir("exec7");
    fake_stock(&t);
    let argv = ["-P", "5999", "exec-out"];
    assert_ran_stock(&adb2(&argv, &[], b"", &t), &argv);
}

#[test]
fn devices_prints_header_reply_and_a_trailing_newline() {
    // stock: printf("List of devices attached\n") then printf("%s\n", reply)
    // (commandline.cpp:1765 and adb_query_command :1491-1499)
    for (name, args, req, rep) in [
        ("short", vec!["devices"], DEVICES_C2S, DEVICES_S2C),
        ("long", vec!["devices", "-l"], DEVICES_L_C2S, DEVICES_L_S2C),
    ] {
        let t = tempdir(name);
        let f = Fake::start_v(vec![vec![expect(req), send(rep)]]);
        let port = f.addr.port().to_string();
        let log = t.join("via.log");
        let mut argv = vec!["-P", port.as_str()];
        argv.extend(args);
        let o = adb2(&argv, &[("ADB2_VIA_LOG", log.to_str().unwrap())], b"", &t);
        let mut want = b"List of devices attached\n".to_vec();
        want.extend_from_slice(text(rep));
        want.push(b'\n');
        assert_eq!(o.stdout, want, "{name}");
        assert_eq!((o.status.code(), o.stderr.len()), (Some(0), 0), "{name}");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "native\n", "{name}");
        f.finish();
    }
}

#[test]
fn devices_with_no_device_is_header_and_blank_line() {
    // stock with an empty server (observed): "List of devices attached\n\n"
    let t = tempdir("dev3");
    let f = Fake::start_v(vec![vec![expect(DEVICES_C2S), send(b"OKAY0000")]]);
    let port = f.addr.port().to_string();
    let o = adb2(&["-P", &port, "devices"], &[], b"", &t);
    assert_eq!(o.stdout, b"List of devices attached\n\n");
    assert_eq!(o.status.code(), Some(0));
    f.finish();
}

#[test]
fn devices_server_failure_prints_the_header_then_error_and_exits_1() {
    // stock prints the header before it queries; on failure `error: <msg>` and return 1
    let t = tempdir("dev4");
    let f = Fake::start_v(vec![vec![
        expect(DEVICES_C2S),
        send(b"FAIL000bunknown svc"),
    ]]);
    let port = f.addr.port().to_string();
    let o = adb2(&["-P", &port, "devices"], &[], b"", &t);
    assert_eq!(o.stdout, b"List of devices attached\n");
    assert_eq!(String::from_utf8_lossy(&o.stderr), "error: unknown svc\n");
    assert_eq!(o.status.code(), Some(1));
    f.finish();
}

#[cfg(unix)]
#[test]
fn devices_with_the_server_down_or_bad_usage_goes_to_stock() {
    let t = tempdir("dev5");
    fake_stock(&t);
    let port = closed_port();
    let argv = ["-P", port.as_str(), "devices", "-l"];
    assert_ran_stock(&adb2(&argv, &[], b"", &t), &argv);
    let argv = ["-P", port.as_str(), "devices", "-x"];
    assert_ran_stock(&adb2(&argv, &[], b"", &t), &argv);
}

#[cfg(unix)]
#[test]
fn via_log_says_stock_adb_when_devices_is_declined() {
    let t = tempdir("dev6");
    fake_stock(&t);
    let log = t.join("via.log");
    let port = closed_port();
    adb2(
        &["-P", &port, "devices"],
        &[("ADB2_VIA_LOG", log.to_str().unwrap())],
        b"",
        &t,
    );
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "stock-adb\n");
}

#[test]
fn exec_out_fail_message_is_written_raw() {
    let t = tempdir("raw");
    let f = Fake::start_v(vec![vec![
        expect(&EXEC_C2S[..TPORT_LEN]),
        send(&EXEC_S2C[..12]),
        expect(&EXEC_C2S[TPORT_LEN..]),
        send(b"FAIL0003\xff\xfeZ"),
    ]]);
    let port = f.addr.port().to_string();
    let mut argv = vec!["-P", port.as_str()];
    argv.extend(EXEC_ARGS);
    let o = adb2(&argv, &[], b"", &t);
    assert_eq!(o.stderr, b"error: \xff\xfeZ\n");
    assert_eq!(o.status.code(), Some(255));
    f.finish();
}

#[test]
fn bad_status_after_the_exec_request_prints_stock_text() {
    let t = tempdir("badstatus");
    let f = Fake::start_v(vec![vec![
        expect(&EXEC_C2S[..TPORT_LEN]),
        send(&EXEC_S2C[..12]),
        expect(&EXEC_C2S[TPORT_LEN..]),
        send(b"JUNK"),
    ]]);
    let port = f.addr.port().to_string();
    let mut argv = vec!["-P", port.as_str()];
    argv.extend(EXEC_ARGS);
    let o = adb2(&argv, &[], b"", &t);
    assert_eq!(
        String::from_utf8_lossy(&o.stderr),
        "error: protocol fault (status 4a 55 4e 4b?!)\n"
    );
    assert_eq!(o.status.code(), Some(255));
    f.finish();
}

/// A server that is not version 41 is stock's to kill and restart: adb2 must write no device or
/// query request, and stock gets the original argv.
#[cfg(unix)]
#[test]
fn stale_server_version_goes_to_stock_before_any_request() {
    for (name, argv_tail) in [
        ("exec", vec!["exec-out", "true"]),
        ("devices", vec!["devices"]),
        ("devices-l", vec!["devices", "-l"]),
        ("shell", vec!["shell", "true"]),
    ] {
        let t = tempdir(&format!("stale-{name}"));
        fake_stock(&t);
        let f = Fake::start(vec![vec![
            expect(b"000chost:version"),
            send(b"OKAY00040028"),
        ]]);
        let port = f.addr.port().to_string();
        let log = t.join("via.log");
        let mut argv = vec!["-P", port.as_str()];
        argv.extend(argv_tail);
        let o = adb2(&argv, &[("ADB2_VIA_LOG", log.to_str().unwrap())], b"", &t);
        assert_ran_stock(&o, &argv);
        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            "stock-adb\n",
            "{name}"
        );
        f.finish();
    }
}
