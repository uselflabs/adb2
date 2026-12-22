//! `adb2 screenshot` and the resident helper's capture op (#169), through the binary. The fake adb
//! server plays the device: the start script, the pushes and, on `localabstract:`, the helper's half
//! of the authenticated session. The stock stub answers with another PNG than the helper, so the
//! bytes say which route served.
#![cfg(unix)]

#[path = "support/hermetic.rs"]
mod hermetic;

use adb2_proto::auth::{Server as AuthServer, ServerHello};
use adb2_proto::shell::{Decoder, ID_CLOSE_STDIN, ID_STDIN, encode_packet};
use hermetic::Hermetic;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const JAR: &[u8] = include_bytes!("../assets/adb2-ui.jar");
const LIB: &[u8] = include_bytes!("../assets/libadb2shot-arm64-v8a.so");
const BUSY: &[u8] = adb2_proto::ui::BUSY;

fn png(width: u32) -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    v.extend(width.to_be_bytes());
    v.extend(7u32.to_be_bytes());
    v.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    v.extend(b"\x00\x00\x00\x00IEND\xae\x42\x60\x82");
    v
}
fn helper_png() -> Vec<u8> {
    png(3)
}
fn stock_png() -> Vec<u8> {
    png(5)
}

#[derive(Clone, PartialEq, Debug)]
enum Shot {
    Png,
    /// An ERR reply (status, payload).
    Err(u8, Vec<u8>),
    /// The library is missing until it is pushed, as a fresh helper answers.
    NeedsLibrary([u8; 32]),
    Hang,
    Close,
    NotAPng,
}

#[derive(Clone)]
struct Dev {
    /// Something listens on the helper's name.
    listening: bool,
    busy: bool,
    other_jar: bool,
    shot: Shot,
    sdk: &'static str,
    /// What the start script prints instead of starting.
    start_says: Option<&'static str>,
    jar_pushed: bool,
    pushed: Vec<(String, Vec<u8>)>,
    log: Vec<String>,
    /// Every request the adb server got, in order.
    wire: Vec<String>,
    ops: Vec<u8>,
}

struct Fake {
    port: u16,
    dev: Arc<Mutex<Dev>>,
    t: Tmp,
}

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fake(name: &str) -> Fake {
    let t = Tmp(std::env::temp_dir().join(format!("adb2-shoth-{}-{name}", std::process::id())));
    let _ = std::fs::remove_dir_all(&t.0);
    std::fs::create_dir_all(t.0.join("no-agents")).unwrap();
    std::fs::write(t.0.join("answer"), stock_png()).unwrap();
    let body = format!(
        "#!/bin/sh\nPATH=/usr/bin:/bin\necho \"$*\" >> '{}'\ncat '{}'\n",
        t.0.join("calls.log").display(),
        t.0.join("answer").display()
    );
    std::fs::write(t.0.join("adb"), body).unwrap();
    std::fs::set_permissions(t.0.join("adb"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let dev = Arc::new(Mutex::new(Dev {
        listening: false,
        busy: false,
        other_jar: false,
        shot: Shot::Png,
        sdk: "37",
        start_says: None,
        jar_pushed: false,
        pushed: Vec::new(),
        log: Vec::new(),
        wire: Vec::new(),
        ops: Vec::new(),
    }));
    let (d, state) = (dev.clone(), t.0.join("state"));
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(s) = c else { return };
            let (d, state) = (d.clone(), state.clone());
            std::thread::spawn(move || serve(&d, &state, s));
        }
    });
    Fake { port, dev, t }
}

fn read_request(s: &mut TcpStream) -> Option<String> {
    let mut len = [0u8; 4];
    s.read_exact(&mut len).ok()?;
    let n = usize::from_str_radix(std::str::from_utf8(&len).ok()?, 16).ok()?;
    let mut b = vec![0u8; n];
    s.read_exact(&mut b).ok()?;
    String::from_utf8(b).ok()
}

