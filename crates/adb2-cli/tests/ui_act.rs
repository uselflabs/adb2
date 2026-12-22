//! `adb2 ui tap` / `ui type` and `ui.tap` / `ui.type` through the binary, without a device (#37
//! PR 1). The point under test is the act phase: what is refused sends no `input`, and an `input`
//! request that was written is never written again. The screen is a hand-written document of the
//! shape `uiautomator dump` writes.
#![cfg(unix)]

#[path = "support/envelope.rs"]
mod envelope;
#[path = "support/hermetic.rs"]
mod hermetic;

use hermetic::Hermetic;
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SENTINEL: &str = "@@ui-test-sentinel@@";

const SCREEN: &str = r#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?><hierarchy rotation="0"><node index="0" text="OK" resource-id="android:id/button1" class="android.widget.Button" package="p" content-desc="" clickable="true" enabled="true" focused="false" bounds="[120,1233][968,1379]" /><node index="1" text="Off" resource-id="" class="android.view.View" package="p" content-desc="" clickable="true" enabled="false" focused="false" bounds="[0,0][9,9]" /><node index="2" text="Gone" resource-id="" class="android.view.View" package="p" content-desc="" clickable="true" enabled="true" focused="false" bounds="[221,2372][612,2361]" /><node index="3" text="Dup" resource-id="" class="android.view.View" package="p" content-desc="" clickable="true" enabled="true" focused="false" bounds="[0,0][2,2]" /><node index="4" text="Dup" resource-id="" class="android.view.View" package="p" content-desc="" clickable="true" enabled="true" focused="false" bounds="[0,2][2,4]" /><node index="5" text="" resource-id="p:id/field" class="android.widget.EditText" package="p" content-desc="" clickable="true" enabled="true" focused="true" bounds="[10,20][30,40]" /></hierarchy>"#;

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
    let d = std::env::temp_dir().join(format!("adb2-uiact-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

/// A device section as `adb2_core::helper::script` frames it.
fn section(name: &str, out: &str, rc: i32) -> String {
    format!("{SENTINEL} B {name}\n{out}\n{SENTINEL} E {name} {rc}\n")
}

fn dump_answer(screen: &str) -> String {
    section("dump", "UI hierchary dumped to: f", 0) + &section("xml", screen, 0)
}

/// A stock `adb` that answers the dump recipe with `screen` and everything else with `input`.
fn stock_stub(dir: &Path, screen: &str, input: &str) {
    std::fs::write(dir.join("dump"), dump_answer(screen)).unwrap();
    std::fs::write(dir.join("input"), input).unwrap();
    let body = format!(
        "#!/bin/sh\nPATH=/usr/bin:/bin\nprintf 'CALL %s\\n' \"$*\" >> '{d}/calls.log'\ncase \"$*\" in *uiautomator*) cat '{d}/dump';; *) cat '{d}/input';; esac\n",
        d = dir.display()
    );
    let p = dir.join("adb");
    std::fs::write(&p, body).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The stock calls that carried an `input` command.
fn input_calls(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("calls.log"))
        .unwrap_or_default()
        .split("CALL ")
        .filter(|c| c.contains("input "))
        .map(str::to_owned)
        .collect()
}

fn command(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
    c.hermetic()
        .path_stock()
        .env("PATH", dir)
        .env("ADB2_TEST_SENTINEL", SENTINEL)
        .env("ADB2_STATE_DIR", dir.join("state"))
        .env("ADB2_VIA_LOG", dir.join("via.log"))
        .env("ADB2_PHASE_LOG", dir.join("phase.log"))
        .stdin(Stdio::null());
    c
}

/// A run with no helper route: only the stock stub can be reached.
fn adb2(args: &[&str], dir: &Path) -> Output {
    command(dir)
        .env("ADB2_RESIDENT", "off")
        .args(args)
        .output()
        .unwrap()
}

fn envelope_of(o: &Output) -> Value {
    envelope::assert_no_duplicate_keys(&o.stdout, "ui envelope");
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| {
        panic!(
            "not one JSON object: {e}: {} {}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    })
}

fn ok_input() -> String {
    section("input", "", 0)
}

#[test]
fn tap_by_default_runs_the_stock_recipe_and_taps_the_centre_once() {
    let t = tempdir("a");
    stock_stub(&t, SCREEN, &ok_input());
    let o = adb2(&["-s", "emu-1", "--json", "ui", "tap", "--text", "OK"], &t);
    let v = envelope_of(&o);
    assert_eq!(o.status.code(), Some(0), "{v}");
    assert_eq!(v["op"], "ui tap");
    assert_eq!(v["ok"], true);
    assert_eq!(v["via"], "stock-adb");
    assert_eq!(v["act_via"], "stock-adb");
    assert!(v["fallback_reason"].is_string(), "{v}");
    assert_eq!(v["tapped"], serde_json::json!([544, 1306]));
    assert_eq!(v["target"]["clickable"], true);
    assert_eq!(v["effect"], "not_checked");
    let calls = input_calls(&t);
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(calls[0].starts_with("-s emu-1 shell -n "), "{calls:?}");
    assert!(calls[0].contains("input tap 544 1306"), "{calls:?}");
    // plain mode: silent success, like `adb shell input tap`
    let o = adb2(&["-s", "emu-1", "ui", "tap", "--text", "OK"], &t);
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stdout.is_empty() && o.stderr.is_empty(), "{o:?}");
}

#[test]
fn every_refused_tap_sends_no_input() {
    let t = tempdir("b");
    stock_stub(&t, SCREEN, &ok_input());
    for (text, kind, count) in [
        ("nope", "ui_no_match", 0),
        ("Dup", "ui_ambiguous", 2),
        ("Off", "ui_not_tappable", 1),
        ("Gone", "ui_not_tappable", 1),
    ] {
        let o = adb2(&["-s", "emu-1", "--json", "ui", "tap", "--text", text], &t);
        let v = envelope_of(&o);
        assert_eq!(o.status.code(), Some(20), "{text}: {v}");
        assert_eq!(v["error"]["kind"], kind, "{text}");
        assert_eq!(v["may_have_run"], false, "{text}");
        assert!(v.get("act_via").is_none(), "{text}: {v}");
        if kind != "ui_not_tappable" {
            assert_eq!(v["count"], count, "{text}");
            assert_eq!(v["matches"].as_array().unwrap().len(), count);
        }
    }
    // plain mode lists the matches of an ambiguous query on stderr
    let o = adb2(&["-s", "emu-1", "ui", "tap", "--text", "Dup"], &t);
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("2 nodes match"), "{err}");
    assert!(
        err.contains("\t1 1\t0,0,2,2\t") && err.contains("\t1 3\t0,2,2,4\t"),
        "{err}"
    );
    assert_eq!(input_calls(&t), Vec::<String>::new());
}

#[test]
fn a_cut_or_failed_input_is_reported_once_as_possibly_run() {
    for (name, answer, kind, status) in [
        ("cut", format!("{SENTINEL} B input\n"), "ui_unavailable", 14),
        (
            "failed",
            section("input", "Exception occurred while executing 'tap':", 255),
            "ui_input_failed",
            20,
        ),
        // an older `input` can report an error and still exit 0
        (
            "said",
            section("input", "Error: Unknown command: tap", 0),
            "ui_input_failed",
            20,
        ),
    ] {
        let t = tempdir(name);
        stock_stub(&t, SCREEN, &answer);
        let o = adb2(&["-s", "emu-1", "--json", "ui", "tap", "--text", "OK"], &t);
        let v = envelope_of(&o);
        assert_eq!(o.status.code(), Some(status), "{name}: {v}");
        assert_eq!(v["error"]["kind"], kind, "{name}");
        assert_eq!(v["may_have_run"], true, "{name}");
        assert_eq!(input_calls(&t).len(), 1, "{name}");
    }
}

#[test]
fn a_failed_read_is_reported_as_not_run() {
    let t = tempdir("c");
    stock_stub(&t, SCREEN, &ok_input());
    std::fs::write(
        t.join("dump"),
        section("dump", "ERROR: could not get idle state.", 0) + &section("xml", "", 1),
    )
    .unwrap();
    let o = adb2(&["-s", "emu-1", "--json", "ui", "tap", "--text", "OK"], &t);
    let v = envelope_of(&o);
    assert_eq!(v["error"]["kind"], "ui_not_idle");
    assert_eq!(v["may_have_run"], false);
    assert_eq!(input_calls(&t), Vec::<String>::new());
}

/// What the fake device does with a `shell,v2` request, after logging it.
#[derive(Clone, Copy)]
enum Shell {
    /// `input` succeeds and prints nothing
    Ok,
    /// the request is accepted and the stream then closes: written, outcome unknown
    Cut,
    /// accepted, then silence: only the caller's deadline ends it
    Stall,
}

type Log = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

/// An adb server with a device that runs a UI helper answering `screen`, and a shell. Returns the
/// port and every `shell,v2` service requested.
fn device(shell: Shell, screen: &'static str, state: PathBuf) -> (u16, Log) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let log = Log::default();
    let shells = log.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(s) = s else { return };
            let (state, shells) = (state.clone(), shells.clone());
            std::thread::spawn(move || serve_conn(s, shell, screen, &state, &shells));
        }
    });
    (port, log)
}

