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
fn tap_without_a_helper_falls_back_to_the_recipe_and_taps_the_centre_once() {
    let t = tempdir("a");
    stock_stub(&t, SCREEN, &ok_input());
    let o = adb2(&["-s", "emu-1", "--json", "ui", "tap", "--text", "OK"], &t);
    let v = envelope_of(&o);
    assert_eq!(o.status.code(), Some(0), "{v}");
    assert_eq!(v["op"], "ui tap");
    assert_eq!(v["ok"], true);
    assert_eq!(v["via"], "stock-adb");
    assert_eq!(v["act_via"], "stock-adb");
    let why = v["fallback_reason"].as_str().unwrap();
    assert!(why.ends_with("; ran the stock recipe"), "{why}");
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
        ("silent", String::new(), "ui_unavailable", 14),
        (
            "failed",
            section("input", "Exception occurred while executing 'tap':", 255),
            "ui_input_failed",
            20,
        ),
        // what `input bogus` printed on API 37, with status 0
        (
            "said",
            section("input", "Unknown command: bogus", 0),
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
    /// the service is read and the connection closes with no status: written, outcome unknown
    NoStatus,
    /// a script that runs uiautomator is killed (our helper holds the slot); `input` succeeds
    SlotHeld,
    /// the device leaves once its helper has answered a dump; another one takes its place
    Swapped,
    /// no device can be selected, for this reason
    Refuses(&'static str),
    /// the first `host:version` answers another version, as a server `start-server` will replace
    StaleOnce,
}

type Log = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

/// An adb server with a device that runs a UI helper answering `screen`, and a shell. Returns the
/// port and every `shell,v2` service requested.
fn device(shell: Shell, screen: &'static str, state: PathBuf) -> (u16, Log) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let log = Log::default();
    let shells = log.clone();
    let server = std::sync::Arc::new(ServerState::default());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(s) = s else { return };
            let (state, shells, server) = (state.clone(), shells.clone(), server.clone());
            std::thread::spawn(move || serve_conn(s, shell, screen, &state, &shells, &server));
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

/// What the fake server remembers across connections.
#[derive(Default)]
struct ServerState {
    /// the first device has left
    gone: std::sync::atomic::AtomicBool,
    versions_asked: std::sync::atomic::AtomicUsize,
}

fn fail(s: &mut std::net::TcpStream, why: &str) {
    use std::io::Write;
    let _ = s.write_all(format!("FAIL{:04x}{why}", why.len()).as_bytes());
}

fn serve_conn(
    mut s: std::net::TcpStream,
    shell: Shell,
    screen: &str,
    state: &Path,
    shells: &Log,
    server: &ServerState,
) {
    use std::io::{Read, Write};
    use std::sync::atomic::Ordering::SeqCst;
    let Some(first) = read_request(&mut s) else {
        return;
    };
    if first == "host:version" {
        let stale =
            matches!(shell, Shell::StaleOnce) && server.versions_asked.fetch_add(1, SeqCst) == 0;
        let _ = s.write_all(if stale {
            b"OKAY00040028"
        } else {
            b"OKAY00040029"
        });
        return;
    }
    // which device each connection asked for, next to the state directory
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(state.parent().unwrap().join("switch.log"))
        .and_then(|mut f| writeln!(f, "{first}"))
        .unwrap();
    let gone = server.gone.load(SeqCst);
    if gone && first.contains("transport-id:1") {
        return fail(&mut s, "no device with transport id '1'");
    }
    if let Shell::Refuses(why) = shell {
        return fail(&mut s, why);
    }
    if first.ends_with(":features") {
        let _ = s.write_all(b"OKAY0008shell_v2");
        return;
    }
    if first.starts_with("host:transport-id:") {
        let _ = s.write_all(b"OKAY");
    } else if first.starts_with("host:tport:") {
        // after a swap the same question finds the newcomer
        let id = if gone { 2 } else { 1 };
        let _ = s.write_all(&[b'O', b'K', b'A', b'Y', id, 0, 0, 0, 0, 0, 0, 0]);
    } else {
        return;
    }
    let Some(service) = read_request(&mut s) else {
        return;
    };
    if service.starts_with("localabstract:adb2-ui-") {
        let _ = s.write_all(b"OKAY");
        let gone = matches!(shell, Shell::Swapped).then_some(&server.gone);
        helper(s, screen, state, gone);
    } else if service.starts_with("shell,v2,raw:") {
        shells.lock().unwrap().push(service);
        if matches!(shell, Shell::NoStatus) {
            return;
        }
        let _ = s.write_all(b"OKAY");
        let uiautomator = shells
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .contains("uiautomator");
        let mut answer = |out: String| {
            let mut p = vec![1u8];
            p.extend((out.len() as u32).to_le_bytes());
            p.extend(out.bytes());
            p.extend([3, 1, 0, 0, 0, 0]);
            let _ = s.write_all(&p);
        };
        match shell {
            Shell::Ok | Shell::Swapped | Shell::StaleOnce => answer(ok_input()),
            Shell::Refuses(_) => unreachable!("refused at the switch"),
            Shell::SlotHeld if uiautomator => answer(killed()),
            Shell::SlotHeld => answer(ok_input()),
            Shell::NoStatus => unreachable!("closed above"),
            Shell::Cut => {}
            Shell::Stall => {
                let mut b = [0u8; 64];
                while s.read(&mut b).is_ok_and(|n| n > 0) {}
            }
        }
    }
}

/// The resident UI helper's side: the authenticated handshake, then every dump answers `screen`.
fn helper(
    mut s: std::net::TcpStream,
    screen: &str,
    state: &Path,
    gone: Option<&std::sync::atomic::AtomicBool>,
) {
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
            if let Some(g) = gone {
                g.store(true, std::sync::atomic::Ordering::SeqCst);
            }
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
    serve_with(port, dir, None, requests)
}

fn serve_with(
    port: u16,
    dir: &Path,
    resident: Option<&str>,
    requests: &[(&str, Value)],
) -> (Vec<Value>, String) {
    use std::io::Write;
    let mut c = command(dir);
    c.args(["-P", &port.to_string(), "serve", "--stdio"])
        .env_remove("ADB2_RESIDENT");
    if let Some(v) = resident {
        c.env("ADB2_RESIDENT", v);
    }
    let mut c = c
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
fn serve_by_default_reads_from_the_helper_and_sends_one_input() {
    let t = tempdir("s6");
    let (port, shells) = device(Shell::Ok, SCREEN, t.join("state"));
    let (r, _) = serve(
        port,
        &t,
        &[("ui.tap", serde_json::json!({"serial":"emu-1","text":"OK"}))],
    );
    let v = &r[0]["result"];
    assert_eq!(v["via"], "agent", "{r:?}");
    assert_eq!(v["act_via"], "shell-v2");
    assert!(v.get("fallback_reason").is_none(), "{r:?}");
    let shells = shells.lock().unwrap();
    assert_eq!(shells.len(), 1, "{shells:?}");
    assert!(shells[0].contains("input tap 544 1306"), "{shells:?}");
}

#[test]
fn serve_without_a_helper_runs_the_recipe_in_the_session() {
    let t = tempdir("s7");
    let (port, shells) = device(Shell::Cut, SCREEN, t.join("state"));
    // the recipe's own shell is cut, so nothing after it is sent
    let (r, _) = serve_with(
        port,
        &t,
        Some("off"),
        &[("ui.tap", serde_json::json!({"serial":"emu-1","text":"OK"}))],
    );
    assert_eq!(r[0]["error"]["data"]["may_have_run"], false, "{r:?}");
    let shells = shells.lock().unwrap();
    assert_eq!(shells.len(), 1);
    assert!(shells[0].contains("uiautomator dump"), "{shells:?}");
}

// ---- which device (stock reads and acts must follow the command's own selector) ----

/// Every stock call, one string of arguments each.
fn calls(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("calls.log"))
        .unwrap_or_default()
        .split("CALL ")
        .skip(1)
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_device_option_after_the_command_reaches_the_stock_read_and_the_act() {
    let commands: [(&str, &[&str], usize); 3] = [
        ("tap", &["ui", "tap", "--text", "OK"], 2),
        ("type", &["ui", "type", "hi"], 2),
        // `ui find --via stock` had the same fault before this PR
        ("find", &["--via", "stock", "ui", "find", "--text", "OK"], 1),
    ];
    let options: [(&str, &[&str], Option<&str>); 4] = [
        ("s", &["-s", "emu-2"], Some("emu-2")),
        ("t", &["-t", "7"], None),
        ("d", &["-d"], None),
        ("e", &["-e"], None),
    ];
    for (name, args, stock_calls) in commands {
        for (opt, option, serial) in options {
            let t = tempdir(&format!("dev{name}{opt}"));
            stock_stub(&t, SCREEN, &ok_input());
            let (port, _s) = device(Shell::Ok, SCREEN, t.join("state"));
            let o = command(&t)
                .env("ADB2_RESIDENT", "off")
                .env("ANDROID_SERIAL", "emu-1")
                .args(["-P", &port.to_string(), "--json"])
                .args(args)
                .args(option)
                .output()
                .unwrap();
            let v = envelope_of(&o);
            assert_eq!(o.status.code(), Some(0), "{name} {opt}: {v}");
            assert_eq!(
                v.get("serial").and_then(Value::as_str),
                serial,
                "{name} {opt}: {v}"
            );
            let got = calls(&t);
            assert_eq!(got.len(), stock_calls, "{got:?}");
            // the option stood after `ui`, so stock's globals have only what was put there: the
            // resolved id for an action on `-d` / `-e`, else the option itself
            let device = if name != "find" && matches!(opt, "d" | "e") {
                "-t 1".to_owned()
            } else {
                option.join(" ")
            };
            let want = format!("-P {port} {device} shell -n ");
            for c in &got {
                assert!(c.starts_with(&want), "{name} {opt}: {c}");
            }
        }
    }
}

#[test]
fn the_envelope_names_the_device_the_native_act_went_to() {
    let t = tempdir("devn");
    let (port, _s) = device(Shell::Ok, SCREEN, t.join("state"));
    let o = command(&t)
        .env_remove("ADB2_RESIDENT")
        .env("ANDROID_SERIAL", "emu-1")
        .args(["-P", &port.to_string(), "--json", "--via", "agent"])
        .args(["ui", "tap", "--text", "OK", "-s", "emu-2"])
        .output()
        .unwrap();
    assert_eq!(envelope_of(&o)["serial"], "emu-2");
}

// ---- the default route after `ui find` ----

fn killed() -> String {
    section("dump", "Killed", 137) + &section("xml", "", 1)
}

/// A stock `adb` whose `uiautomator` is killed (our live helper holds the slot).
fn stock_stub_slot_held(dir: &Path) {
    stock_stub(dir, SCREEN, &ok_input());
    std::fs::write(dir.join("dump"), killed()).unwrap();
}

#[test]
fn by_default_tap_and_type_work_after_find_left_the_helper_holding_the_slot() {
    for (name, args) in [
        ("h1", &["ui", "tap", "--text", "OK"][..]),
        ("h2", &["ui", "type", "hi"][..]),
    ] {
        let t = tempdir(name);
        let (port, shells) = device(Shell::Ok, SCREEN, t.join("state"));
        stock_stub_slot_held(&t);
        let base = ["-s", "emu-1", "--json"];
        let mut a = base.to_vec();
        a.extend(["ui", "find", "--text", "OK"]);
        assert_eq!(envelope_of(&on_device(port, &t, &a))["via"], "agent");
        let mut a = base.to_vec();
        a.extend(args);
        let v = envelope_of(&on_device(port, &t, &a));
        assert_eq!(v["ok"], true, "{v}");
        assert_eq!(
            (v["via"].as_str(), v["act_via"].as_str()),
            (Some("agent"), Some("stock-adb")),
            "{v}"
        );
        assert!(v.get("fallback_reason").is_none(), "{v}");
        // one stock call, the input; nothing went over adb2's own shell
        assert_eq!(calls(&t).len(), 1, "{:?}", calls(&t));
        assert_eq!(input_calls(&t).len(), 1);
        assert_eq!(shells.lock().unwrap().len(), 0);
    }
}

#[test]
fn serve_taps_after_find_while_the_helper_holds_the_slot() {
    let t = tempdir("h3");
    let (port, shells) = device(Shell::SlotHeld, SCREEN, t.join("state"));
    let p = serde_json::json!({"serial":"emu-1","text":"OK"});
    let (r, _) = serve(port, &t, &[("ui.find", p.clone()), ("ui.tap", p)]);
    assert_eq!(r[0]["result"]["via"], "agent", "{r:?}");
    assert_eq!(r[1]["result"]["via"], "agent", "{r:?}");
    assert_eq!(r[1]["result"]["act_via"], "shell-v2");
    assert_eq!(shells.lock().unwrap().len(), 1);
}

#[test]
fn via_stock_stays_stock_and_says_the_slot_is_busy() {
    let t = tempdir("h4");
    let (port, shells) = device(Shell::Ok, SCREEN, t.join("state"));
    stock_stub_slot_held(&t);
    let a = [
        "-s", "emu-1", "--json", "--via", "stock", "ui", "tap", "--text", "OK",
    ];
    let v = envelope_of(&on_device(port, &t, &a));
    assert_eq!(v["error"]["kind"], "ui_slot_busy", "{v}");
    assert_eq!(v["may_have_run"], false);
    assert_eq!(input_calls(&t), Vec::<String>::new());
    assert_eq!(shells.lock().unwrap().len(), 0);
}

#[test]
fn idle_works_through_the_helper_and_is_refused_where_only_the_recipe_is_left() {
    let t = tempdir("i1");
    let (port, _s) = device(Shell::Ok, SCREEN, t.join("state"));
    stock_stub(&t, SCREEN, &ok_input());
    let a = [
        "-s", "emu-1", "--json", "ui", "tap", "--text", "OK", "--idle", "0",
    ];
    let v = envelope_of(&on_device(port, &t, &a));
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["idle_ms"], 0);
    // no helper (`ADB2_RESIDENT=off`): the recipe cannot honour it, and nothing is sent
    let t = tempdir("i2");
    stock_stub(&t, SCREEN, &ok_input());
    let v = envelope_of(&adb2(&a, &t));
    assert_eq!(v["error"]["kind"], "ui_unavailable", "{v}");
    assert_eq!(v["may_have_run"], false);
    assert_eq!(calls(&t), Vec::<String>::new());
}

// ---- the envelope ----

/// A stub whose non-dump call runs the shell text `sh`.
fn stub_input_sh(dir: &Path, sh: &str) {
    stock_stub(dir, SCREEN, "");
    let p = dir.join("adb");
    let body = std::fs::read_to_string(&p).unwrap();
    let body = body.replace(&format!("cat '{}/input'", dir.display()), sh);
    std::fs::write(&p, body).unwrap();
}

fn assert_not_written(v: &Value) {
    assert_eq!(v["may_have_run"], false, "{v}");
    assert!(v.get("act_via").is_none(), "{v}");
    assert!(v.get("tapped").is_none(), "{v}");
}

#[test]
fn act_via_and_tapped_are_absent_when_nothing_was_written() {
    // stock refuses the device at the act step
    let t = tempdir("e1");
    stub_input_sh(&t, "echo \"error: device 'emu-1' not found\" >&2; exit 1");
    let v = envelope_of(&adb2(
        &["-s", "emu-1", "--json", "ui", "tap", "--text", "OK"],
        &t,
    ));
    assert_eq!(v["error"]["kind"], "device_not_found", "{v}");
    assert_eq!(v["target"]["resource_id"], "android:id/button1");
    assert_not_written(&v);
    assert_eq!(input_calls(&t).len(), 1);
    // the helper read succeeds and there is no stock adb to act with
    let t = tempdir("e2");
    let (port, _s) = device(Shell::Ok, SCREEN, t.join("state"));
    let a = ["-s", "emu-1", "--json", "ui", "tap", "--text", "OK"];
    let v = envelope_of(&on_device(port, &t, &a));
    assert_eq!(v["error"]["kind"], "stock_adb", "{v}");
    assert_not_written(&v);
}

#[test]
fn a_stalled_stock_input_may_have_run() {
    let t = tempdir("e3");
    stub_input_sh(&t, "exec /bin/sleep 20");
    let o = adb2(
        &[
            "-s",
            "emu-1",
            "--json",
            "--timeout",
            "1500",
            "ui",
            "tap",
            "--text",
            "OK",
        ],
        &t,
    );
    let v = envelope_of(&o);
    assert_eq!(v["error"]["kind"], "timeout", "{v}");
    assert_eq!(v["may_have_run"], true);
    assert_eq!(v["act_via"], "stock-adb");
    assert_eq!(input_calls(&t).len(), 1);
}

#[test]
fn a_native_input_whose_status_never_came_may_have_run() {
    let t = tempdir("e4");
    let (port, shells) = device(Shell::NoStatus, SCREEN, t.join("state"));
    let a = [
        "-s", "emu-1", "--json", "--via", "agent", "ui", "tap", "--text", "OK",
    ];
    let v = envelope_of(&on_device(port, &t, &a));
    assert_eq!(v["may_have_run"], true, "{v}");
    assert_eq!(v["act_via"], "native");
    assert_eq!(shells.lock().unwrap().len(), 1);
}

#[test]
fn a_nonzero_exit_with_no_output_is_a_failure() {
    let t = tempdir("e5");
    stock_stub(&t, SCREEN, &section("input", "", 1));
    let v = envelope_of(&adb2(
        &["-s", "emu-1", "--json", "ui", "tap", "--text", "OK"],
        &t,
    ));
    assert_eq!(v["error"]["kind"], "ui_input_failed", "{v}");
    assert_eq!(v["may_have_run"], true);
}

#[test]
fn what_input_says_on_stderr_is_a_failure() {
    let t = tempdir("e6");
    // the stub runs the script adb2 sends, with an `input` that complains on stderr and exits 0
    stub_input_sh(
        &t,
        "for a; do s=$a; done; PATH=$(/usr/bin/dirname \"$0\"):$PATH /bin/sh -c \"$s\"",
    );
    let p = t.join("input");
    std::fs::remove_file(&p).unwrap();
    std::fs::write(&p, "#!/bin/sh\necho complaint >&2\n").unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    let v = envelope_of(&adb2(
        &["-s", "emu-1", "--json", "ui", "tap", "--text", "OK"],
        &t,
    ));
    assert_eq!(v["error"]["kind"], "ui_input_failed", "{v}");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("complaint"),
        "{v}"
    );
}

#[test]
fn every_usage_refusal_of_tap_and_type_says_it_may_not_have_run() {
    let t = tempdir("u1");
    stock_stub(&t, SCREEN, &ok_input());
    for (op, args) in [
        ("ui type", &["ui", "type", ""][..]),
        ("ui type", &["ui", "type"]),
        ("ui tap", &["ui", "tap"]),
        ("ui tap", &["ui", "tap", "--nope"]),
        ("ui tap", &["--via", "bogus", "ui", "tap", "--text", "OK"]),
        ("ui type", &["--timeout", "x", "ui", "type", "hi"]),
        (
            "ui tap",
            &["--idle-timeout", "5", "ui", "tap", "--text", "OK"],
        ),
        ("ui tap", &["--via", "native", "ui", "tap", "--text", "OK"]),
        ("ui tap", &["ui", "tap", "--text", "OK", "-t", "x"]),
        (
            "ui type",
            &["-s", "emu-1", "ui", "type", "hi", "-s", "emu-2"],
        ),
    ] {
        let mut a = vec!["--json"];
        a.extend(args);
        let o = adb2(&a, &t);
        let v = envelope_of(&o);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {v}");
        assert_eq!(v["error"]["kind"], "usage", "{args:?}: {v}");
        assert_eq!(v["op"], op, "{args:?}: {v}");
        assert_eq!(v["may_have_run"], false, "{args:?}: {v}");
    }
    assert_eq!(calls(&t), Vec::<String>::new());
}

#[test]
fn a_type_option_error_never_repeats_the_users_words() {
    let t = tempdir("u2");
    stock_stub(&t, SCREEN, &ok_input());
    let eq = [
        format!("--idle={SECRET}"),
        format!("--ttl={SECRET}"),
        format!("--via={SECRET}"),
        format!("--contains={SECRET}"),
        format!("--{SECRET}"),
        format!("--timeout={SECRET}"),
    ];
    let mut cases: Vec<Vec<&str>> = Vec::new();
    for o in &eq {
        cases.push(vec!["ui", "type", o]);
    }
    for o in ["--idle", "--ttl", "--via", "--timeout", "-t"] {
        cases.push(vec!["ui", "type", o, SECRET]);
        cases.push(vec!["ui", o, SECRET, "type", "x"]);
    }
    for o in ["--via", "--timeout", "--idle-timeout"] {
        cases.push(vec![o, SECRET, "ui", "type", "x"]);
    }
    cases.push(vec!["ui", "--json", "type", SECRET]);
    for args in cases {
        for json in [&["--json"][..], &[]] {
            let mut a = json.to_vec();
            a.extend(&args);
            let o = adb2(&a, &t);
            assert_eq!(o.status.code(), Some(2), "{a:?}: {o:?}");
            assert!(
                !printed(&o, &t).contains(SECRET),
                "{a:?}: {}",
                printed(&o, &t)
            );
        }
    }
    assert_eq!(calls(&t), Vec::<String>::new());
    let (port, shells) = device(Shell::Ok, SCREEN, t.join("state"));
    let requests: Vec<(&str, Value)> = ["via", "idle_ms", "ttl_secs", "timeout_ms"]
        .iter()
        .map(|k| {
            let mut p = serde_json::json!({"serial":"emu-1","text":"x"});
            p[*k] = SECRET.into();
            ("ui.type", p)
        })
        .collect();
    let (_, out) = serve(port, &t, &requests);
    assert!(!out.contains(SECRET), "{out}");
    drop(shells);
}

#[test]
fn the_type_target_carries_none_of_the_fields_words() {
    let t = tempdir("u3");
    let held = SCREEN.replace(
        r#"text="" resource-id="p:id/field" class="android.widget.EditText" package="p" content-desc="""#,
        &format!(r#"text="{SECRET}" resource-id="p:id/field" class="android.widget.EditText" package="p" content-desc="{SECRET}""#),
    );
    assert_eq!(held.matches(SECRET).count(), 2);
    stock_stub(&t, &held, &ok_input());
    let o = adb2(&["-s", "emu-1", "--json", "ui", "type", SECRET], &t);
    let v = envelope_of(&o);
    assert_eq!(o.status.code(), Some(0), "{v}");
    assert!(!printed(&o, &t).contains(SECRET), "{v}");
    assert_eq!(v["target"]["resource_id"], "p:id/field");
    assert_eq!(v["target"]["center"], serde_json::json!([20, 30]));
    assert!(
        v["target"].get("text").is_none() && v["target"].get("content_desc").is_none(),
        "{v}"
    );
    // serve shares the formatter
    let held: &'static str = Box::leak(held.into_boxed_str());
    let t = tempdir("u4");
    let (port, _s) = device(Shell::Ok, held, t.join("state"));
    let (r, out) = serve(
        port,
        &t,
        &[("ui.type", params(serde_json::json!({"text":SECRET})))],
    );
    assert_eq!(
        r[0]["result"]["target"]["resource_id"], "p:id/field",
        "{r:?}"
    );
    assert!(!out.contains(SECRET), "{out}");
}

// ---- the rest ----

#[test]
fn help_names_the_read_route_and_the_act_route_of_tap_and_type() {
    let t = tempdir("m0");
    let v = envelope_of(&adb2(&["help", "--json"], &t));
    for name in ["ui tap", "ui type"] {
        let row = v["commands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap();
        assert_eq!(
            (row["read_route"].as_str(), row["route"].as_str()),
            (Some("agent"), Some("stock")),
            "{row}"
        );
    }
}

#[test]
fn the_selector_count_message_names_the_command() {
    let t = tempdir("m1");
    for sub in ["tap", "find"] {
        let o = adb2(&["ui", sub, "--text", "a", "--id", "b"], &t);
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(
            err.contains(&format!("ui {sub} takes exactly one of")),
            "{err}"
        );
    }
}

#[test]
fn a_double_dash_ends_device_options_only_for_the_text_of_type() {
    let t = tempdir("m2");
    stock_stub(&t, SCREEN, &ok_input());
    // as before this PR: `--` is the value of `--text`, and `-d` is a device option
    let screen = SCREEN.replace("text=\"OK\"", "text=\"--\"");
    std::fs::write(t.join("dump"), dump_answer(&screen)).unwrap();
    let o = adb2(&["ui", "find", "--text", "--", "-d"], &t);
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    // after `ui type --`, `-d` is the text
    std::fs::write(t.join("dump"), dump_answer(SCREEN)).unwrap();
    let (port, _s) = device(Shell::Ok, SCREEN, t.join("state"));
    let o = adb2(&["-P", &port.to_string(), "ui", "type", "--", "-d"], &t);
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    let got = input_calls(&t);
    assert!(
        got[0].starts_with(&format!("-P {port} -t 1 shell -n "))
            && got[0].contains("input text '-d'"),
        "{got:?}"
    );
}

// ---- a failure after the stock child started ----

#[test]
#[cfg_attr(not(debug_assertions), ignore = "needs the debug-only wait knob")]
fn a_stock_child_that_cannot_be_waited_for_may_have_run_and_is_not_repeated() {
    let t = tempdir("w1");
    let (port, _s) = device(Shell::Ok, SCREEN, t.join("state"));
    stock_stub(&t, SCREEN, &ok_input());
    // the screen is read through the helper, so the act is the only stock child
    let o = command(&t)
        .env_remove("ADB2_RESIDENT")
        .env("ADB2_TEST_WAIT_FAILS", "1")
        .args(["-P", &port.to_string(), "-s", "emu-1", "--json"])
        .args(["ui", "tap", "--text", "OK"])
        .output()
        .unwrap();
    let v = envelope_of(&o);
    assert_eq!(v["error"]["kind"], "stock_adb", "{v}");
    assert_eq!(v["may_have_run"], true, "{v}");
    assert_eq!(v["act_via"], "stock-adb");
    assert_eq!(input_calls(&t).len(), 1);
}

// ---- one device for both phases when the selector names none ----

/// What each connection to the fake server asked to be switched to (or asked about).
fn switches(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("switch.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn resolutions(dir: &Path) -> Vec<String> {
    switches(dir)
        .into_iter()
        .filter(|l| l.starts_with("host:tport:"))
        .collect()
}

/// A run against the fake server with a helper route and no device named anywhere.
fn unnamed(port: u16, dir: &Path, args: &[&str]) -> Output {
    on_device(port, dir, &[&["--json"][..], args].concat())
}

#[test]
fn an_unnamed_device_is_resolved_once_and_both_phases_use_its_transport_id() {
    for (opt, device_args, service) in [
        ("none", &[][..], "host:tport:any"),
        ("d", &["-d"], "host:tport:usb"),
        ("e", &["-e"], "host:tport:local"),
    ] {
        for via in ["auto", "agent"] {
            for (name, act) in [
                ("tap", &["ui", "tap", "--text", "OK"][..]),
                ("type", &["ui", "type", "hi"]),
            ] {
                let t = tempdir(&format!("p{opt}{via}{name}"));
                let (port, shells) = device(Shell::Ok, SCREEN, t.join("state"));
                stock_stub(&t, SCREEN, &ok_input());
                let v = envelope_of(&unnamed(
                    port,
                    &t,
                    &[device_args, &["--via", via], act].concat(),
                ));
                let id = format!("{opt} {via} {name}");
                assert_eq!(v["ok"], true, "{id}: {v}");
                assert!(v.get("serial").is_none(), "{id}: {v}");
                assert_eq!(resolutions(&t), [service], "{id}");
                assert!(
                    switches(&t)
                        .iter()
                        .all(|l| l == service || l.contains("transport-id:1")),
                    "{id}: {:?}",
                    switches(&t)
                );
                if via == "auto" {
                    let want = format!("{} -t 1 shell -n ", device_args.join(" "));
                    let c = calls(&t);
                    assert_eq!(c.len(), 1, "{id}: {c:?}");
                    assert!(c[0].contains(want.trim_start()), "{id}: {c:?}");
                } else {
                    assert_eq!(shells.lock().unwrap().len(), 1, "{id}");
                }
            }
        }
    }
}

#[test]
fn a_device_swapped_after_the_read_is_never_acted_on() {
    // adb2's own shell: the pinned id is gone, so the open fails before anything is written
    let t = tempdir("q-agent");
    let (port, shells) = device(Shell::Swapped, SCREEN, t.join("state"));
    let v = envelope_of(&unnamed(
        port,
        &t,
        &["--via", "agent", "ui", "tap", "--text", "OK"],
    ));
    assert_eq!(v["error"]["kind"], "device_not_found", "{v}");
    assert_not_written(&v);
    assert_eq!(shells.lock().unwrap().len(), 0);
    assert_eq!(resolutions(&t), ["host:tport:any"]);
    // stock adb: it is told the id, and refuses it as the server would
    let t = tempdir("q-auto");
    let (port, _s) = device(Shell::Swapped, SCREEN, t.join("state"));
    stub_input_sh(
        &t,
        "case \"$*\" in *' -t 1 shell '*) echo \"adb: no device with transport id '1'\" >&2; exit 1;; esac",
    );
    let v = envelope_of(&unnamed(port, &t, &["ui", "tap", "--text", "OK"]));
    assert_eq!(v["error"]["kind"], "device_not_found", "{v}");
    assert_not_written(&v);
    assert_eq!(resolutions(&t), ["host:tport:any"]);
    // serve
    let t = tempdir("q-serve");
    let (port, shells) = device(Shell::Swapped, SCREEN, t.join("state"));
    let (r, _) = serve(port, &t, &[("ui.tap", serde_json::json!({"text":"OK"}))]);
    assert_eq!(r[0]["error"]["data"]["may_have_run"], false, "{r:?}");
    assert_eq!(shells.lock().unwrap().len(), 0);
    assert_eq!(resolutions(&t), ["host:tport:any"]);
}

#[test]
fn serve_resolves_each_action_once_and_keeps_to_it() {
    let t = tempdir("q-serve2");
    let (port, shells) = device(Shell::Ok, SCREEN, t.join("state"));
    let (r, _) = serve(
        port,
        &t,
        &[
            ("ui.tap", serde_json::json!({"text":"OK"})),
            ("ui.type", serde_json::json!({"text":"hi","via":"agent"})),
        ],
    );
    assert_eq!(r[0]["result"]["act_via"], "shell-v2", "{r:?}");
    assert_eq!(r[1]["result"]["length"], 2, "{r:?}");
    assert_eq!(resolutions(&t), ["host:tport:any", "host:tport:any"]);
    assert_eq!(shells.lock().unwrap().len(), 2);
}

#[test]
fn no_device_and_several_devices_keep_their_kind_and_status() {
    for (i, (why, kind, status)) in [
        ("no devices/emulators found", "no_device", 10),
        ("more than one device/emulator", "multiple_devices", 11),
        ("device offline", "offline", 13),
    ]
    .into_iter()
    .enumerate()
    {
        for via in ["auto", "agent"] {
            let t = tempdir(&format!("r{i}{via}"));
            let (port, _s) = device(Shell::Refuses(why), SCREEN, t.join("state"));
            stock_stub(&t, SCREEN, &ok_input());
            let o = unnamed(port, &t, &["--via", via, "ui", "tap", "--text", "OK"]);
            let v = envelope_of(&o);
            assert_eq!(o.status.code(), Some(status), "{via}: {v}");
            assert_eq!(v["error"]["kind"], kind, "{via}: {v}");
            assert_not_written(&v);
            assert_eq!(calls(&t), Vec::<String>::new(), "{via}");
        }
        let t = tempdir(&format!("r{i}serve"));
        let (port, shells) = device(Shell::Refuses(why), SCREEN, t.join("state"));
        let (r, _) = serve(port, &t, &[("ui.tap", serde_json::json!({"text":"OK"}))]);
        assert_eq!(r[0]["error"]["data"]["kind"], kind, "{r:?}");
        assert_eq!(r[0]["error"]["data"]["may_have_run"], false);
        assert_eq!(shells.lock().unwrap().len(), 0);
    }
}

#[test]
fn via_stock_is_left_to_stock_to_resolve() {
    let t = tempdir("q-stock");
    let (port, _s) = device(Shell::Ok, SCREEN, t.join("state"));
    stock_stub(&t, SCREEN, &ok_input());
    let v = envelope_of(&unnamed(
        port,
        &t,
        &["--via", "stock", "ui", "tap", "--text", "OK"],
    ));
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(switches(&t), Vec::<String>::new());
    let c = calls(&t);
    assert!(c.iter().all(|c| !c.contains("-t ")), "{c:?}");
}

#[test]
fn a_server_of_another_version_is_replaced_by_stock_before_the_id_is_asked() {
    let t = tempdir("q-stale");
    let (port, _s) = device(Shell::StaleOnce, SCREEN, t.join("state"));
    stock_stub(&t, SCREEN, &ok_input());
    let v = envelope_of(&unnamed(port, &t, &["ui", "tap", "--text", "OK"]));
    assert_eq!(v["ok"], true, "{v}");
    let c = calls(&t);
    assert_eq!(c.len(), 2, "{c:?}");
    assert_eq!(c[0].trim_end(), format!("-P {port} start-server"));
    assert!(
        c[1].starts_with(&format!("-P {port} -t 1 shell -n ")),
        "{c:?}"
    );
}

#[test]
fn the_helper_is_noted_under_the_selector_the_user_gave() {
    // `ui release` forgets by that name; a note under the resolved id would outlive it
    let noted = |dir: &Path| {
        let mut v: Vec<String> = std::fs::read_dir(dir.join("state"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.starts_with("ui-live."))
            .collect();
        v.sort();
        v
    };
    let t = tempdir("q-note");
    let (port, _s) = device(Shell::Ok, SCREEN, t.join("state"));
    stock_stub(&t, SCREEN, &ok_input());
    assert_eq!(
        envelope_of(&unnamed(port, &t, &["ui", "find", "--text", "OK"]))["ok"],
        true
    );
    let after_find = noted(&t);
    assert_eq!(after_find.len(), 1);
    assert_eq!(
        envelope_of(&unnamed(port, &t, &["ui", "tap", "--text", "OK"]))["ok"],
        true
    );
    assert_eq!(noted(&t), after_find);
    let (r, _) = serve(port, &t, &[("ui.tap", serde_json::json!({"text":"OK"}))]);
    assert_eq!(r[0]["result"]["via"], "agent", "{r:?}");
    assert_eq!(noted(&t), after_find);
}

// ---- words that are not echoed, and params of the wrong type ----

#[test]
fn an_unknown_ui_subcommand_names_itself_and_nothing_after_it() {
    let t = tempdir("z4");
    stock_stub(&t, SCREEN, &ok_input());
    for args in [
        &["ui", "typ", SECRET][..],
        &["ui", "Type", SECRET],
        &["ui", "typ", "--", SECRET],
        &["ui", "typ", "--text", SECRET],
    ] {
        for json in [&["--json"][..], &[]] {
            let o = adb2(&[json, args].concat(), &t);
            assert_eq!(o.status.code(), Some(2), "{args:?}: {o:?}");
            let said = printed(&o, &t);
            assert!(!said.contains(SECRET), "{args:?}: {said}");
            assert!(said.contains(&format!("'{}'", args[1])), "{said}");
        }
    }
}

#[test]
fn serve_refuses_a_serial_that_is_not_a_string_before_any_device_contact() {
    for (i, serial) in [
        serde_json::json!(5554),
        Value::Null,
        serde_json::json!(["emu-2"]),
        serde_json::json!({}),
    ]
    .into_iter()
    .enumerate()
    {
        for (method, key, value) in [("ui.tap", "text", "OK"), ("ui.type", "text", "hi")] {
            let t = tempdir(&format!("z5{i}{method}"));
            let (port, shells) = device(Shell::Ok, SCREEN, t.join("state"));
            let mut p = serde_json::json!({ "serial": serial });
            p[key] = value.into();
            let (r, _) = serve(port, &t, &[(method, p)]);
            assert_eq!(r[0]["error"]["code"], -32602, "{serial}: {r:?}");
            assert_eq!(r[0]["error"]["data"]["may_have_run"], false);
            assert_eq!(shells.lock().unwrap().len(), 0);
            // the session's own device tracker is not a contact with a device
            let asked: Vec<_> = switches(&t)
                .into_iter()
                .filter(|l| l != "host:track-devices")
                .collect();
            assert_eq!(asked, Vec::<String>::new());
        }
    }
}
