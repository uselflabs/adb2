//! `adb2 screenshot` through the binary. Two stand-ins: a fake adb server that also plays the
//! device (`adb2-core/tests/support/shot_device.rs`: deploys the agent, runs the real encoder on a
//! raw frame the test chooses), and a stock `adb` shell stub that logs its argv and answers
//! `exec-out screencap -p` with a PNG or text of the test's choosing.
#![cfg(unix)]

#[path = "../../adb2-core/tests/fake_server.rs"]
mod fake_server;
#[path = "support/hermetic.rs"]
mod hermetic;
#[path = "../../adb2-core/tests/support/shot_device.rs"]
mod shot_device;

use hermetic::Hermetic;
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn tempdir(name: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("adb2-shot-it-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

/// What the stock stub prints for `exec-out screencap -p ...`: the bytes of this file.
fn stock_stub(dir: &Path, answer: &[u8]) {
    std::fs::write(dir.join("answer"), answer).unwrap();
    let body = format!(
        "#!/bin/sh\nPATH=/usr/bin:/bin\nIFS='|'; echo \"$*\" >> '{log}'\nunset IFS\ncat '{ans}'\n",
        log = dir.join("calls.log").display(),
        ans = dir.join("answer").display()
    );
    let p = dir.join("adb");
    std::fs::write(&p, body).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn stock_calls(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("calls.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A PNG made from the fake device's frame by the real encoder: what stock would print.
fn stock_png() -> Vec<u8> {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let raw = shot_device::frame_2x2();
    assert_eq!(
        adb2_agent::pngenc::run(&mut raw.as_slice(), &mut out, &mut err),
        0
    );
    out
}

fn agent_dir(t: &Path) -> PathBuf {
    let d = t.join("agents");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("adb2-agent-aarch64-linux-android"), shot_device::BIN).unwrap();
    d
}

fn adb2(t: &Path, port: Option<u16>, args: &[&str]) -> Output {
    adb2_with(t, port, true, args)
}

/// `stock: false` leaves the hermetic "no stock adb anywhere" in place: spawning stock fails.
fn adb2_with(t: &Path, port: Option<u16>, stock: bool, args: &[&str]) -> Output {
    adb2_sel(t, port, stock, Some("fake"), args)
}

/// `serial: None` names no device (`-s` absent): the server picks the only one.
fn adb2_sel(
    t: &Path,
    port: Option<u16>,
    stock: bool,
    serial: Option<&str>,
    args: &[&str],
) -> Output {
    adb2_env(t, port, stock, serial, &[], args)
}

fn adb2_env(
    t: &Path,
    port: Option<u16>,
    stock: bool,
    serial: Option<&str>,
    envs: &[(&str, &str)],
    args: &[&str],
) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
    c.hermetic().env("PATH", t);
    if stock {
        c.path_stock();
    }
    c.env("ADB2_STATE_DIR", t.join("state"));
    c.envs(envs.iter().copied());
    c.env("ADB2_AGENT_DIR", agent_dir(t));
    if let Some(p) = port {
        c.args(["-P", &p.to_string()]);
    }
    if let Some(sn) = serial {
        c.args(["-s", sn]);
    }
    c.args(args).stdin(Stdio::null()).output().unwrap()
}

fn json(o: &Output) -> Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| {
        panic!(
            "not one JSON object: {e}: {} / {}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    })
}

fn decode(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let mut r = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut buf = vec![0; r.output_buffer_size()];
    let i = r.next_frame(&mut buf).unwrap();
    buf.truncate(i.buffer_size());
    (i.width, i.height, buf)
}

/// A device that shows the 2x2 frame and already has the agent (a warm start).
fn fake_with_frame() -> shot_device::Fake {
    let f = cold_fake();
    shot_device::preinstall(&f.dev);
    f
}

/// The same device before the first shot: the agent is not installed.
fn cold_fake() -> shot_device::Fake {
    let f = shot_device::start();
    *f.dev.raw.lock().unwrap() = shot_device::frame_2x2();
    f
}

#[test]
fn json_native_writes_the_png_and_reports_it() {
    let t = tempdir("native");
    let f = cold_fake();
    let out = t.0.join("shot.png");
    // --via native may not use stock: it installs the agent first, then shoots
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &[
            "--json",
            "--via",
            "native",
            "screenshot",
            "-o",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    assert!(o.stderr.is_empty());
    let v = json(&o);
    assert_eq!(v["op"], "screenshot");
    assert_eq!(v["via"], "native");
    assert_eq!(v["ok"], true);
    assert_eq!(
        (v["width"].as_u64(), v["height"].as_u64()),
        (Some(2), Some(2))
    );
    assert_eq!(v["agent_pushed"], true);
    assert_eq!(v["path"], out.to_str().unwrap());
    let bytes = std::fs::read(&out).unwrap();
    assert_eq!(v["bytes"].as_u64(), Some(bytes.len() as u64));
    assert_eq!(decode(&bytes).2, shot_device::frame_2x2()[16..]);
    assert!(stock_calls(&t.0).is_empty(), "native must not start stock");
    // the second shot finds the agent in place: one device service in all
    let before = shot_device::device_services(&f.dev).len();
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &["--json", "screenshot", "-o", out.to_str().unwrap()],
    );
    let v = json(&o);
    assert_eq!(
        (v["via"].clone(), v["agent_pushed"].clone()),
        ("native".into(), false.into())
    );
    assert_eq!(shot_device::device_services(&f.dev).len() - before, 1);
}

#[test]
fn plain_mode_prints_nothing_with_o_and_the_png_on_stdout_without_it() {
    let t = tempdir("plain");
    let f = fake_with_frame();
    let out = t.0.join("a.png");
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &["screenshot", "-o", out.to_str().unwrap()],
    );
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stdout.is_empty() && o.stderr.is_empty());
    let o2 = adb2(&t.0, Some(f.addr.port()), &["screenshot"]);
    assert_eq!(o2.status.code(), Some(0));
    assert_eq!(decode(&o2.stdout).2, shot_device::frame_2x2()[16..]);
    assert_eq!(decode(&std::fs::read(&out).unwrap()).0, 2);
}

#[test]
fn a_cut_short_screencap_falls_back_to_stock_and_says_why() {
    let t = tempdir("short");
    let f = fake_with_frame();
    prime(&t.0, f.addr.port());
    f.dev.raw.lock().unwrap().truncate(20);
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &["--json", "screenshot", "-o", out.to_str().unwrap()],
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = json(&o);
    assert_eq!(v["via"], "stock-adb");
    let why = v["fallback_reason"].as_str().unwrap();
    assert!(why.contains("encoder exited 2"), "{why}");
    assert_eq!(
        std::fs::read(&out).unwrap(),
        std::fs::read(t.0.join("answer")).unwrap()
    );
    let calls = stock_calls(&t.0);
    assert_eq!(calls.len(), 1);
    assert!(calls[0].ends_with("exec-out|screencap|-p"), "{calls:?}");
}

#[test]
fn via_native_never_hands_over_and_leaves_no_file() {
    let t = tempdir("strict");
    let f = fake_with_frame();
    f.dev.raw.lock().unwrap().truncate(20);
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &[
            "--json",
            "--via",
            "native",
            "screenshot",
            "-o",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(o.status.code(), Some(14));
    let v = json(&o);
    assert_eq!(
        (v["ok"].clone(), v["error"]["kind"].clone()),
        (false.into(), "server".into())
    );
    assert!(!out.exists());
    assert!(stock_calls(&t.0).is_empty());
}

#[test]
fn extra_screencap_arguments_take_the_stock_route() {
    let t = tempdir("extra");
    let f = fake_with_frame();
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &[
            "--json",
            "screenshot",
            "-d",
            "42",
            "-o",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = json(&o);
    assert_eq!(v["via"], "stock-adb");
    assert!(v["fallback_reason"].as_str().unwrap().contains("-d 42"));
    assert!(stock_calls(&t.0)[0].ends_with("exec-out|screencap|-p|-d|42"));
    assert!(
        f.dev.log.lock().unwrap().is_empty(),
        "the device must not be touched by adb2 itself"
    );
}

#[test]
fn a_device_without_shell_v2_takes_the_stock_route() {
    let t = tempdir("nov2");
    let f = fake_with_frame();
    prime(&t.0, f.addr.port());
    *f.dev.no_v2.lock().unwrap() = true;
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &["--json", "screenshot", "-o", out.to_str().unwrap()],
    );
    let v = json(&o);
    assert_eq!(v["via"], "stock-adb", "{v}");
    assert!(v["fallback_reason"].as_str().unwrap().contains("shell_v2"));
}

#[test]
fn stock_text_instead_of_a_png_is_an_error_not_a_file() {
    let t = tempdir("text");
    stock_stub(
        &t.0,
        b"Failed to take take screenshot. Display Id '0' is not valid.\n",
    );
    let out = t.0.join("shot.png");
    let o = adb2(
        &t.0,
        None,
        &[
            "--json",
            "--via",
            "stock",
            "screenshot",
            "-o",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(o.status.code(), Some(14));
    let v = json(&o);
    assert_eq!(v["error"]["kind"], "protocol");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Display Id '0'")
    );
    assert!(!out.exists());
}

#[test]
fn json_mode_needs_a_file_and_asks_nothing_of_the_device() {
    let t = tempdir("usage");
    let o = adb2(&t.0, None, &["--json", "screenshot"]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(json(&o)["error"]["kind"], "usage");
    let o = adb2(&t.0, None, &["--json", "screenshot", "-o"]);
    assert_eq!(o.status.code(), Some(2));
    let o = adb2(&t.0, None, &["--via", "agent", "screenshot", "-o", "x"]);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn a_server_that_never_answers_ends_at_the_budget() {
    use fake_server::{Fake, Step};
    let t = tempdir("timeout");
    // the features query is the first thing the native route sends; the server then goes silent
    let silent = || {
        vec![
            Step::Expect(b"0016host-serial:fake:features".to_vec()),
            Step::Sleep(4000),
        ]
    };
    let f = Fake::start(vec![silent(), silent()]);
    prime(&t.0, f.addr.port());
    let started = std::time::Instant::now();
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &[
            "--json",
            "--timeout",
            "400",
            "screenshot",
            "-o",
            t.0.join("x.png").to_str().unwrap(),
        ],
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(3));
    assert_eq!(
        o.status.code(),
        Some(30),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    assert_eq!(json(&o)["error"]["kind"], "timeout");
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &[
            "--timeout",
            "400",
            "screenshot",
            "-o",
            t.0.join("x.png").to_str().unwrap(),
        ],
    );
    assert_eq!(o.status.code(), Some(124));
}

#[test]
fn via_native_with_screencap_arguments_is_refused_and_stock_never_runs() {
    let t = tempdir("native-extra");
    let f = fake_with_frame();
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &[
            "--json",
            "--via",
            "native",
            "screenshot",
            "-d",
            "42",
            "-o",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(
        o.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    assert_eq!(json(&o)["error"]["kind"], "usage");
    assert!(
        stock_calls(&t.0).is_empty(),
        "--via native handed over to stock"
    );
    assert!(!out.exists());
}

#[test]
fn dev_null_and_symlinked_targets_are_written_in_place() {
    let t = tempdir("targets");
    let f = fake_with_frame();
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &["screenshot", "-o", "/dev/null"],
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let real = t.0.join("real.png");
    std::fs::write(&real, b"old").unwrap();
    let link = t.0.join("link.png");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &["screenshot", "-o", link.to_str().unwrap()],
    );
    assert_eq!(o.status.code(), Some(0));
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(decode(&std::fs::read(&real).unwrap()).0, 2);
}

#[test]
fn json_refuses_an_output_file_that_is_its_own_stdout() {
    let t = tempdir("stdout-target");
    let f = fake_with_frame();
    let sink = t.0.join("sink.txt");
    let link = t.0.join("link.png");
    std::os::unix::fs::symlink(&sink, &link).unwrap();
    for target in [sink.clone(), link, PathBuf::from("/dev/stdout")] {
        let out = std::fs::File::create(&sink).unwrap();
        let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
        c.hermetic().path_stock().env("PATH", &t.0);
        c.env("ADB2_AGENT_DIR", agent_dir(&t.0));
        let o = c
            .args([
                "-P",
                &f.addr.port().to_string(),
                "-s",
                "fake",
                "--json",
                "screenshot",
                "-o",
            ])
            .arg(&target)
            .stdin(Stdio::null())
            .stdout(out)
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(2), "{}", target.display());
        let body = std::fs::read_to_string(&sink).unwrap();
        assert!(body.contains("\"kind\":\"usage\""), "{body}");
        assert!(!body.contains("PNG"), "{body}");
    }
    assert!(
        f.dev.log.lock().unwrap().is_empty(),
        "no device work before the refusal"
    );
}

#[test]
fn a_fifo_target_is_a_usage_error_before_any_device_work() {
    let t = tempdir("fifo");
    let f = fake_with_frame();
    let fifo = t.0.join("pipe");
    let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
    // SAFETY: c is a valid NUL-terminated path.
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &["--json", "screenshot", "-o", fifo.to_str().unwrap()],
    );
    assert_eq!(
        o.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    assert_eq!(json(&o)["error"]["kind"], "usage");
    assert!(f.dev.log.lock().unwrap().is_empty());
}

#[test]
fn a_cold_default_shot_is_stock_while_the_agent_installs_for_the_next_one() {
    let t = tempdir("cold");
    let f = cold_fake();
    prime(&t.0, f.addr.port());
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &["--json", "screenshot", "-o", out.to_str().unwrap()],
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = json(&o);
    assert_eq!(v["via"], "stock-adb");
    assert!(
        v["fallback_reason"]
            .as_str()
            .unwrap()
            .starts_with("agent-installing"),
        "{v}"
    );
    assert_eq!(v["agent_installed"], true);
    assert_eq!(
        std::fs::read(&out).unwrap(),
        std::fs::read(t.0.join("answer")).unwrap()
    );
    assert_eq!(stock_calls(&t.0).len(), 1);
    assert!(
        f.dev
            .fs
            .lock()
            .unwrap()
            .contains_key(&adb2_core::agent::remote_path(shot_device::BIN))
    );
    // the next one is warm and never touches stock
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &["--json", "screenshot", "-o", out.to_str().unwrap()],
    );
    assert_eq!(json(&o)["via"], "native");
    assert_eq!(stock_calls(&t.0).len(), 1);
}

#[test]
fn a_cold_shot_still_comes_when_the_agent_cannot_be_installed() {
    let t = tempdir("cold-noagent");
    let f = cold_fake();
    prime(&t.0, f.addr.port());
    *f.dev.abi.lock().unwrap() = Some("armeabi-v7a".into());
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &["--json", "screenshot", "-o", out.to_str().unwrap()],
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = json(&o);
    assert_eq!(
        (v["via"].clone(), v["agent_installed"].clone()),
        ("stock-adb".into(), false.into())
    );
    assert!(
        v["fallback_reason"]
            .as_str()
            .unwrap()
            .contains("armeabi-v7a"),
        "{v}"
    );
    assert!(out.exists());
}

fn part_files(f: &shot_device::Fake) -> Vec<String> {
    let mut v: Vec<String> = f
        .dev
        .fs
        .lock()
        .unwrap()
        .keys()
        .filter(|k| k.contains(".part."))
        .cloned()
        .collect();
    v.sort();
    v
}

fn agent_present(f: &shot_device::Fake) -> bool {
    f.dev
        .fs
        .lock()
        .unwrap()
        .contains_key(&adb2_core::agent::remote_path(shot_device::BIN))
}

/// A push that stalls on a slow link must not hold the shot stock already delivered: the call
/// ends at stock plus the grace, the stalled push is abandoned and its temporary file removed.
#[test]
fn a_stalled_cold_push_is_abandoned_after_the_grace_and_leaves_no_part_file() {
    let t = tempdir("cold-stall");
    let f = cold_fake();
    prime(&t.0, f.addr.port());
    *f.dev.push_delay_ms.lock().unwrap() = 8000;
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let started = std::time::Instant::now();
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &[
            "--timeout",
            "20000",
            "--json",
            "screenshot",
            "-o",
            out.to_str().unwrap(),
        ],
    );
    let took = started.elapsed();
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    assert!(took < std::time::Duration::from_millis(3000), "{took:?}");
    let v = json(&o);
    assert_eq!(v["via"], "stock-adb");
    assert_eq!(v["agent_installed"], false, "{v}");
    assert!(
        v["fallback_reason"].as_str().unwrap().contains("abandoned"),
        "{v}"
    );
    assert_eq!(part_files(&f), Vec::<String>::new());
    assert!(!agent_present(&f));
}

/// No stock to hand the shot to, and a push that cannot finish inside `--timeout`: the call ends
/// at the timeout (the install stops early enough to clean up inside the budget).
#[test]
fn a_push_cut_by_the_timeout_still_has_time_to_remove_its_part_file() {
    let t = tempdir("cold-reserve");
    let f = cold_fake();
    *f.dev.push_delay_ms.lock().unwrap() = 20_000;
    let out = t.0.join("shot.png");
    let started = std::time::Instant::now();
    let o = adb2_with(
        &t.0,
        Some(f.addr.port()),
        false,
        &[
            "--timeout",
            "3000",
            "--json",
            "screenshot",
            "-o",
            out.to_str().unwrap(),
        ],
    );
    let took = started.elapsed();
    assert_ne!(o.status.code(), Some(0));
    assert!(took < std::time::Duration::from_millis(4500), "{took:?}");
    assert_eq!(part_files(&f), Vec::<String>::new());
    assert!(!out.exists());
}

/// Stock cannot even start (no stock adb): the default route waits for the install inside the
/// budget and takes the shot natively instead of failing.
#[test]
fn without_a_stock_adb_a_cold_default_shot_installs_then_captures_natively() {
    let t = tempdir("cold-nostock");
    let f = cold_fake();
    let out = t.0.join("shot.png");
    let o = adb2_with(
        &t.0,
        Some(f.addr.port()),
        false,
        &["--json", "screenshot", "-o", out.to_str().unwrap()],
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = json(&o);
    assert_eq!(v["via"], "native", "{v}");
    assert_eq!(v["agent_pushed"], true);
    assert!(agent_present(&f));
    let (w, h, _) = decode(&std::fs::read(&out).unwrap());
    assert_eq!((w, h), (2, 2));
    assert_eq!(part_files(&f), Vec::<String>::new());
}

/// The agent file is there (size and owner right) but cannot be executed: that is not "missing".
/// No install loop, an honest reason, and the next call goes straight to stock.
#[test]
fn an_agent_that_cannot_execute_is_reported_and_not_probed_again() {
    let t = tempdir("noexec");
    let f = fake_with_frame();
    prime(&t.0, f.addr.port());
    *f.dev.noexec.lock().unwrap() = true;
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let run = || {
        adb2(
            &t.0,
            Some(f.addr.port()),
            &["--json", "screenshot", "-o", out.to_str().unwrap()],
        )
    };
    let v = json(&run());
    assert_eq!(v["via"], "stock-adb", "{v}");
    assert!(
        v["fallback_reason"]
            .as_str()
            .unwrap()
            .starts_with("agent-exec-failed"),
        "{v}"
    );
    assert_eq!(v["agent_installed"], false);
    let services = shot_device::device_services(&f.dev);
    assert_eq!(services.len(), 1, "{services:?}");
    let v = json(&run());
    assert_eq!(v["via"], "stock-adb");
    assert!(
        v["fallback_reason"]
            .as_str()
            .unwrap()
            .starts_with("agent-exec-failed"),
        "{v}"
    );
    assert_eq!(shot_device::device_services(&f.dev), services);
    assert_eq!(stock_calls(&t.0).len(), 2);
}

/// `agent_installed` means the agent was run once after the push and started.
#[test]
fn an_install_whose_agent_does_not_run_is_not_reported_as_installed() {
    let t = tempdir("noexec-cold");
    let f = cold_fake();
    prime(&t.0, f.addr.port());
    *f.dev.noexec.lock().unwrap() = true;
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let v = json(&adb2(
        &t.0,
        Some(f.addr.port()),
        &["--json", "screenshot", "-o", out.to_str().unwrap()],
    ));
    assert_eq!(v["via"], "stock-adb", "{v}");
    assert_eq!(v["agent_installed"], false, "{v}");
    assert!(
        v["fallback_reason"]
            .as_str()
            .unwrap()
            .contains("agent-exec-failed"),
        "{v}"
    );
}

/// A push slower than stock + grace: call 1 abandons it, call 2 (told by a host-side flag) lets it
/// finish, call 3 is warm. The one place a cold call may outlast stock.
#[test]
fn a_slow_link_is_abandoned_once_then_installed_to_completion_then_warm() {
    let t = tempdir("slow-link");
    let f = cold_fake();
    prime(&t.0, f.addr.port());
    *f.dev.push_delay_ms.lock().unwrap() = 700;
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let run = || {
        // a failed inline install forgets the record, so the next call would go to the helper;
        // these tests are about the inline machinery, so each call starts from a record again
        prime(&t.0, f.addr.port());
        let started = std::time::Instant::now();
        let o = adb2(
            &t.0,
            Some(f.addr.port()),
            &[
                "--timeout",
                "20000",
                "--json",
                "screenshot",
                "-o",
                out.to_str().unwrap(),
            ],
        );
        (json(&o), started.elapsed())
    };
    let (v, _) = run();
    assert!(
        v["fallback_reason"].as_str().unwrap().contains("abandoned"),
        "{v}"
    );
    assert!(!agent_present(&f));
    let (v, took) = run();
    assert_eq!(v["via"], "stock-adb", "{v}");
    assert!(
        v["fallback_reason"]
            .as_str()
            .unwrap()
            .starts_with("agent-installing-slow-link"),
        "{v}"
    );
    assert_eq!(v["agent_installed"], true, "{v}");
    assert!(took >= std::time::Duration::from_millis(600), "{took:?}");
    assert!(agent_present(&f));
    assert_eq!(part_files(&f), Vec::<String>::new());
    let (v, _) = run();
    assert_eq!(v["via"], "native", "{v}");
}

/// Without `-s` the selector is `Any`; the flags belong to the device the server resolved.
#[test]
fn skip_flags_follow_the_resolved_serial_not_the_selector() {
    let t = tempdir("flag-serial");
    let f = fake_with_frame();
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let run = || {
        json(&adb2_sel(
            &t.0,
            Some(f.addr.port()),
            true,
            None,
            &["--json", "screenshot", "-o", out.to_str().unwrap()],
        ))
    };
    *f.dev.serial.lock().unwrap() = "AAA".into();
    prime_as(&t.0, f.addr.port(), "AAA");
    *f.dev.noexec.lock().unwrap() = true;
    let v = run();
    assert!(
        v["fallback_reason"]
            .as_str()
            .unwrap()
            .starts_with("agent-exec-failed"),
        "{v}"
    );
    *f.dev.serial.lock().unwrap() = "BBB".into();
    prime_as(&t.0, f.addr.port(), "BBB");
    *f.dev.noexec.lock().unwrap() = false;
    let v = run();
    assert_eq!(v["via"], "native", "{v}");
}

/// The flag is written on the cold path too: the next call must not probe the device again.
#[test]
fn an_exec_failure_found_by_the_cold_install_is_remembered() {
    let t = tempdir("noexec-cold-flag");
    let f = cold_fake();
    prime(&t.0, f.addr.port());
    *f.dev.noexec.lock().unwrap() = true;
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let run = || {
        // a failed inline install forgets the record, so the next call would go to the helper;
        // these tests are about the inline machinery, so each call starts from a record again
        prime(&t.0, f.addr.port());
        json(&adb2(
            &t.0,
            Some(f.addr.port()),
            &["--json", "screenshot", "-o", out.to_str().unwrap()],
        ))
    };
    run();
    let services = shot_device::device_services(&f.dev);
    let v = run();
    assert_eq!(shot_device::device_services(&f.dev), services, "{v}");
    assert!(
        v["fallback_reason"]
            .as_str()
            .unwrap()
            .starts_with("agent-exec-failed"),
        "{v}"
    );
}

/// `--via native` has no stock to fall back on; a push the timeout cut off still gets its
/// temporary file removed.
#[test]
fn a_via_native_push_cut_by_the_timeout_removes_its_part_file() {
    let t = tempdir("native-cut");
    let f = cold_fake();
    *f.dev.push_delay_ms.lock().unwrap() = 20_000;
    let out = t.0.join("shot.png");
    let started = std::time::Instant::now();
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &[
            "--timeout",
            "1500",
            "--via",
            "native",
            "--json",
            "screenshot",
            "-o",
            out.to_str().unwrap(),
        ],
    );
    assert_ne!(o.status.code(), Some(0));
    assert!(started.elapsed() < std::time::Duration::from_millis(4000));
    assert_eq!(part_files(&f), Vec::<String>::new());
}

fn rm_requests(f: &shot_device::Fake) -> usize {
    shot_device::device_services(&f.dev)
        .iter()
        .filter(|s| s.starts_with("exec:rm "))
        .count()
}

/// No allowance beyond `--timeout`: the install stops early enough, and the cleanup of its part
/// file is cut at the deadline too, even when the device is slow to run it.
#[test]
fn a_slow_push_and_a_slow_cleanup_still_end_at_the_timeout_on_both_routes() {
    for (route, via) in [("default", None), ("native", Some("native"))] {
        for timeout in [400u64, 1500] {
            let t = tempdir(&format!("deadline-{route}-{timeout}"));
            let f = cold_fake();
            *f.dev.push_delay_ms.lock().unwrap() = 20_000;
            *f.dev.rm_delay_ms.lock().unwrap() = 5_000;
            stock_stub(&t.0, &stock_png());
            let out = t.0.join("shot.png");
            let timeout_arg = timeout.to_string();
            let mut args = vec!["--timeout", timeout_arg.as_str()];
            if let Some(v) = via {
                args.extend(["--via", v]);
            }
            args.extend(["--json", "screenshot", "-o", out.to_str().unwrap()]);
            let started = std::time::Instant::now();
            adb2(&t.0, Some(f.addr.port()), &args);
            let took = started.elapsed();
            assert!(
                took < std::time::Duration::from_millis(timeout + 150),
                "{route} {timeout}: {took:?}"
            );
        }
    }
}

/// `--via native` removes part files only when this call started a push.
#[test]
fn via_native_sends_no_cleanup_when_it_never_pushed() {
    let t = tempdir("native-nopush");
    let f = fake_with_frame();
    f.dev.raw.lock().unwrap().clear();
    let out = t.0.join("shot.png");
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &[
            "--via",
            "native",
            "--json",
            "screenshot",
            "-o",
            out.to_str().unwrap(),
        ],
    );
    assert_ne!(o.status.code(), Some(0));
    assert_eq!(
        rm_requests(&f),
        0,
        "{:?}",
        shot_device::device_services(&f.dev)
    );
}

/// A completing install cut off by a `--timeout` that is too short for the push keeps the
/// slow-link flag: the next call, with time enough, still completes it.
#[test]
fn a_timed_out_completing_install_keeps_the_slow_link_flag() {
    let t = tempdir("slow-timeout");
    let f = cold_fake();
    prime(&t.0, f.addr.port());
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let run = |timeout: &str| {
        // a failed inline install forgets the record, so the next call would go to the helper;
        // these tests are about the inline machinery, so each call starts from a record again
        prime(&t.0, f.addr.port());
        json(&adb2(
            &t.0,
            Some(f.addr.port()),
            &[
                "--timeout",
                timeout,
                "--json",
                "screenshot",
                "-o",
                out.to_str().unwrap(),
            ],
        ))
    };
    *f.dev.push_delay_ms.lock().unwrap() = 3000;
    let v = run("20000");
    assert!(
        v["fallback_reason"].as_str().unwrap().contains("abandoned"),
        "{v}"
    );
    let v = run("1500");
    assert!(
        v["fallback_reason"]
            .as_str()
            .unwrap()
            .starts_with("agent-install-timeout"),
        "{v}"
    );
    assert_eq!(v["agent_installed"], false);
    *f.dev.push_delay_ms.lock().unwrap() = 300;
    let v = run("20000");
    assert!(
        v["fallback_reason"]
            .as_str()
            .unwrap()
            .starts_with("agent-installing-slow-link"),
        "{v}"
    );
    assert_eq!(v["agent_installed"], true, "{v}");
}

/// The helper a cold call leaves behind, run in the foreground.
fn run_helper(t: &Path, port: u16, envs: &[(&str, &str)]) -> (Output, std::time::Duration) {
    let started = std::time::Instant::now();
    let o = adb2_env(
        t,
        Some(port),
        false,
        Some("fake"),
        envs,
        &["screenshot", "--install-agent-background"],
    );
    (o, started.elapsed())
}

fn pushes(f: &shot_device::Fake) -> usize {
    shot_device::device_services(&f.dev)
        .iter()
        .filter(|s| s.contains("head -c "))
        .count()
}

fn warm_probes(f: &shot_device::Fake) -> usize {
    shot_device::device_services(&f.dev)
        .iter()
        .filter(|s| s.contains("agent missing"))
        .count()
}

/// Wait for the detached helper: its verify step shows in the device log, then its per-device
/// lock is free again (it writes its install record before it lets go).
fn wait_helper(t: &Path, f: &shot_device::Fake) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !shot_device::device_services(&f.dev)
        .iter()
        .any(|s| s.ends_with(" encode png-fast </dev/null"))
    {
        assert!(std::time::Instant::now() < end, "the helper never verified");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    for e in std::fs::read_dir(t.join("state")).unwrap().flatten() {
        if e.file_name().to_string_lossy().ends_with(".install") {
            let g = std::fs::File::open(e.path()).unwrap();
            g.lock().unwrap();
        }
    }
}

/// The host-side record of an installed agent for `serial` behind the fake server on `port`, as
/// the helper (and `adb2 agent up`) write it: the next call probes instead of going to stock and
/// leaving the install to a helper. The device is not touched.
fn prime_as(t: &Path, port: u16, serial: &str) {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let key = format!(
        "{addr:?}|{serial}|{}",
        adb2_core::agent::remote_path(shot_device::BIN)
    );
    adb2_core::agent::resident::StateDir::at(t.join("state")).flag(&format!("installed|{key}"));
}

fn prime(t: &Path, port: u16) {
    prime_as(t, port, "fake");
}

#[test]
fn a_cold_call_is_pure_stock_and_a_detached_helper_installs_for_the_next() {
    let t = tempdir("bg");
    let f = cold_fake();
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let run = || {
        json(&adb2(
            &t.0,
            Some(f.addr.port()),
            &["--json", "screenshot", "-o", out.to_str().unwrap()],
        ))
    };
    let v = run();
    assert_eq!(v["via"], "stock-adb", "{v}");
    assert!(
        v["fallback_reason"]
            .as_str()
            .unwrap()
            .starts_with("agent-installing-background"),
        "{v}"
    );
    wait_helper(&t.0, &f);
    assert_eq!(
        warm_probes(&f),
        0,
        "{:?}",
        shot_device::device_services(&f.dev)
    );
    assert_eq!(pushes(&f), 1);
    assert!(agent_present(&f));
    assert_eq!(part_files(&f), Vec::<String>::new());
    let v = run();
    assert_eq!(v["via"], "native", "{v}");
    assert_eq!(stock_calls(&t.0).len(), 1);
}

/// With the opt-out adb2 never installs the agent itself: every call without a record is stock,
/// with no probe, no push and no helper; once the agent is installed some other way (the record
/// `adb2 agent up` and the helper write) the call is native.
#[test]
fn the_opt_out_never_installs_and_an_explicit_install_makes_it_warm() {
    let t = tempdir("bg-off");
    let f = cold_fake();
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let run = || {
        json(&adb2_env(
            &t.0,
            Some(f.addr.port()),
            true,
            Some("fake"),
            &[("ADB2_NO_BACKGROUND", "1")],
            &["--json", "screenshot", "-o", out.to_str().unwrap()],
        ))
    };
    for _ in 0..3 {
        let v = run();
        assert_eq!(v["via"], "stock-adb", "{v}");
        assert!(
            v["fallback_reason"]
                .as_str()
                .unwrap()
                .starts_with("agent-not-installed"),
            "{v}"
        );
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(shot_device::device_services(&f.dev).len(), 0);
    // an explicit install (here: the helper's entry point, which writes the same record)
    run_helper(&t.0, f.addr.port(), &[]);
    assert!(agent_present(&f));
    assert_eq!(run()["via"], "native");
    // a wiped device: stock, no reinstall, and the record is forgotten
    f.dev.fs.lock().unwrap().clear();
    let pushed = pushes(&f);
    let v = run();
    assert_eq!(v["via"], "stock-adb", "{v}");
    assert!(
        v["fallback_reason"]
            .as_str()
            .unwrap()
            .starts_with("agent-not-installed"),
        "{v}"
    );
    assert_eq!(pushes(&f), pushed);
    assert!(!agent_present(&f));
}

#[test]
fn two_helpers_for_one_device_make_one_push() {
    let t = tempdir("bg-single");
    let f = cold_fake();
    *f.dev.push_delay_ms.lock().unwrap() = 600;
    let port = f.addr.port();
    let (a, b) = std::thread::scope(|s| {
        let a = s.spawn(|| run_helper(&t.0, port, &[]));
        let b = s.spawn(|| run_helper(&t.0, port, &[]));
        (a.join().unwrap(), b.join().unwrap())
    });
    assert!(a.0.status.success() && b.0.status.success());
    assert_eq!(pushes(&f), 1);
    assert!(agent_present(&f));
}

#[test]
fn the_helper_holds_its_hard_deadline_and_removes_its_part_file() {
    let t = tempdir("bg-deadline");
    let f = cold_fake();
    *f.dev.push_delay_ms.lock().unwrap() = 20_000;
    let (o, took) = run_helper(&t.0, f.addr.port(), &[("ADB2_BG_DEADLINE_MS", "1500")]);
    assert!(took < std::time::Duration::from_millis(1700), "{took:?}");
    assert!(o.stdout.is_empty() && o.stderr.is_empty());
    assert_eq!(part_files(&f), Vec::<String>::new());
    assert!(!agent_present(&f));
}

#[test]
fn the_helper_leaves_nothing_behind_when_the_device_vanishes_mid_push() {
    let t = tempdir("bg-vanish");
    let f = cold_fake();
    *f.dev.drop_push.lock().unwrap() = true;
    let (o, _) = run_helper(&t.0, f.addr.port(), &[]);
    assert!(o.stdout.is_empty() && o.stderr.is_empty());
    assert_eq!(part_files(&f), Vec::<String>::new());
    assert!(!agent_present(&f));
    // the server itself gone: quiet and fast
    let (o, took) = run_helper(&t.0, 1, &[]);
    assert!(o.stdout.is_empty() && o.stderr.is_empty());
    assert!(took < std::time::Duration::from_secs(3), "{took:?}");
}

#[test]
fn a_record_that_the_device_no_longer_matches_is_cleared_and_the_call_installs_inline() {
    let t = tempdir("bg-wiped");
    let f = cold_fake();
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    let run = || {
        json(&adb2(
            &t.0,
            Some(f.addr.port()),
            &["--json", "screenshot", "-o", out.to_str().unwrap()],
        ))
    };
    run();
    wait_helper(&t.0, &f);
    assert_eq!(run()["via"], "native");
    f.dev.fs.lock().unwrap().clear();
    let v = run();
    assert_eq!(v["via"], "stock-adb", "{v}");
    assert!(
        v["fallback_reason"]
            .as_str()
            .unwrap()
            .starts_with("agent-installing:"),
        "{v}"
    );
    assert_eq!(v["agent_installed"], true, "{v}");
    assert_eq!(run()["via"], "native");
}

/// No state dir to write a record to: the background path could never prove an install, so the
/// call probes and installs inline, and says so.
#[test]
fn without_a_writable_state_dir_the_call_probes_and_installs_inline() {
    let t = tempdir("no-state");
    let f = cold_fake();
    stock_stub(&t.0, &stock_png());
    std::fs::write(t.0.join("a-file"), b"").unwrap();
    let state = t.0.join("a-file").join("state");
    let out = t.0.join("shot.png");
    let v = json(&adb2_env(
        &t.0,
        Some(f.addr.port()),
        true,
        Some("fake"),
        &[("ADB2_STATE_DIR", state.to_str().unwrap())],
        &["--json", "screenshot", "-o", out.to_str().unwrap()],
    ));
    assert_eq!(v["via"], "stock-adb", "{v}");
    let why = v["fallback_reason"].as_str().unwrap();
    assert!(
        why.starts_with("agent-installing-complete") && why.contains("state"),
        "{v}"
    );
    assert_eq!(v["agent_installed"], true, "{v}");
    assert!(warm_probes(&f) >= 1);
}

/// The helper's lock is its own: starting the resident agent for the same device is never
/// blocked by a screenshot install that is mid-push.
#[test]
fn a_running_helper_does_not_hold_the_resident_agents_start_lock() {
    let t = tempdir("bg-lock");
    let f = cold_fake();
    *f.dev.push_delay_ms.lock().unwrap() = 1500;
    stock_stub(&t.0, &stock_png());
    let out = t.0.join("shot.png");
    adb2(
        &t.0,
        Some(f.addr.port()),
        &["--json", "screenshot", "-o", out.to_str().unwrap()],
    );
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while pushes(&f) == 0 {
        assert!(std::time::Instant::now() < end, "the helper never pushed");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let state = adb2_core::agent::resident::StateDir::at(t.0.join("state"));
    assert!(state.try_start_guard("fake").is_some());
    wait_helper(&t.0, &f);
}

/// A warm `--via native` shot owns the whole `--timeout`; the install reserve only applies once an
/// install has started.
#[test]
fn a_warm_native_shot_keeps_the_full_timeout() {
    let t = tempdir("native-warm-budget");
    let f = fake_with_frame();
    // 150 ms past the capture deadline a reserve would leave (timeout 2000 - 300) and 150 ms inside
    // the run's: red if the capture uses the install reserve. The exact bounds are pinned by the
    // `deadlines` unit test; the margin here is as wide as the 300 ms reserve allows.
    *f.dev.capture_delay_ms.lock().unwrap() = 1850;
    let out = t.0.join("shot.png");
    let o = adb2(
        &t.0,
        Some(f.addr.port()),
        &[
            "--timeout",
            "2000",
            "--via",
            "native",
            "--json",
            "screenshot",
            "-o",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    assert_eq!(json(&o)["via"], "native");
}

/// A helper that failed before any push (no agent for this ABI) has nothing to remove.
#[test]
fn the_helper_sends_no_cleanup_when_no_push_started() {
    let t = tempdir("bg-nopush");
    let f = cold_fake();
    *f.dev.abi.lock().unwrap() = Some("armeabi-v7a".into());
    let (o, _) = run_helper(&t.0, f.addr.port(), &[]);
    assert!(o.stdout.is_empty() && o.stderr.is_empty());
    assert_eq!(
        rm_requests(&f),
        0,
        "{:?}",
        shot_device::device_services(&f.dev)
    );
}

/// No state dir means no slow-link memory: a probe miss completes the install after stock's shot
/// (one slow call), and the next call is native with no second push.
#[test]
fn without_a_state_dir_a_slow_push_is_completed_once() {
    let t = tempdir("no-state-slow");
    let f = cold_fake();
    *f.dev.push_delay_ms.lock().unwrap() = 700;
    stock_stub(&t.0, &stock_png());
    std::fs::write(t.0.join("a-file"), b"").unwrap();
    let state = t.0.join("a-file").join("state");
    let out = t.0.join("shot.png");
    let run = || {
        let started = std::time::Instant::now();
        let v = json(&adb2_env(
            &t.0,
            Some(f.addr.port()),
            true,
            Some("fake"),
            &[("ADB2_STATE_DIR", state.to_str().unwrap())],
            &["--json", "screenshot", "-o", out.to_str().unwrap()],
        ));
        (v, started.elapsed())
    };
    let (v, took) = run();
    assert!(
        v["fallback_reason"]
            .as_str()
            .unwrap()
            .starts_with("agent-installing-complete"),
        "{v}"
    );
    assert_eq!(v["agent_installed"], true, "{v}");
    assert!(took >= std::time::Duration::from_millis(600), "{took:?}");
    let (v, _) = run();
    assert_eq!(v["via"], "native", "{v}");
    assert_eq!(pushes(&f), 1);
}

/// Nothing to remove when the install never reached a push: the inline path sends no `rm`, whether
/// the install failed early or was still asking for the ABI when it was abandoned.
#[test]
fn the_inline_install_sends_no_cleanup_before_a_push_starts() {
    for abandoned in [false, true] {
        let t = tempdir(&format!("inline-nopush-{abandoned}"));
        let f = cold_fake();
        prime(&t.0, f.addr.port());
        stock_stub(&t.0, &stock_png());
        if abandoned {
            *f.dev.getprop_delay_ms.lock().unwrap() = 1500;
        } else {
            *f.dev.abi.lock().unwrap() = Some("armeabi-v7a".into());
        }
        let out = t.0.join("shot.png");
        adb2(
            &t.0,
            Some(f.addr.port()),
            &["--json", "screenshot", "-o", out.to_str().unwrap()],
        );
        assert_eq!(
            rm_requests(&f),
            0,
            "abandoned={abandoned}: {:?}",
            shot_device::device_services(&f.dev)
        );
    }
}

/// Global options go before the subcommand; after it they would be handed to `screencap`.
#[test]
fn a_global_option_after_screenshot_is_a_usage_error_with_a_hint() {
    let t = tempdir("late-global");
    let f = fake_with_frame();
    stock_stub(&t.0, &stock_png());
    for late in [&["--json"][..], &["--via", "stock"], &["--timeout=5"]] {
        let mut args = vec!["screenshot"];
        args.extend(late);
        let o = adb2(&t.0, Some(f.addr.port()), &args);
        assert_eq!(o.status.code(), Some(2), "{late:?}");
        assert!(
            String::from_utf8_lossy(&o.stderr).contains("before `screenshot`"),
            "{}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
    assert!(stock_calls(&t.0).is_empty());
}

/// As for `ui dump`: half a PNG when the limit ends the wait is a timeout and leaves no file, a
/// whole one that is only held open is delivered (#69).
#[test]
#[cfg(unix)]
fn a_png_cut_by_the_time_limit_is_a_timeout_and_a_held_whole_one_is_delivered() {
    let png = stock_png();
    let half = png.len() / 2;
    for (what, script) in [
        (
            "half",
            format!(
                "head -c {half} \"$a\"; (sleep 2; tail -c +{} \"$a\") & exit 0",
                half + 1
            ),
        ),
        ("whole", "sleep 4 & cat \"$a\"".to_owned()),
    ] {
        let t = tempdir(what);
        stock_stub(&t.0, &png);
        let a = t.0.join("answer");
        std::fs::write(
            t.0.join("adb"),
            format!(
                "#!/bin/sh\nPATH=/usr/bin:/bin\na='{}'\n{script}\n",
                a.display()
            ),
        )
        .unwrap();
        let out = t.0.join("shot.png");
        let start = std::time::Instant::now();
        let o = adb2(
            &t.0,
            None,
            &[
                "--json",
                "--timeout",
                "1000",
                "--via",
                "stock",
                "screenshot",
                "-o",
                out.to_str().unwrap(),
            ],
        );
        assert!(
            start.elapsed() < std::time::Duration::from_secs(3),
            "{what}"
        );
        let v = json(&o);
        if what == "half" {
            assert_eq!(
                (o.status.code(), &v["error"]["kind"]),
                (Some(30), &Value::from("timeout")),
                "{v}"
            );
            assert!(!out.exists());
        } else {
            assert_eq!(o.status.code(), Some(0), "{v}");
            assert_eq!(std::fs::read(&out).unwrap(), png);
        }
    }
}