fn read_request(s: &mut std::net::TcpStream) -> Option<String> {
    use std::io::Read;
    let mut len = [0u8; 4];
    s.read_exact(&mut len).ok()?;
    let n = usize::from_str_radix(std::str::from_utf8(&len).ok()?, 16).ok()?;
    let mut b = vec![0u8; n];
    s.read_exact(&mut b).ok()?;
    String::from_utf8(b).ok()
}

fn serve_conn(mut s: std::net::TcpStream, shell: Shell, screen: &str, state: &Path, shells: &Log) {
    use std::io::{Read, Write};
    let Some(first) = read_request(&mut s) else {
        return;
    };
    if first == "host:version" {
        let _ = s.write_all(b"OKAY00040029");
        return;
    }
    if first.ends_with(":features") {
        let _ = s.write_all(b"OKAY0008shell_v2");
        return;
    }
    if !first.starts_with("host:tport:") {
        return;
    }
    let _ = s.write_all(b"OKAY\x01\0\0\0\0\0\0\0");
    let Some(service) = read_request(&mut s) else {
        return;
    };
    if service.starts_with("localabstract:adb2-ui-") {
        let _ = s.write_all(b"OKAY");
        helper(s, screen, state);
    } else if service.starts_with("shell,v2,raw:") {
        shells.lock().unwrap().push(service);
        let _ = s.write_all(b"OKAY");
        match shell {
            Shell::Ok => {
                let out = ok_input();
                let mut p = vec![1u8];
                p.extend((out.len() as u32).to_le_bytes());
                p.extend(out.bytes());
                p.extend([3, 1, 0, 0, 0, 0]);
                let _ = s.write_all(&p);
            }
            Shell::Cut => {}
            Shell::Stall => {
                let mut b = [0u8; 64];
                while s.read(&mut b).is_ok_and(|n| n > 0) {}
            }
        }
    }
}