fn serve(dev: &Mutex<Dev>, state: &Path, mut s: TcpStream) {
    while let Some(req) = read_request(&mut s) {
        dev.lock().unwrap().wire.push(req.clone());
        if req.starts_with("host:tport:") {
            s.write_all(b"OKAY\x01\0\0\0\0\0\0\0").unwrap();
            continue;
        }
        if req == "host:version" {
            s.write_all(b"OKAY00040029").unwrap();
        } else if req.ends_with(":features") {
            s.write_all(b"OKAY000cshell_v2,cmd").unwrap();
        } else if req.ends_with(":get-serialno") {
            s.write_all(b"OKAY0004fake").unwrap();
        } else if req.starts_with("localabstract:") {
            dev.lock().unwrap().log.push("localabstract".into());
            if !dev.lock().unwrap().listening {
                let _ = s.write_all(b"FAIL0006closed");
                return;
            }
            let _ = s.write_all(b"OKAY");
            helper(dev, state, &mut s);
        } else if let Some(cmd) = req.strip_prefix("shell,v2,raw:") {
            device_command(dev, cmd, s);
        } else if let Some(cmd) = req.strip_prefix("exec:") {
            dev.lock().unwrap().log.push(format!("exec:{cmd}"));
            let _ = s.write_all(b"OKAY");
        } else {
            let _ = s.write_all(b"FAIL0007unknown");
        }
        return;
    }
}

fn device_command(dev: &Mutex<Dev>, cmd: &str, mut s: TcpStream) {
    s.write_all(b"OKAY").unwrap();
    // a command given no input gets no CLOSE_STDIN to wait for
    let no_input = cmd.starts_with("getprop ");
    let (mut data, mut dec, mut buf, mut closed) =
        (Vec::new(), Decoder::new(), [0u8; 65536], no_input);
    while !closed {
        let k = s.read(&mut buf).unwrap_or(0);
        if k == 0 {
            return;
        }
        dec.feed(&buf[..k], |id, d| match id {
            ID_STDIN => data.extend_from_slice(d),
            ID_CLOSE_STDIN => closed = true,
            _ => {}
        });
    }
    let out = {
        let mut d = dev.lock().unwrap();
        if cmd.contains("dev.adb2.ui.UiHelper") {
            d.log.push("start".into());
            if let Some(said) = d.start_says {
                said.to_owned()
            } else if !d.jar_pushed {
                "JARMISSING".to_owned()
            } else {
                d.listening = true;
                "adb2-ui listening x".to_owned()
            }
        } else if let Some(rest) = cmd.split("head -c ").nth(1) {
            let part = rest.split("> ").nth(1).unwrap().split(' ').next().unwrap();
            let dest = part.split(".part").next().unwrap().to_owned();
            let name = dest.rsplit('/').next().unwrap().to_owned();
            d.log.push(format!("push {name}"));
            assert!(cmd.contains("chmod 444") && cmd.contains(" mv "), "{cmd}");
            d.jar_pushed |= name.ends_with(".jar");
            d.pushed.push((name, data));
            String::new()
        } else if cmd.contains("ro.build.version.sdk") {
            d.log.push("sdk".into());
            d.sdk.to_owned()
        } else {
            d.log.push(format!("shell:{cmd}"));
            String::new()
        }
    };
    let mut w = Vec::new();
    encode_packet(1, format!("{out}\n").as_bytes(), &mut w);
    encode_packet(3, &[0], &mut w);
    let _ = s.write_all(&w);
    // a close with the client's CLOSE_STDIN still unread resets the connection under the reply
    let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
    while s.read(&mut buf).is_ok_and(|n| n > 0) {}
}

fn helper(dev: &Mutex<Dev>, state: &Path, s: &mut TcpStream) {
    if dev.lock().unwrap().busy {
        let _ = s.write_all(BUSY);
        return;
    }
    let secret: [u8; 32] = std::fs::read(state.join("secret"))
        .unwrap()
        .try_into()
        .unwrap();
    let mut sha256: [u8; 32] = Sha256::digest(JAR).into();
    if dev.lock().unwrap().other_jar {
        sha256[0] ^= 1;
    }
    let hello = ServerHello {
        version: 1,
        sha256,
        boot_id: "boot".into(),
        abi: "ui-helper/1".into(),
    };
    let mut srv = AuthServer::new(secret, [7; 16], &hello);
    s.write_all(&srv.greeting()).unwrap();
    let mut buf = [0u8; 4096];
    let mut chan = loop {
        let n = s.read(&mut buf).unwrap_or(0);
        if n == 0 {
            return;
        }
        let mut out = Vec::new();
        match srv.feed(&buf[..n], &mut out) {
            Ok(Some(est)) => {
                s.write_all(&out).unwrap();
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
            let shot = {
                let mut d = dev.lock().unwrap();
                d.ops.push(f.kind);
                let has_lib = d.pushed.iter().any(|(n, b)| n.ends_with(".so") && b == LIB);
                match &d.shot {
                    Shot::NeedsLibrary(_) if has_lib => Shot::Png,
                    other => other.clone(),
                }
            };
            let (status, payload) = match shot {
                Shot::Png => (0, helper_png()),
                Shot::Err(status, p) => (status, p),
                Shot::NeedsLibrary(sha) => {
                    let hex: String = sha.iter().map(|b| format!("{b:02x}")).collect();
                    (1, format!("no_library\narm64-v8a {hex}").into_bytes())
                }
                Shot::Hang => {
                    std::thread::sleep(Duration::from_secs(30));
                    return;
                }
                Shot::Close => return,
                Shot::NotAPng => (0, b"\x89PNG\r\n\x1a\ncut short".to_vec()),
            };
            let mut out = Vec::new();
            chan.seal(status, f.id, &payload, &mut out).unwrap();
            let _ = s.write_all(&out);
        }
    }
}

impl Fake {
    fn command(&self, envs: &[(&str, &str)], args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
        c.hermetic().env("PATH", &self.t.0).path_stock();
        c.env("ADB2_STATE_DIR", self.t.0.join("state"));
        c.env("ADB2_AGENT_DIR", self.t.0.join("no-agents"));
        c.env("ADB2_BG_START_DELAY_MS", "0");
        c.envs(envs.iter().copied());
        c.args(["-P", &self.port.to_string(), "-s", "fake"]);
        c.args(args).stdin(Stdio::null());
        c
    }

    fn run(&self, envs: &[(&str, &str)], args: &[&str]) -> Output {
        self.command(envs, args).output().unwrap()
    }

    fn out(&self) -> PathBuf {
        self.t.0.join("shot.png")
    }

    /// `--json screenshot -o F` with more global arguments in front.
    fn shot_with(&self, envs: &[(&str, &str)], global: &[&str]) -> Value {
        let out = self.out();
        let mut args = vec!["--json"];
        args.extend(global);
        args.extend(["screenshot", "-o", out.to_str().unwrap()]);
        let o = self.run(envs, &args);
        serde_json::from_slice(&o.stdout).unwrap_or_else(|e| {
            panic!("{e}: {o:?}");
        })
    }

    fn shot(&self) -> Value {
        self.shot_with(&[], &[])
    }

    /// A shot that starts nothing in the background.
    fn shot_alone(&self) -> Value {
        self.shot_with(&[("ADB2_NO_BACKGROUND", "1")], &[])
    }

    /// A live helper that the host knows of: the explicit route captured once.
    fn warm(&self) {
        {
            let mut d = self.dev.lock().unwrap();
            (d.listening, d.jar_pushed) = (true, true);
        }
        let v = self.shot_with(&[], &["--via", "agent"]);
        assert_eq!(
            (v["via"].as_str(), v["ok"].as_bool()),
            (Some("agent"), Some(true)),
            "{v}"
        );
        self.clear();
    }

    fn set(&self, f: impl FnOnce(&mut Dev)) {
        f(&mut self.dev.lock().unwrap());
    }

    fn clear(&self) {
        self.set(|d| {
            d.log.clear();
            d.wire.clear();
            d.ops.clear();
        });
    }

    fn log(&self) -> Vec<String> {
        self.dev.lock().unwrap().log.clone()
    }

    fn wire(&self) -> Vec<String> {
        self.dev.lock().unwrap().wire.clone()
    }

    fn ops(&self) -> Vec<u8> {
        self.dev.lock().unwrap().ops.clone()
    }

    fn count(&self, what: &str) -> usize {
        self.log().iter().filter(|l| *l == what).count()
    }

    fn stock_calls(&self) -> usize {
        std::fs::read_to_string(self.t.0.join("calls.log"))
            .unwrap_or_default()
            .lines()
            .count()
    }

    /// Wait until the device saw `what`, then until the detached process has let its lock go.
    fn wait_background(&self, what: impl Fn(&Dev) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !what(&self.dev.lock().unwrap()) {
            assert!(Instant::now() < end, "never seen; log {:?}", self.log());
            std::thread::sleep(Duration::from_millis(20));
        }
        self.wait_unlocked();
    }

    fn wait_unlocked(&self) {
        for e in std::fs::read_dir(self.t.0.join("state")).unwrap().flatten() {
            if e.file_name().to_string_lossy().ends_with(".install") {
                std::fs::File::open(e.path()).unwrap().lock().unwrap();
            }
        }
    }

    /// Long enough for a detached process with no start delay to have reached the device.
    fn settle(&self) {
        std::thread::sleep(Duration::from_millis(600));
    }
}

fn reason(v: &Value) -> &str {
    v["fallback_reason"].as_str().unwrap_or_default()
}

// ---- the foreground call ----

#[test]
fn a_known_live_helper_serves_the_shot_with_one_connection() {
    let f = fake("warm");
    f.warm();
    let v = f.shot();
    assert_eq!(v["via"], "agent", "{v}");
    assert_eq!(v["ok"], true);
    assert_eq!(
        (v["width"].as_u64(), v["height"].as_u64()),
        (Some(3), Some(7))
    );
    assert_eq!(v["bytes"].as_u64(), Some(helper_png().len() as u64));
    assert_eq!(v["path"], f.out().to_str().unwrap());
    assert!(v.get("fallback_reason").is_none(), "{v}");
    assert!(
        v.get("agent_pushed").is_none() && v.get("agent_installed").is_none(),
        "{v}"
    );
    assert_eq!(std::fs::read(f.out()).unwrap(), helper_png());
    let wire = f.wire();
    assert_eq!(wire.len(), 2, "{wire:?}");
    assert_eq!(wire[0], "host:tport:serial:fake");
    assert!(wire[1].starts_with("localabstract:adb2-ui-"), "{wire:?}");
    assert_eq!(f.ops(), [0x30]);
    assert_eq!(f.stock_calls(), 0);
}

#[test]
fn with_no_record_nothing_is_sent_about_the_helper() {
    let f = fake("norecord");
    f.set(|d| d.listening = true);
    let v = f.shot_alone();
    assert_eq!(v["via"], "stock-adb", "{v}");
    assert_eq!(f.wire(), Vec::<String>::new());
    assert!(!f.t.0.join("state/secret").exists(), "no secret is created");
    // with no `-s` today's route asks for the serial, once, and the helper route adds nothing
    let out = f.out();
    let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
    c.hermetic().env("PATH", &f.t.0).path_stock();
    c.env("ADB2_STATE_DIR", f.t.0.join("state"));
    c.env("ADB2_AGENT_DIR", f.t.0.join("no-agents"));
    c.env("ADB2_NO_BACKGROUND", "1");
    c.args([
        "-P",
        &f.port.to_string(),
        "screenshot",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert!(c.output().unwrap().status.success());
    assert_eq!(f.wire(), ["host:get-serialno"]);
}

#[test]
fn a_record_expires_before_the_helpers_own_idle_limit() {
    let f = fake("expiry");
    f.warm();
    let age = |secs| {
        for e in std::fs::read_dir(f.t.0.join("state")).unwrap().flatten() {
            if e.file_name().to_string_lossy().starts_with("flag-") {
                let file = std::fs::File::options().write(true).open(e.path()).unwrap();
                file.set_modified(std::time::SystemTime::now() - Duration::from_secs(secs))
                    .unwrap();
            }
        }
    };
    // a shot renews it
    age(280);
    assert_eq!(f.shot_alone()["via"], "agent");
    let renewed = std::fs::read_dir(f.t.0.join("state"))
        .unwrap()
        .flatten()
        .any(|e| {
            e.file_name().to_string_lossy().starts_with("flag-")
                && e.metadata().unwrap().modified().unwrap().elapsed().unwrap()
                    < Duration::from_secs(5)
        });
    assert!(renewed);
    age(280);
    assert_eq!(f.shot_alone()["via"], "agent");
    f.clear();
    age(295);
    assert_eq!(f.shot_alone()["via"], "stock-adb");
    assert_eq!(f.log(), Vec::<String>::new());
}

#[test]
fn every_error_code_falls_back_names_it_and_forgets_the_record() {
    let digest = "a".repeat(64);
    for (status, body, code) in [
        (
            1u8,
            "unsupported\nno display token".to_owned(),
            "unsupported",
        ),
        (1, "too_large\n17000000 bytes".to_owned(), "too_large"),
        (1, "capture_failed\nno frame".to_owned(), "capture_failed"),
        (1, format!("no_library\narm64-v8a {digest}"), "no_library"),
        (
            1,
            format!("bad_library\narm64-v8a {digest} x"),
            "bad_library",
        ),
        (2, "bad_request\nunknown op 48".to_owned(), "bad_request"),
        (1, "other\nboom".to_owned(), "other"),
    ] {
        let f = fake(&format!("code-{code}"));
        f.warm();
        f.set(|d| d.shot = Shot::Err(status, body.into_bytes()));
        let v = f.shot_alone();
        assert_eq!(v["via"], "stock-adb", "{v}");
        assert_eq!(v["ok"], true, "{v}");
        assert!(reason(&v).contains(code), "{code}: {v}");
        assert_eq!(std::fs::read(f.out()).unwrap(), stock_png());
        assert_eq!(
            f.ops(),
            [0x30],
            "{code}: one try, no push in the foreground"
        );
        assert_eq!(f.log(), ["localabstract"], "{code}");
        f.clear();
        f.shot_alone();
        assert_eq!(f.log(), Vec::<String>::new(), "{code}: forgotten");
    }
}

#[test]
fn a_dead_or_stale_helper_falls_back_and_is_forgotten() {
    for case in ["closed", "dies", "not-png", "other-jar"] {
        let f = fake(&format!("dead-{case}"));
        f.warm();
        f.set(|d| match case {
            "closed" => d.listening = false,
            "dies" => d.shot = Shot::Close,
            "not-png" => d.shot = Shot::NotAPng,
            _ => d.other_jar = true,
        });
        let v = f.shot_alone();
        assert_eq!(v["via"], "stock-adb", "{case}: {v}");
        assert!(
            reason(&v).starts_with("helper capture not used"),
            "{case}: {v}"
        );
        assert_eq!(std::fs::read(f.out()).unwrap(), stock_png());
        if case == "other-jar" {
            assert_eq!(f.ops(), [0u8; 0], "nothing is asked of another jar");
        }
        assert_eq!(
            f.count("start"),
            0,
            "{case}: the foreground call starts nothing"
        );
        f.clear();
        f.shot_alone();
        assert_eq!(f.log(), Vec::<String>::new(), "{case}: forgotten");
    }
}

#[test]
fn a_full_helper_is_passed_over_and_still_remembered() {
    let f = fake("busy");
    f.warm();
    f.set(|d| d.busy = true);
    let v = f.shot_alone();
    assert_eq!(v["via"], "stock-adb", "{v}");
    assert!(reason(&v).contains("too many"), "{v}");
    f.set(|d| d.busy = false);
    assert_eq!(f.shot_alone()["via"], "agent");
}

#[test]
fn a_hung_helper_costs_a_few_seconds_once() {
    let f = fake("hung");
    f.warm();
    f.set(|d| d.shot = Shot::Hang);
    let t = Instant::now();
    let v = f.shot_alone();
    assert!(t.elapsed() < Duration::from_secs(6), "{:?}", t.elapsed());
    assert_eq!(v["via"], "stock-adb", "{v}");
    assert!(reason(&v).contains("no answer"), "{v}");
    f.clear();
    let t = Instant::now();
    assert_eq!(f.shot_alone()["via"], "stock-adb");
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    assert_eq!(f.log(), Vec::<String>::new(), "a hung helper is skipped");
}

#[test]
fn the_helper_attempt_leaves_the_timeout_to_the_fallback() {
    let f = fake("timeout");
    f.warm();
    f.set(|d| d.shot = Shot::Hang);
    let t = Instant::now();
    let v = f.shot_with(&[("ADB2_NO_BACKGROUND", "1")], &["--timeout", "2000"]);
    assert_eq!(v["via"], "stock-adb", "{v}");
    assert_eq!(v["ok"], true, "{v}");
    assert!(
        t.elapsed() < Duration::from_millis(2500),
        "{:?}",
        t.elapsed()
    );
}

#[test]
fn via_native_stock_and_the_off_switch_leave_a_known_helper_alone() {
    let f = fake("routes");
    f.warm();
    f.shot_with(&[], &["--via", "stock"]);
    assert_eq!(f.log(), Vec::<String>::new());
    f.shot_with(&[("ADB2_RESIDENT", "off")], &[]);
    assert!(
        !f.log().contains(&"localabstract".to_owned()),
        "{:?}",
        f.log()
    );
    f.clear();
    assert!(
        f.run(&[], &["exec-out", "screencap", "-p"])
            .status
            .success()
    );
    assert!(
        !f.log().contains(&"localabstract".to_owned()),
        "{:?}",
        f.log()
    );
}

// ---- the detached step ----

#[test]
fn after_a_shot_the_helper_is_started_and_proven_and_then_serves() {
    let f = fake("cold");
    let sha: [u8; 32] = Sha256::digest(LIB).into();
    f.set(|d| d.shot = Shot::NeedsLibrary(sha));
    let v = f.shot();
    assert_eq!(v["via"], "stock-adb", "{v}");
    f.wait_background(|d| d.ops.len() == 2);
    let log = f.log();
    let shot_side: Vec<&str> = log
        .iter()
        .filter(|l| *l == "sdk" || *l == "start" || l.starts_with("push "))
        .map(|l| {
            if l.ends_with(".jar") {
                "push jar"
            } else if l.ends_with(".so") {
                "push lib"
            } else {
                l
            }
        })
        .collect();
    assert_eq!(
        shot_side,
        ["sdk", "start", "push jar", "start", "push lib"],
        "{log:?}"
    );
    let pushed = f.dev.lock().unwrap().pushed.clone();
    assert_eq!(pushed[1].1, LIB);
    assert_eq!(f.ops(), [0x30, 0x30]);
    f.clear();
    let v = f.shot();
    assert_eq!(v["via"], "agent", "{v}");
    assert_eq!(f.log(), ["localabstract"]);
    assert_eq!(f.stock_calls(), 1);
    assert_eq!(
        std::fs::read(f.out()).unwrap(),
        helper_png(),
        "the proving shot is stored nowhere"
    );
}

#[test]
fn a_library_that_is_not_ours_is_never_pushed() {
    let f = fake("foreignlib");
    f.set(|d| (d.listening, d.jar_pushed, d.shot) = (true, true, Shot::NeedsLibrary([9; 32])));
    f.shot();
    f.wait_background(|d| d.ops.len() == 1);
    assert!(
        f.log().iter().all(|l| !l.starts_with("push ")),
        "{:?}",
        f.log()
    );
}

#[test]
fn nothing_is_started_for_these_calls() {
    for case in [
        "stock", "native", "exec-out", "args", "failed", "optout", "off", "connect", "nostate",
    ] {
        let f = fake(&format!("nostart-{case}"));
        f.set(|d| (d.listening, d.jar_pushed) = (false, true));
        match case {
            "stock" => drop(f.shot_with(&[], &["--via", "stock"])),
            "native" => drop(f.shot_with(&[], &["--via", "native"])),
            "exec-out" => drop(f.run(&[], &["exec-out", "screencap", "-p"])),
            "failed" => {
                std::fs::write(f.t.0.join("answer"), b"no").unwrap();
                assert_eq!(f.shot()["ok"], false);
            }
            "args" => drop(f.run(&[], &["screenshot", "-d", "0"])),
            "optout" => drop(f.shot_alone()),
            "off" => drop(f.shot_with(&[("ADB2_RESIDENT", "off")], &[])),
            "connect" => drop(f.shot_with(&[("ADB2_RESIDENT", "connect")], &[])),
            _ => {
                std::fs::write(f.t.0.join("state"), b"a file, not a directory").unwrap();
                assert_eq!(f.shot()["ok"], true);
            }
        }
        f.settle();
        for seen in ["start", "localabstract", "sdk"] {
            assert_eq!(f.count(seen), 0, "{case}: {:?}", f.log());
        }
    }
}

#[test]
fn old_api_levels_and_root_are_left_alone_and_remembered() {
    for case in ["sdk33", "root"] {
        let f = fake(case);
        f.set(|d| {
            d.jar_pushed = true;
            match case {
                "sdk33" => d.sdk = "33",
                _ => d.start_says = Some("ROOT"),
            }
        });
        f.shot();
        f.wait_background(|d| {
            d.log
                .iter()
                .any(|l| l == if case == "root" { "start" } else { "sdk" })
        });
        assert_eq!(
            f.count("start"),
            usize::from(case == "root"),
            "{:?}",
            f.log()
        );
        f.clear();
        // past the 30 s window in which no second process is spawned at all
        forget_spawn_window(&f);
        f.shot();
        f.settle();
        for seen in ["start", "localabstract", "sdk"] {
            assert_eq!(f.count(seen), 0, "{case}: {:?}", f.log());
        }
    }
}

/// Ages every flag file past the 30 s spawn window, but not past any backoff.
fn forget_spawn_window(f: &Fake) {
    age_flags(f, 60);
}

fn age_flags(f: &Fake, secs: u64) {
    for e in std::fs::read_dir(f.t.0.join("state")).unwrap().flatten() {
        if e.file_name().to_string_lossy().starts_with("flag-") {
            let file = std::fs::File::options().write(true).open(e.path()).unwrap();
            file.set_modified(std::time::SystemTime::now() - Duration::from_secs(secs))
                .unwrap();
        }
    }
}

#[test]
fn a_failed_start_is_not_retried_for_minutes() {
    let f = fake("backoff");
    f.set(|d| d.start_says = Some("adb2-ui error setup mkdir"));
    f.shot();
    f.wait_background(|d| d.log.iter().any(|l| l == "start"));
    f.clear();
    forget_spawn_window(&f);
    assert_eq!(f.shot()["via"], "stock-adb");
    f.settle();
    assert_eq!(f.count("start"), 0, "{:?}", f.log());
}

/// A helper that stays up and fails every capture: one try by the detached step, then minutes of
/// nothing, not a process and a capture per shot.
#[test]
fn a_helper_that_keeps_failing_is_tried_once_in_minutes() {
    let f = fake("keeps-failing");
    f.warm();
    f.set(|d| d.shot = Shot::Err(1, b"capture_failed\nno frame".to_vec()));
    f.shot();
    // the foreground try, then the detached one
    f.wait_background(|d| d.ops.len() == 2);
    f.clear();
    for _ in 0..4 {
        // past the 30 s window in which no second process is spawned at all
        forget_spawn_window(&f);
        assert_eq!(f.shot()["via"], "stock-adb");
        f.settle();
    }
    assert_eq!(
        f.ops(),
        [0u8; 0],
        "no capture attempt, foreground or detached"
    );
    // (the `getprop` of the agent install step, which has no agent to push here, is not ours)
    for seen in ["start", "localabstract", "sdk"] {
        assert_eq!(f.count(seen), 0, "{:?}", f.log());
    }
}

/// How long each kind of failure keeps the next try away: nothing just under, a try just over.
#[test]
fn each_backoff_lasts_as_long_as_its_cause() {
    for (case, secs) in [
        ("failed", 600),
        ("unsupported", 3600),
        ("root", 3600),
        ("sdk33", 86_400),
    ] {
        let f = fake(&format!("window-{case}"));
        f.set(|d| {
            d.jar_pushed = true;
            match case {
                "failed" => d.start_says = Some("adb2-ui error setup mkdir"),
                "root" => d.start_says = Some("ROOT"),
                "sdk33" => d.sdk = "33",
                _ => {
                    d.listening = true;
                    d.shot = Shot::Err(1, b"unsupported\nno display token".to_vec());
                }
            }
        });
        let tried = |d: &Dev| d.log.iter().any(|l| l == "start" || l == "sdk") || !d.ops.is_empty();
        f.shot();
        f.wait_background(tried);
        f.settle();
        f.clear();
        age_flags(&f, secs - 10);
        f.shot();
        f.settle();
        assert!(
            !tried(&f.dev.lock().unwrap()),
            "{case}: tried within {secs} s: {:?}",
            f.log()
        );
        age_flags(&f, secs + 10);
        f.shot();
        f.wait_background(tried);
    }
}

#[test]
fn a_live_helper_of_another_jar_is_left_alone() {
    let f = fake("otherjar-bg");
    f.set(|d| (d.listening, d.other_jar) = (true, true));
    f.shot();
    f.wait_background(|d| d.log.iter().any(|l| l == "localabstract"));
    f.settle();
    assert_eq!(f.ops(), [0u8; 0], "no release, no shot");
    assert_eq!(f.count("start"), 0, "{:?}", f.log());
}

#[test]
fn concurrent_shots_start_one_helper() {
    let f = fake("concurrent");
    f.set(|d| d.jar_pushed = true);
    std::thread::scope(|s| {
        for i in 0..6 {
            let f = &f;
            s.spawn(move || {
                let out = f.t.0.join(format!("shot{i}.png"));
                let o = f.run(&[], &["screenshot", "-o", out.to_str().unwrap()]);
                assert!(o.status.success(), "{o:?}");
            });
        }
    });
    f.wait_background(|d| !d.ops.is_empty());
    f.settle();
    assert_eq!(f.count("start"), 1, "{:?}", f.log());
}

#[test]
fn a_failing_background_step_changes_nothing_the_caller_sees() {
    let f = fake("quiet");
    f.set(|d| d.start_says = Some("adb2-ui error setup mkdir"));
    let with = f.run(&[], &["screenshot"]);
    f.wait_background(|d| d.log.iter().any(|l| l == "start"));
    let without = f.run(&[("ADB2_NO_BACKGROUND", "1")], &["screenshot"]);
    assert_eq!(with.status.code(), Some(0));
    assert_eq!(
        (with.status.code(), &with.stdout, &with.stderr),
        (without.status.code(), &without.stdout, &without.stderr)
    );
}

/// `output()` returns at the end of both pipes, so a detached child that held one would show as
/// the whole start delay.
#[test]
fn a_reader_of_the_callers_pipes_is_not_held_by_the_detached_step() {
    let f = fake("pipe");
    f.set(|d| d.jar_pushed = true);
    let t = Instant::now();
    let o = f.run(&[("ADB2_BG_START_DELAY_MS", "4000")], &["screenshot"]);
    assert!(o.status.success(), "{o:?}");
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    assert_eq!(f.count("start"), 0);
    f.wait_background(|d| d.log.iter().any(|l| l == "start"));
}

#[test]
fn shots_during_the_start_delay_put_the_start_off() {
    let f = fake("delay");
    f.set(|d| d.jar_pushed = true);
    let env = [("ADB2_BG_START_DELAY_MS", "700")];
    let t = Instant::now();
    f.shot_with(&env, &[]);
    while t.elapsed() < Duration::from_millis(1800) {
        std::thread::sleep(Duration::from_millis(100));
        f.shot_with(&env, &[]);
        assert_eq!(
            f.count("start"),
            0,
            "started {:?} into a loop of shots",
            t.elapsed()
        );
    }
    f.wait_background(|d| d.log.iter().any(|l| l == "start"));
}

#[test]
fn the_detached_step_ends_at_its_deadline() {
    let f = fake("deadline");
    f.set(|d| (d.listening, d.jar_pushed, d.shot) = (true, true, Shot::Hang));
    f.shot_with(&[("ADB2_BG_DEADLINE_MS", "900")], &[]);
    let t = Instant::now();
    f.wait_background(|d| !d.ops.is_empty());
    assert!(t.elapsed() < Duration::from_secs(4), "{:?}", t.elapsed());
}

// ---- --via agent ----

#[test]
fn via_agent_starts_the_helper_pushes_the_library_and_captures() {
    let f = fake("explicit");
    let sha: [u8; 32] = Sha256::digest(LIB).into();
    f.set(|d| d.shot = Shot::NeedsLibrary(sha));
    let v = f.shot_with(&[], &["--via", "agent"]);
    assert_eq!(
        (v["via"].as_str(), v["ok"].as_bool()),
        (Some("agent"), Some(true)),
        "{v}"
    );
    assert_eq!(std::fs::read(f.out()).unwrap(), helper_png());
    assert_eq!(f.count("start"), 2);
    assert_eq!(f.ops(), [0x30, 0x30]);
    assert_eq!(f.stock_calls(), 0);
    assert_eq!(f.shot_alone()["via"], "agent");
}

#[test]
fn via_agent_never_falls_back() {
    for (name, shot, want) in [
        (
            "unsupported",
            Shot::Err(1, b"unsupported\nno display token".to_vec()),
            "no display token",
        ),
        ("notpng", Shot::NotAPng, "PNG"),
        ("closed", Shot::Close, "helper"),
    ] {
        let f = fake(&format!("strict-{name}"));
        f.set(|d| (d.listening, d.jar_pushed, d.shot) = (true, true, shot));
        let v = f.shot_with(&[], &["--via", "agent"]);
        assert_eq!(v["ok"], false, "{v}");
        assert_eq!(v["via"], "agent", "{v}");
        assert!(
            v["error"]["message"].as_str().unwrap().contains(want),
            "{v}"
        );
        assert_eq!(v["status"], 14, "{v}");
        assert!(!f.out().exists());
        assert_eq!(f.stock_calls(), 0);
    }
}

#[test]
fn via_agent_with_screencap_arguments_is_a_usage_error() {
    let f = fake("explicit-args");
    let o = f.run(&[], &["--via", "agent", "screenshot", "-d", "1"]);
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    assert_eq!(f.log(), Vec::<String>::new());
}