/// The resident UI helper's side: the authenticated handshake, then every dump answers `screen`.
fn helper(mut s: std::net::TcpStream, screen: &str, state: &Path) {
    use adb2_proto::agent::STATUS_OK;
    use adb2_proto::auth::{Server as AuthServer, ServerHello};
    use sha2::Digest;
    use std::io::{Read, Write};
    let secret: [u8; 32] = std::fs::read(state.join("secret"))
        .unwrap()
        .try_into()
        .unwrap();
    let jar = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/adb2-ui.jar")).unwrap();
    let hello = ServerHello {
        version: 1,
        sha256: sha2::Sha256::digest(&jar).into(),
        boot_id: "boot-A".into(),
        abi: "ui-helper/1".into(),
    };
    let mut srv = AuthServer::new(secret, [7u8; 16], &hello);
    let _ = s.write_all(&srv.greeting());
    let mut buf = [0u8; 4096];
    let mut chan = loop {
        let n = s.read(&mut buf).unwrap_or(0);
        if n == 0 {
            return;
        }
        let mut out = Vec::new();
        match srv.feed(&buf[..n], &mut out) {
            Ok(Some(est)) => {
                let _ = s.write_all(&out);
                break est.channel;
            }
            Ok(None) => {}
            Err(_) => return,
        }
    };
    loop {
        let n = s.read(&mut buf).unwrap_or(0);
        if n == 0 {
            return;
        }
        let mut reqs = Vec::new();
        if chan.feed(&buf[..n], |f| reqs.push(f)).is_err() {
            return;
        }
        for f in reqs {
            // u32le slot_ttl_ms, then the document
            let mut v = 120_000u32.to_le_bytes().to_vec();
            v.extend(screen.bytes());
            let mut out = Vec::new();
            chan.seal(STATUS_OK, f.id, &v, &mut out).unwrap();
            let _ = s.write_all(&out);
        }
    }
}

fn on_device(port: u16, dir: &Path, args: &[&str]) -> Output {
    command(dir)
        .args(["-P", &port.to_string()])
        .args(args)
        .env_remove("ADB2_RESIDENT")
        .output()
        .unwrap()
}

#[test]
fn via_agent_reads_from_the_helper_and_taps_over_adb2s_own_shell() {
    let t = tempdir("n1");
    let (port, shells) = device(Shell::Ok, SCREEN, t.join("state"));
    let o = on_device(
        port,
        &t,
        &[
            "-s",
            "emu-1",
            "--json",
            "--via",
            "agent",
            "ui",
            "tap",
            "--id",
            "android:id/button1",
        ],
    );
    let v = envelope_of(&o);
    assert_eq!(o.status.code(), Some(0), "{v}");
    assert_eq!(
        (v["via"].as_str(), v["act_via"].as_str()),
        (Some("agent"), Some("native"))
    );
    let shells = shells.lock().unwrap();
    assert_eq!(shells.len(), 1, "{shells:?}");
    assert!(shells[0].contains("input tap 544 1306"), "{shells:?}");
}

#[test]
fn a_stream_cut_or_stalled_after_the_input_request_is_one_request_that_may_have_run() {
    for (name, shell, kind, status, extra) in [
        ("n2", Shell::Cut, "ui_unavailable", 14, &[][..]),
        (
            "n3",
            Shell::Stall,
            "timeout",
            30,
            &["--timeout", "1500"][..],
        ),
    ] {
        let t = tempdir(name);
        let (port, shells) = device(shell, SCREEN, t.join("state"));
        let mut args = vec!["-s", "emu-1", "--json", "--via", "agent"];
        args.extend(extra);
        args.extend(["ui", "tap", "--text", "OK"]);
        let o = on_device(port, &t, &args);
        let v = envelope_of(&o);
        assert_eq!(o.status.code(), Some(status), "{name}: {v}");
        assert_eq!(v["error"]["kind"], kind, "{name}: {v}");
        assert_eq!(v["may_have_run"], true, "{name}");
        assert_eq!(shells.lock().unwrap().len(), 1, "{name}");
    }
}

// ---- ui type ----

/// A marker that must appear only in the `input` command, never in anything adb2 prints or logs.
const SECRET: &str = "s3cret-Zq9";

/// Everything adb2 wrote apart from the device request: stdout, stderr and its own logs.
fn printed(o: &Output, dir: &Path) -> String {
    let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&o.stderr));
    for log in ["via.log", "phase.log"] {
        s.push_str(&std::fs::read_to_string(dir.join(log)).unwrap_or_default());
    }
    s
}

#[test]
fn type_writes_one_request_and_never_echoes_the_text() {
    let t = tempdir("ty1");
    stock_stub(&t, SCREEN, &ok_input());
    let o = adb2(&["-s", "emu-1", "--json", "ui", "type", SECRET], &t);
    let v = envelope_of(&o);
    assert_eq!(o.status.code(), Some(0), "{v}");
    assert_eq!(v["op"], "ui type");
    assert_eq!(v["length"], SECRET.len());
    assert_eq!(v["target"]["resource_id"], "p:id/field");
    assert_eq!(v["effect"], "not_checked");
    assert!(!printed(&o, &t).contains(SECRET), "{}", printed(&o, &t));
    let calls = input_calls(&t);
    assert_eq!(calls.len(), 1);
    assert!(calls[0].contains("input text 's3cret-Zq9'"), "{calls:?}");
    let o = adb2(&["-s", "emu-1", "ui", "type", SECRET], &t);
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stdout.is_empty() && o.stderr.is_empty(), "{o:?}");
}

#[test]
fn a_literal_percent_s_and_a_leading_dash_are_typed_not_rewritten() {
    let t = tempdir("ty2");
    stock_stub(&t, SCREEN, &ok_input());
    for args in [&["a%sb"][..], &["--", "--help"], &["-x"]] {
        let mut a = vec!["-s", "emu-1", "ui", "type"];
        a.extend(args);
        let o = adb2(&a, &t);
        assert_eq!(o.status.code(), Some(0), "{args:?}: {o:?}");
    }
    let calls = input_calls(&t);
    assert!(
        calls[0].contains("input text 'a%' && input text 'sb'"),
        "{calls:?}"
    );
    assert!(calls[1].contains("input text '--help'"), "{calls:?}");
    assert!(calls[2].contains("input text '-x'"), "{calls:?}");
}

#[test]
fn type_refusals_send_nothing_and_say_nothing_of_the_text() {
    let t = tempdir("ty3");
    stock_stub(&t, SCREEN, &ok_input());
    let long = SECRET.repeat(60);
    let bad = format!("{SECRET}\u{e9}");
    for text in [bad.as_str(), long.as_str()] {
        let o = adb2(&["-s", "emu-1", "--json", "ui", "type", text], &t);
        let v = envelope_of(&o);
        assert_eq!(o.status.code(), Some(2), "{v}");
        assert_eq!(v["error"]["kind"], "ui_text_unsupported");
        assert_eq!(v["may_have_run"], false);
        assert!(!printed(&o, &t).contains(SECRET));
        let o = adb2(&["-s", "emu-1", "ui", "type", text], &t);
        assert_eq!(o.status.code(), Some(2));
        assert!(!printed(&o, &t).contains(SECRET));
    }
    // checked before the device is contacted: not even the dump ran
    assert!(!t.join("calls.log").exists());
    for args in [
        &["ui", "type"][..],
        &["ui", "type", ""],
        &["ui", "type", "one", SECRET],
        &["ui", "type", "--nope", SECRET],
        &["ui", "type", "--text", SECRET],
    ] {
        let mut a = vec!["-s", "emu-1", "--json"];
        a.extend(args);
        let o = adb2(&a, &t);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {o:?}");
        assert!(
            !printed(&o, &t).contains(SECRET),
            "{args:?}: {}",
            printed(&o, &t)
        );
    }
    assert!(!t.join("calls.log").exists());

    // no node has input focus
    stock_stub(
        &t,
        &SCREEN.replace("focused=\"true\"", "focused=\"false\""),
        &ok_input(),
    );
    let o = adb2(&["-s", "emu-1", "--json", "ui", "type", SECRET], &t);
    let v = envelope_of(&o);
    assert_eq!(o.status.code(), Some(20), "{v}");
    assert_eq!(v["error"]["kind"], "ui_no_focus");
    assert_eq!(v["may_have_run"], false);
    assert!(!printed(&o, &t).contains(SECRET));
    assert_eq!(input_calls(&t), Vec::<String>::new());
}

#[test]
fn a_failed_type_does_not_repeat_what_the_device_printed() {
    let t = tempdir("ty4");
    stock_stub(
        &t,
        SCREEN,
        &section("input", &format!("bad: {SECRET}"), 255),
    );
    for args in [&["--json"][..], &[]] {
        let mut a = vec!["-s", "emu-1"];
        a.extend(args);
        a.extend(["ui", "type", SECRET]);
        let o = adb2(&a, &t);
        assert_ne!(o.status.code(), Some(0));
        assert!(!printed(&o, &t).contains(SECRET), "{}", printed(&o, &t));
    }
    // a cut stream, over adb2's own shell
    let t = tempdir("ty5");
    let (port, shells) = device(Shell::Cut, SCREEN, t.join("state"));
    let o = on_device(
        port,
        &t,
        &[
            "-s", "emu-1", "--json", "--via", "agent", "ui", "type", SECRET,
        ],
    );
    let v = envelope_of(&o);
    assert_eq!(v["may_have_run"], true, "{v}");
    assert_eq!(shells.lock().unwrap().len(), 1);
    assert!(!printed(&o, &t).contains(SECRET));
}

// ---- serve ----

/// One `serve` session fed `requests` (method, params); replies in order.
fn serve(port: u16, dir: &Path, requests: &[(&str, Value)]) -> (Vec<Value>, String) {
    use std::io::Write;
    let mut c = command(dir)
        .args(["-P", &port.to_string(), "serve", "--stdio"])
        .env_remove("ADB2_RESIDENT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = String::new();
    for (i, (method, params)) in requests.iter().enumerate() {
        let r = serde_json::json!({"jsonrpc":"2.0","id":i,"method":method,"params":params});
        lines.push_str(&format!("{r}\n"));
    }
    c.stdin.take().unwrap().write_all(lines.as_bytes()).unwrap();
    let o = c.wait_with_output().unwrap();
    let replies = o
        .stdout
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_slice(l).unwrap())
        .collect();
    (replies, printed(&o, dir))
}

fn params(extra: Value) -> Value {
    let mut p = serde_json::json!({"serial":"emu-1","via":"agent"});
    p.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    p
}

#[test]
fn serve_taps_and_types_with_one_input_request_each() {
    let t = tempdir("s1");
    let (port, shells) = device(Shell::Ok, SCREEN, t.join("state"));
    let (r, out) = serve(
        port,
        &t,
        &[
            ("ui.tap", params(serde_json::json!({"text":"OK"}))),
            ("ui.type", params(serde_json::json!({"text":SECRET}))),
        ],
    );
    assert_eq!(
        r[0]["result"]["tapped"],
        serde_json::json!([544, 1306]),
        "{r:?}"
    );
    assert_eq!(r[0]["result"]["via"], "agent");
    assert_eq!(r[0]["result"]["act_via"], "shell-v2");
    assert_eq!(r[0]["result"]["effect"], "not_checked");
    assert_eq!(r[1]["result"]["length"], SECRET.len(), "{r:?}");
    assert!(!out.contains(SECRET), "{out}");
    let shells = shells.lock().unwrap();
    assert_eq!(shells.len(), 2, "{shells:?}");
    assert!(shells[0].contains("input tap 544 1306"));
    assert!(shells[1].contains("input text 's3cret-Zq9'"));
}

#[test]
fn serve_refusals_send_no_input() {
    let t = tempdir("s2");
    let (port, shells) = device(Shell::Ok, SCREEN, t.join("state"));
    let (r, out) = serve(
        port,
        &t,
        &[
            ("ui.tap", params(serde_json::json!({"text":"nope"}))),
            ("ui.tap", params(serde_json::json!({"text":"Dup"}))),
            ("ui.tap", params(serde_json::json!({"text":"Off"}))),
            (
                "ui.type",
                params(serde_json::json!({"text":format!("{SECRET}\u{e9}")})),
            ),
            ("ui.type", params(serde_json::json!({"text":7}))),
            ("ui.tap", params(serde_json::json!({}))),
        ],
    );
    for (i, kind) in [
        "ui_no_match",
        "ui_ambiguous",
        "ui_not_tappable",
        "ui_text_unsupported",
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(r[i]["error"]["data"]["kind"], *kind, "{r:?}");
        assert_eq!(r[i]["error"]["data"]["may_have_run"], false, "{kind}");
    }
    assert_eq!(r[1]["error"]["data"]["count"], 2);
    assert_eq!(r[3]["error"]["code"], -32602);
    assert_eq!(r[4]["error"]["code"], -32602);
    assert_eq!(r[5]["error"]["code"], -32602);
    assert!(!out.contains(SECRET), "{out}");
    assert_eq!(shells.lock().unwrap().len(), 0);
    // no node has input focus
    let t = tempdir("s3");
    const UNFOCUSED: &str = r#"<hierarchy rotation="0"><node text="OK" enabled="true" focused="false" bounds="[0,0][9,9]" /></hierarchy>"#;
    let (port, shells) = device(Shell::Ok, UNFOCUSED, t.join("state"));
    let (r, _) = serve(
        port,
        &t,
        &[("ui.type", params(serde_json::json!({"text":"x"})))],
    );
    assert_eq!(r[0]["error"]["data"]["kind"], "ui_no_focus", "{r:?}");
    assert_eq!(shells.lock().unwrap().len(), 0);
}

#[test]
fn serve_does_not_repeat_an_input_whose_stream_was_cut_or_stalled() {
    for (name, shell, kind, code) in [
        ("s4", Shell::Cut, "ui_unavailable", -32000),
        ("s5", Shell::Stall, "timeout", -32001),
    ] {
        for (method, p) in [
            ("ui.tap", serde_json::json!({"text":"OK"})),
            ("ui.type", serde_json::json!({"text":SECRET})),
        ] {
            let t = tempdir(&format!("{name}{method}"));
            let (port, shells) = device(shell, SCREEN, t.join("state"));
            let mut p = params(p);
            p["timeout_ms"] = 1500.into();
            let (r, out) = serve(port, &t, &[(method, p)]);
            assert_eq!(r[0]["error"]["code"], code, "{name}: {r:?}");
            assert_eq!(r[0]["error"]["data"]["kind"], kind, "{name}: {r:?}");
            assert_eq!(r[0]["error"]["data"]["may_have_run"], true, "{name}: {r:?}");
            assert_eq!(shells.lock().unwrap().len(), 1, "{name} {method}");
            assert!(!out.contains(SECRET));
        }
    }
}

#[test]
fn serve_by_default_runs_the_recipe_and_the_input_in_the_session() {
    let t = tempdir("s6");
    let (port, shells) = device(Shell::Cut, SCREEN, t.join("state"));
    // via auto is the stock recipe for now: here the recipe's own shell is cut, so nothing
    // after it is sent
    let (r, _) = serve(
        port,
        &t,
        &[("ui.tap", serde_json::json!({"serial":"emu-1","text":"OK"}))],
    );
    assert_eq!(r[0]["error"]["data"]["may_have_run"], false, "{r:?}");
    let shells = shells.lock().unwrap();
    assert_eq!(shells.len(), 1);
    assert!(shells[0].contains("uiautomator dump"), "{shells:?}");
}
