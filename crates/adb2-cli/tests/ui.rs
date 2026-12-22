//! `adb2 ui dump` / `ui release` through the binary, without a device: the stock route against a
//! stand-in `adb` that answers the recipe from bytes captured on an Android 17 emulator
//! (`adb2-core/tests/fixtures/ui/stock-dump`), and the argument rules. The helper route's routing
//! (busy, the helper's own `other`) runs against a fake adbd here; its wire is covered in
//! `adb2-core/tests/ui_helper.rs`, and on a real device by `bench/probes/ui-helper/slice1.py`.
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
    let d = std::env::temp_dir().join(format!("adb2-ui-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

fn fx(name: &str, file: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../adb2-core/tests/fixtures/ui/stock-dump/{name}/{file}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// What the device prints for the recipe script (`adb2_core::helper::script` framing).
fn recipe_output(dump_out: &[u8], dump_rc: i32, xml: &[u8], xml_rc: i32) -> Vec<u8> {
    let mut o = Vec::new();
    o.extend(format!("{SENTINEL} B dump\n").bytes());
    o.extend(dump_out);
    o.extend(format!("\n{SENTINEL} E dump {dump_rc}\n{SENTINEL} B xml\n").bytes());
    o.extend(xml);
    o.extend(format!("\n{SENTINEL} E xml {xml_rc}\n").bytes());
    o
}

/// A stock `adb` that logs argv and prints `answer` for the recipe.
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

/// Like [`stock_stub`], but stock fails as the real one does while someone else holds the
/// UiAutomation slot (the file `slot` in `dir`): `uiautomator dump` is killed (137) and writes no file.
fn slot_aware_stock_stub(dir: &Path, answer: &[u8]) {
    stock_stub(dir, answer);
    std::fs::write(dir.join("held"), recipe_output(b"", 137, b"", 1)).unwrap();
    let body = format!(
        "#!/bin/sh\nPATH=/usr/bin:/bin\nIFS='|'; echo \"$*\" >> '{log}'\nunset IFS\nif [ -e '{slot}' ]; then cat '{held}'; else cat '{ans}'; fi\n",
        log = dir.join("calls.log").display(),
        slot = dir.join("slot").display(),
        held = dir.join("held").display(),
        ans = dir.join("answer").display()
    );
    std::fs::write(dir.join("adb"), body).unwrap();
}

fn adb2(args: &[&str], stock_dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(args)
        .path_stock()
        .env("PATH", stock_dir)
        .env("ADB2_TEST_SENTINEL", SENTINEL)
        // no helper route: nothing here talks to a device
        .env("ADB2_RESIDENT", "off")
        .env("ADB2_STATE_DIR", stock_dir.join("state"))
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn envelope_of(o: &Output) -> Value {
    envelope::assert_no_duplicate_keys(&o.stdout, "ui envelope");
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| {
        panic!(
            "not one JSON object: {e}: {}",
            String::from_utf8_lossy(&o.stdout)
        )
    })
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn ui_dump_via_stock_prints_exactly_the_files_bytes() {
    let t = tempdir("a");
    let xml = fx("shell-file", "file.xml");
    stock_stub(&t, &recipe_output(&fx("shell-file", "stdout"), 0, &xml, 0));
    let o = adb2(&["-s", "emu-1", "--via", "stock", "ui", "dump"], &t);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(
        o.stdout, xml,
        "plain output is the dump's bytes and nothing else"
    );
    assert!(o.stderr.is_empty());
    // one stock call, the globals kept, `-n`, and the recipe as one argument
    let log = std::fs::read_to_string(t.join("calls.log")).unwrap();
    let args: Vec<&str> = log.trim_end().split('|').collect();
    assert_eq!(&args[..4], ["-s", "emu-1", "shell", "-n"]);
    assert!(args[4].contains("uiautomator dump /data/local/tmp/adb2-ui-$$.xml"));
    // the recipe is a multi-line script in one argument: one call is one line that starts with the globals
    assert_eq!(
        log.lines()
            .filter(|l| l.starts_with("-s|emu-1|shell|"))
            .count(),
        1
    );
}

#[test]
fn ui_dump_json_envelope_carries_the_xml_and_the_route() {
    let t = tempdir("b");
    let xml = fx("shell-file", "file.xml");
    stock_stub(&t, &recipe_output(&fx("shell-file", "stdout"), 0, &xml, 0));
    let o = adb2(
        &["-s", "emu-1", "--via", "stock", "--json", "ui", "dump"],
        &t,
    );
    let v = envelope_of(&o);
    assert_eq!(v["op"], "ui dump");
    assert_eq!(v["ok"], true);
    assert_eq!(v["via"], "stock-adb");
    assert_eq!(v["fallback_reason"], "--via stock");
    assert_eq!(v["serial"], "emu-1");
    assert_eq!(v["idle_ms"], 1000);
    assert_eq!(v["bytes"], xml.len());
    assert_eq!(v["xml"].as_str().unwrap().as_bytes(), xml.as_slice());
    assert_eq!(v["status"], 0);
}

#[test]
fn stocks_idle_error_is_a_typed_failure_and_never_a_stale_tree() {
    let t = tempdir("c");
    // captured from stock: rc 0 and the error on stderr; the recipe merges it into its section,
    // and its own `cat` of the removed file fails
    stock_stub(&t, &recipe_output(&fx("idle-error", "stderr"), 0, b"", 1));
    let o = adb2(
        &["-s", "emu-1", "--via", "stock", "--json", "ui", "dump"],
        &t,
    );
    assert_eq!(o.status.code(), Some(20));
    let v = envelope_of(&o);
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["kind"], "ui_not_idle");
    assert!(v.get("xml").is_none());
    // plain mode: nothing on stdout, one stderr line, a failing status
    let o = adb2(&["-s", "emu-1", "--via", "stock", "ui", "dump"], &t);
    assert!(o.stdout.is_empty());
    assert_eq!(o.status.code(), Some(1));
    assert!(
        stderr(&o).contains("could not get idle state"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn a_killed_uiautomator_is_reported_as_the_slot_being_held() {
    let t = tempdir("d");
    stock_stub(&t, &recipe_output(b"", 137, b"", 1));
    let o = adb2(
        &["-s", "emu-1", "--via", "stock", "--json", "ui", "dump"],
        &t,
    );
    assert_eq!(o.status.code(), Some(20));
    assert_eq!(envelope_of(&o)["error"]["kind"], "ui_slot_busy");
}

#[test]
fn auto_without_a_usable_helper_runs_the_recipe_and_says_why() {
    let t = tempdir("e");
    let xml = fx("shell-file", "file.xml");
    stock_stub(&t, &recipe_output(&fx("shell-file", "stdout"), 0, &xml, 0));
    // ADB2_RESIDENT=off is the helper being unavailable
    let o = adb2(&["-s", "emu-1", "--json", "ui", "dump"], &t);
    let v = envelope_of(&o);
    assert_eq!(v["ok"], true);
    assert_eq!(v["via"], "stock-adb");
    assert_eq!(
        v["fallback_reason"],
        "ADB2_RESIDENT=off; ran the stock recipe"
    );
    assert_eq!(v["xml"].as_str().unwrap().as_bytes(), xml.as_slice());
}

#[test]
fn a_non_default_idle_is_never_silently_given_to_stock() {
    let t = tempdir("f");
    stock_stub(&t, b"unused");
    // auto: the helper is unavailable and stock cannot wait for 0 ms: an error, not a changed meaning
    let o = adb2(&["-s", "emu-1", "--json", "ui", "dump", "--idle", "0"], &t);
    assert_eq!(o.status.code(), Some(14));
    let v = envelope_of(&o);
    assert_eq!(v["error"]["kind"], "ui_unavailable");
    assert!(v["error"]["message"].as_str().unwrap().contains("--idle 0"));
    // --via stock refuses it up front
    let o = adb2(
        &["-s", "emu-1", "--via", "stock", "ui", "dump", "--idle", "0"],
        &t,
    );
    assert_eq!(o.status.code(), Some(2));
    assert!(
        stderr(&o).contains("cannot honour --idle 0"),
        "{}",
        stderr(&o)
    );
    assert!(!t.join("calls.log").exists(), "stock never ran");
}

#[test]
fn via_agent_does_not_fall_back_to_stock() {
    let t = tempdir("g");
    stock_stub(&t, b"unused");
    let o = adb2(
        &["-s", "emu-1", "--via", "agent", "--json", "ui", "dump"],
        &t,
    );
    assert_eq!(o.status.code(), Some(14));
    assert_eq!(envelope_of(&o)["error"]["kind"], "ui_unavailable");
    assert!(!t.join("calls.log").exists(), "stock never ran");
}

#[test]
fn argument_errors_are_usage_and_run_nothing() {
    let t = tempdir("h");
    stock_stub(&t, b"unused");
    for args in [
        &["ui"][..],
        &["ui", "nope"],
        &["ui", "dump", "--idle"],
        &["ui", "dump", "--idle", "x"],
        &["ui", "dump", "--ttl", "0"],
        &["ui", "dump", "extra"],
        &["ui", "release", "--idle", "5"],
        &["--via", "native", "ui", "dump"],
    ] {
        let o = adb2(args, &t);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
        assert!(stderr(&o).starts_with("adb2: "), "{args:?}: {}", stderr(&o));
    }
    assert!(!t.join("calls.log").exists(), "nothing reached stock");
}

#[test]
fn release_with_no_state_means_no_helper_and_succeeds_quietly() {
    let t = tempdir("i");
    stock_stub(&t, b"unused");
    // no secret has ever been made in this state dir, so no helper of ours can exist
    let o = adb2(&["-s", "emu-1", "ui", "release"], &t);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(o.stdout.is_empty());
    let o = adb2(&["-s", "emu-1", "--json", "ui", "release"], &t);
    let v = envelope_of(&o);
    assert_eq!(
        (v["ok"].clone(), v["released"].clone()),
        (true.into(), false.into())
    );
}

/// An adb server that answers every request with `FAIL<msg>`: the transport selection failing.
fn failing_server(msg: &'static str) -> u16 {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { return };
            std::thread::spawn(move || {
                let mut len = [0u8; 4];
                if s.read_exact(&mut len).is_err() {
                    return;
                }
                let n = usize::from_str_radix(std::str::from_utf8(&len).unwrap(), 16).unwrap();
                let mut body = vec![0u8; n];
                let _ = s.read_exact(&mut body);
                let _ = s.write_all(format!("FAIL{:04x}{msg}", msg.len()).as_bytes());
            });
        }
    });
    port
}

fn adb2_on(port: u16, args: &[&str], dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(["-P", &port.to_string()])
        .args(args)
        .path_stock()
        .env("PATH", dir)
        .env("ADB2_TEST_SENTINEL", SENTINEL)
        .env("ADB2_STATE_DIR", dir.join("state"))
        .env_remove("ADB2_RESIDENT")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn a_missing_device_is_status_10_on_every_helper_route_in_json_mode() {
    let t = tempdir("j");
    stock_stub(&t, b"unused");
    let port = failing_server("device 'emu-1' not found");
    // the first dump also makes the host secret, so the later release has a helper to look for
    for args in [
        &["-s", "emu-1", "--json", "--via", "agent", "ui", "dump"][..],
        &["-s", "emu-1", "--json", "ui", "dump", "--idle", "0"],
        &["-s", "emu-1", "--json", "ui", "release"],
    ] {
        let o = adb2_on(port, args, &t);
        assert_eq!(
            o.status.code(),
            Some(10),
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stdout)
        );
        let v = envelope_of(&o);
        assert_eq!(v["error"]["kind"], "device_not_found", "{args:?}");
        assert_eq!(v["status"], 10);
    }
}

fn with_ttl_env(t: &Path, value: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(args)
        .path_stock()
        .env("PATH", t)
        .env("ADB2_TEST_SENTINEL", SENTINEL)
        .env("ADB2_RESIDENT", "off")
        .env("ADB2_STATE_DIR", t.join("state"))
        .env("ADB2_UI_TTL_SECS", value)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn the_ttl_variable_is_range_checked_like_the_flag_on_the_helper_routes() {
    let t = tempdir("k");
    stock_stub(&t, b"unused");
    for bad in ["0", "86401", "99999999999999", "x", " 5"] {
        let o = with_ttl_env(&t, bad, &["-s", "emu-1", "--json", "ui", "dump"]);
        assert_eq!(o.status.code(), Some(2), "{bad:?}: {}", stderr(&o));
        let v = envelope_of(&o);
        assert_eq!(v["op"], "ui dump", "the usage envelope names the command");
        assert!(
            v["error"]["message"]
                .as_str()
                .unwrap()
                .contains("ADB2_UI_TTL_SECS")
        );
    }
    assert!(!t.join("calls.log").exists());
}

#[test]
fn the_ttl_variable_is_not_looked_at_where_no_helper_is_used() {
    let t = tempdir("l");
    let xml = fx("shell-file", "file.xml");
    stock_stub(&t, &recipe_output(&fx("shell-file", "stdout"), 0, &xml, 0));
    // --via stock never uses a TTL; an empty value is unset on every route
    let o = with_ttl_env(&t, "0", &["-s", "emu-1", "--via", "stock", "ui", "dump"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let o = with_ttl_env(&t, "", &["-s", "emu-1", "ui", "dump"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(o.stdout, xml);
}

/// What the fake device's UI helper does once the `localabstract:` open is accepted.
#[derive(Clone, Copy)]
enum Helper {
    /// at its connection limit: the busy marker in place of the greeting, then close
    Busy,
    /// the same marker, arriving in two reads ("A2", then "BY")
    BusySplit,
    /// a release that lost the race to another one: the helper is exiting, so it closes the
    /// connections it had already accepted without answering, and its socket name is gone after
    Exiting,
    /// answers every request OK and records its op byte, but drops a connection right after it
    /// answered a dump (the transport or the helper went away under a cached session)
    DropAfterDump,
    /// greets, answers dumps, and closes every release unanswered: a live helper that never releases
    DropEveryRelease,
    /// records every op byte; the first release is closed unanswered, later requests are answered
    DropFirstRelease,
    /// `Other` with the slot left held: the helper the fix is about (the mutation of `Other`)
    OtherKeepsSlot,
    /// ours and current (the embedded jar), and every dump fails with the helper's own `other`.
    /// Models the helper holding UiAutomation (the file `slot` beside the stock stub) from the
    /// dump on and giving it back before it answers `other`, as `UiHelper.handleUi` does.
    Other,
    /// ours and current: every dump answers OK, and its request payload is recorded
    Ok,
    /// ours and current: every request answers OK, and its op byte is recorded
    RecordOps,
    /// ours and current: a dump answers OK with its TTL and no document (the dumper wrote nothing)
    EmptyDump,
    /// an older adb2's helper (another jar): every request answers OK, op byte recorded
    OtherJar,
    /// review r2: OK with a dump file cut between two tags
    CutDump,
    /// `CutDump`, holding the slot as the real helper does after any OK dump reply
    CutDumpHoldsSlot,
}

type Payloads = std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>;

/// An adb server whose device runs a UI helper in `mode`. The helper reads the host secret from
/// `state` when a client arrives (the first `adb2` run creates it).
fn helper_server(mode: Helper, state: PathBuf) -> u16 {
    helper_server_logged(mode, state).0
}

fn helper_server_logged(mode: Helper, state: PathBuf) -> (u16, Payloads) {
    let slot = state.parent().unwrap().join("slot");
    let gone = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let releases = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    use adb2_proto::agent::{STATUS_ERR, STATUS_OK};
    use adb2_proto::auth::{Server as AuthServer, ServerHello};
    use sha2::Digest;
    use std::io::{Read, Write};
    fn req(s: &mut std::net::TcpStream) -> Option<String> {
        let mut len = [0u8; 4];
        s.read_exact(&mut len).ok()?;
        let n = usize::from_str_radix(std::str::from_utf8(&len).ok()?, 16).ok()?;
        let mut b = vec![0u8; n];
        s.read_exact(&mut b).ok()?;
        String::from_utf8(b).ok()
    }
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let payloads = Payloads::default();
    let log = payloads.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { return };
            let state = state.clone();
            let log = log.clone();
            let slot = slot.clone();
            let gone = gone.clone();
            let releases = releases.clone();
            std::thread::spawn(move || {
                if !req(&mut s).is_some_and(|r| r.starts_with("host:tport:")) {
                    return;
                }
                s.write_all(b"OKAY\x01\0\0\0\0\0\0\0").unwrap();
                if !req(&mut s).is_some_and(|r| r.starts_with("localabstract:adb2-ui-")) {
                    return;
                }
                if gone.load(std::sync::atomic::Ordering::SeqCst) {
                    // adbd: "closed" when nothing listens on the name
                    s.write_all(b"FAIL0006closed").unwrap();
                    return;
                }
                s.write_all(b"OKAY").unwrap();
                if matches!(mode, Helper::Busy) {
                    s.write_all(adb2_proto::ui::BUSY).unwrap();
                    return;
                }
                if matches!(mode, Helper::BusySplit) {
                    s.write_all(&adb2_proto::ui::BUSY[..2]).unwrap();
                    s.flush().unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    s.write_all(&adb2_proto::ui::BUSY[2..]).unwrap();
                    return;
                }
                let secret: [u8; 32] = std::fs::read(state.join("secret"))
                    .unwrap()
                    .try_into()
                    .unwrap();
                let jar = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/adb2-ui.jar"))
                    .unwrap();
                let hello = ServerHello {
                    version: 1,
                    sha256: if matches!(mode, Helper::OtherJar) {
                        [0xdd; 32]
                    } else {
                        sha2::Sha256::digest(&jar).into()
                    },
                    boot_id: "boot-A".into(),
                    abi: "ui-helper/1".into(),
                };
                let mut srv = AuthServer::new(secret, [7u8; 16], &hello);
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
                    if matches!(mode, Helper::Exiting) && reqs.iter().any(|f| f.kind == 0x21) {
                        gone.store(true, std::sync::atomic::Ordering::SeqCst);
                        return;
                    }
                    for f in reqs {
                        let mut out = Vec::new();
                        if matches!(
                            mode,
                            Helper::DropAfterDump
                                | Helper::DropFirstRelease
                                | Helper::DropEveryRelease
                                | Helper::RecordOps
                                | Helper::OtherJar
                        ) {
                            log.lock().unwrap().push(vec![f.kind]);
                            if matches!(mode, Helper::DropEveryRelease) && f.kind == 0x21 {
                                return;
                            }
                            if matches!(mode, Helper::DropFirstRelease)
                                && f.kind == 0x21
                                && releases.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0
                            {
                                return;
                            }
                            chan.seal(STATUS_OK, f.id, &ok_dump(), &mut out).unwrap();
                            s.write_all(&out).unwrap();
                            if matches!(mode, Helper::DropAfterDump) && f.kind == 0x20 {
                                return;
                            }
                            continue;
                        }
                        if matches!(mode, Helper::Other | Helper::OtherKeepsSlot) {
                            // held from the dump on; the fixed helper gives it back before it answers
                            std::fs::write(&slot, b"held").unwrap();
                            if matches!(mode, Helper::Other) {
                                std::fs::remove_file(&slot).unwrap();
                            }
                        }
                        if matches!(mode, Helper::Ok) {
                            log.lock().unwrap().push(f.payload.clone());
                            chan.seal(STATUS_OK, f.id, &ok_dump(), &mut out).unwrap();
                        } else if matches!(mode, Helper::CutDump | Helper::CutDumpHoldsSlot) {
                            if matches!(mode, Helper::CutDumpHoldsSlot) {
                                std::fs::write(&slot, b"held").unwrap();
                            }
                            let mut v = 120_000u32.to_le_bytes().to_vec();
                            let xml = fx("shell-file", "file.xml");
                            let cut_at =
                                2048 + xml[2048..].iter().position(|&b| b == b'>').unwrap() + 1;
                            v.extend_from_slice(&xml[..cut_at]);
                            chan.seal(STATUS_OK, f.id, &v, &mut out).unwrap();
                        } else if matches!(mode, Helper::EmptyDump) {
                            chan.seal(STATUS_OK, f.id, &120_000u32.to_le_bytes(), &mut out)
                                .unwrap();
                        } else {
                            chan.seal(
                                STATUS_ERR,
                                f.id,
                                b"other\njava.lang.IllegalStateException: the dumper wrote no file",
                                &mut out,
                            )
                            .unwrap();
                        }
                        s.write_all(&out).unwrap();
                    }
                }
            });
        }
    });
    (port, payloads)
}

/// A dump reply: u32le slot_ttl_ms (120 s), then the XML.
fn ok_dump() -> Vec<u8> {
    let mut v = 120_000u32.to_le_bytes().to_vec();
    v.extend_from_slice(b"<hierarchy/>");
    v
}

#[test]
fn a_full_helper_is_busy_on_every_route_and_never_a_squatter() {
    let t = tempdir("m");
    let xml = fx("shell-file", "file.xml");
    stock_stub(&t, &recipe_output(&fx("shell-file", "stdout"), 0, &xml, 0));
    let port = helper_server(Helper::Busy, t.join("state"));
    let o = adb2_on(
        port,
        &["-s", "emu-1", "--json", "--via", "agent", "ui", "dump"],
        &t,
    );
    assert_eq!(o.status.code(), Some(20), "{}", stderr(&o));
    let v = envelope_of(&o);
    assert_eq!(v["error"]["kind"], "ui_busy");
    assert!(!v["error"]["message"].as_str().unwrap().contains("squatted"));
    // auto: nothing was sent to the helper, so the recipe runs and says why
    let o = adb2_on(port, &["-s", "emu-1", "--json", "ui", "dump"], &t);
    let v = envelope_of(&o);
    assert_eq!(
        (v["ok"].clone(), v["via"].clone()),
        (true.into(), "stock-adb".into())
    );
    let why = v["fallback_reason"].as_str().unwrap();
    assert!(why.contains("too many open connections"), "{why}");
    assert_eq!(v["xml"].as_str().unwrap().as_bytes(), xml.as_slice());
    // a release that could not reach the helper did not happen: never `released:false`
    let o = adb2_on(port, &["-s", "emu-1", "--json", "ui", "release"], &t);
    assert_eq!(
        o.status.code(),
        Some(20),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = envelope_of(&o);
    assert_eq!(v["error"]["kind"], "ui_busy");
    assert!(v.get("released").is_none_or(|r| r != false), "{v}");
}

#[test]
fn a_helpers_own_failure_sends_auto_to_the_recipe() {
    let t = tempdir("n");
    let xml = fx("shell-file", "file.xml");
    slot_aware_stock_stub(&t, &recipe_output(&fx("shell-file", "stdout"), 0, &xml, 0));
    let port = helper_server(Helper::Other, t.join("state"));
    let o = adb2_on(port, &["-s", "emu-1", "--json", "ui", "dump"], &t);
    let v = envelope_of(&o);
    assert_eq!(
        (v["ok"].clone(), v["via"].clone()),
        (true.into(), "stock-adb".into()),
        "{v}"
    );
    let why = v["fallback_reason"].as_str().unwrap();
    assert!(why.contains("the dumper wrote no file"), "{why}");
    // --via agent has no recipe to fall back to: typed, not busy
    let o = adb2_on(
        port,
        &["-s", "emu-1", "--json", "--via", "agent", "ui", "dump"],
        &t,
    );
    assert_eq!(o.status.code(), Some(14));
    assert_eq!(envelope_of(&o)["error"]["kind"], "ui_unavailable");
}

fn serve_on(port: u16, dir: &Path, lines: &str) -> Vec<Value> {
    use std::io::Write;
    let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(["-P", &port.to_string(), "serve", "--stdio"])
        .path_stock()
        .env("PATH", dir)
        .env("ADB2_TEST_SENTINEL", SENTINEL)
        .env("ADB2_STATE_DIR", dir.join("state"))
        .env_remove("ADB2_RESIDENT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    c.stdin.take().unwrap().write_all(lines.as_bytes()).unwrap();
    let o = c.wait_with_output().unwrap();
    o.stdout
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_slice(l).unwrap())
        .collect()
}

#[test]
fn serve_reads_a_full_helper_as_busy_too() {
    let t = tempdir("o");
    let xml = fx("shell-file", "file.xml");
    stock_stub(&t, &recipe_output(&fx("shell-file", "stdout"), 0, &xml, 0));
    let port = helper_server(Helper::Busy, t.join("state"));
    let r = serve_on(
        port,
        &t,
        concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"ui.dump","params":{"serial":"emu-1","via":"agent"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"ui.dump","params":{"serial":"emu-1"}}"#,
            "\n"
        ),
    );
    assert_eq!(r[0]["error"]["data"]["kind"], "ui_busy", "{r:?}");
    // serve's recipe goes through the adb server, which this fake does not serve beyond the
    // helper: reaching its `host:version` is the proof that auto went to the stock route
    assert_eq!(r[1]["error"]["data"]["kind"], "server_version", "{r:?}");
}

#[test]
fn every_ttl_source_rides_in_the_dump_request_and_none_leaves_it_out() {
    // u32le idle_ms 1000 = e8030000, then u32le ttl_secs (docs/agent-protocol.md, dump payload)
    let t = tempdir("p");
    stock_stub(&t, b"unused");
    let (port, sent) = helper_server_logged(Helper::Ok, t.join("state"));
    let dump = |extra: &[&str], env: Option<&str>| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
        c.hermetic()
            .args([
                "-P",
                &port.to_string(),
                "-s",
                "emu-1",
                "--via",
                "agent",
                "ui",
                "dump",
            ])
            .args(extra)
            .path_stock()
            .env("PATH", &*t)
            .env("ADB2_TEST_SENTINEL", SENTINEL)
            .env("ADB2_STATE_DIR", t.join("state"))
            .env_remove("ADB2_RESIDENT")
            .env_remove("ADB2_UI_TTL_SECS")
            .stdin(Stdio::null());
        if let Some(v) = env {
            c.env("ADB2_UI_TTL_SECS", v);
        }
        let o = c.output().unwrap();
        assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
        assert_eq!(o.stdout, b"<hierarchy/>");
    };
    dump(&["--ttl", "7"], None);
    dump(&[], Some("9"));
    dump(&[], None);
    dump(&["--ttl", "7"], Some("9"));
    let r = serve_on(
        port,
        &t,
        concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"ui.dump","params":{"serial":"emu-1","via":"agent","ttl_secs":5}}"#,
            "\n"
        ),
    );
    assert_eq!(r[0]["result"]["via"], "agent", "{r:?}");
    let hex: Vec<String> = sent
        .lock()
        .unwrap()
        .iter()
        .map(|p| p.iter().map(|b| format!("{b:02x}")).collect())
        .collect();
    assert_eq!(
        hex,
        [
            "e803000007000000", // --ttl 7
            "e803000009000000", // ADB2_UI_TTL_SECS=9
            "e8030000",         // none: the helper keeps its TTL
            "e803000007000000", // the flag beats the variable
            "e803000005000000", // serve ttl_secs
        ]
    );
}

#[test]
fn a_busy_marker_split_across_reads_is_still_busy() {
    let t = tempdir("rv");
    stock_stub(&t, b"unused");
    let port = helper_server(Helper::BusySplit, t.join("state"));
    let o = adb2_on(
        port,
        &["-s", "emu-1", "--json", "--via", "agent", "ui", "dump"],
        &t,
    );
    assert_eq!(envelope_of(&o)["error"]["kind"], "ui_busy");
    let o = adb2_on(port, &["-s", "emu-1", "--json", "ui", "release"], &t);
    assert_eq!(envelope_of(&o)["error"]["kind"], "ui_busy");
}

#[test]
fn a_release_that_lost_the_race_to_another_release_is_released() {
    let t = tempdir("rx");
    stock_stub(&t, b"unused");
    let port = helper_server(Helper::Exiting, t.join("state"));
    // the first run makes the host secret
    let _ = adb2_on(
        port,
        &["-s", "emu-1", "--json", "--via", "agent", "ui", "dump"],
        &t,
    );
    let o = adb2_on(port, &["-s", "emu-1", "--json", "ui", "release"], &t);
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = envelope_of(&o);
    assert_eq!(
        (v["ok"].clone(), v["released"].clone()),
        (true.into(), true.into()),
        "{v}"
    );
}

fn ops_of(p: &Payloads) -> Vec<u8> {
    p.lock().unwrap().iter().map(|v| v[0]).collect()
}

#[test]
fn serve_release_on_a_dropped_cached_session_must_reach_the_helper() {
    let t = tempdir("ry");
    stock_stub(&t, b"unused");
    let (port, log) = helper_server_logged(Helper::DropAfterDump, t.join("state"));
    let r = serve_on(
        port,
        &t,
        concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"ui.dump","params":{"serial":"emu-1","via":"agent"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"ui.release","params":{"serial":"emu-1"}}"#,
            "\n"
        ),
    );
    // the cached connection was dropped after the dump: a close says nothing about the helper that
    // is running now, so the release must be sent again on a fresh connection
    assert_eq!(ops_of(&log), vec![0x20, 0x21], "{r:?}");
    assert_eq!(r[1]["result"]["released"], true, "{r:?}");
}

#[test]
fn a_close_after_the_handshake_leads_to_a_fresh_check_not_to_released() {
    let t = tempdir("rz");
    stock_stub(&t, b"unused");
    let (port, log) = helper_server_logged(Helper::DropFirstRelease, t.join("state"));
    let _ = adb2_on(
        port,
        &["-s", "emu-1", "--json", "--via", "agent", "ui", "dump"],
        &t,
    );
    let o = adb2_on(port, &["-s", "emu-1", "--json", "ui", "release"], &t);
    let v = envelope_of(&o);
    assert_eq!(v["released"], true, "{v}");
    // the first 0x21 was closed unanswered; the helper was still there on the fresh connection
    assert_eq!(
        ops_of(&log).iter().filter(|k| **k == 0x21).count(),
        2,
        "{:?}",
        ops_of(&log)
    );
}

#[test]
fn a_helper_that_answers_other_and_keeps_the_slot_leaves_auto_with_slot_busy() {
    // the mutation of `a_helpers_own_failure_sends_auto_to_the_recipe`: its fake must be able to
    // fail the test, so the held slot has to reach the stock stub
    let t = tempdir("rm");
    let xml = fx("shell-file", "file.xml");
    slot_aware_stock_stub(&t, &recipe_output(&fx("shell-file", "stdout"), 0, &xml, 0));
    let port = helper_server(Helper::OtherKeepsSlot, t.join("state"));
    let o = adb2_on(port, &["-s", "emu-1", "--json", "ui", "dump"], &t);
    let v = envelope_of(&o);
    assert_eq!(v["error"]["kind"], "ui_slot_busy", "{v}");
}

#[test]
fn a_live_helper_that_closes_on_every_release_is_not_released() {
    let t = tempdir("rv1");
    stock_stub(&t, b"unused");
    let (port, log) = helper_server_logged(Helper::DropEveryRelease, t.join("state"));
    let _ = adb2_on(
        port,
        &["-s", "emu-1", "--json", "--via", "agent", "ui", "dump"],
        &t,
    );
    let o = adb2_on(port, &["-s", "emu-1", "--json", "ui", "release"], &t);
    let v = envelope_of(&o);
    // the helper greeted three times and never released: that is an error, never `released:true`
    assert_eq!(o.status.code(), Some(14), "{v}");
    assert_eq!(v["ok"], false, "{v}");
    assert_ne!(v["released"], true, "{v}");
    assert_eq!(ops_of(&log), vec![0x20, 0x21, 0x21, 0x21]);
}

#[test]
fn a_stock_device_error_before_any_section_is_stocks_own_message() {
    let t = tempdir("sd");
    let p = t.join("adb");
    std::fs::write(
        &p,
        "#!/bin/sh\necho \"adb: device 'nosuch' not found\" >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    let o = adb2(&["-s", "nosuch", "--via", "stock", "ui", "dump"], &t);
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    assert!(
        stderr(&o)
            .trim_end()
            .ends_with(": device 'nosuch' not found"),
        "{}",
        stderr(&o)
    );
    assert!(!stderr(&o).contains("start marker"), "{}", stderr(&o));
    let o = adb2(
        &["-s", "nosuch", "--via", "stock", "--json", "ui", "dump"],
        &t,
    );
    assert_eq!(o.status.code(), Some(10));
    let m = envelope_of(&o)["error"]["message"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(m, "device 'nosuch' not found");
}

#[test]
fn the_marker_takes_its_ttl_from_the_helpers_reply_not_from_the_request() {
    let t = tempdir("markerttl");
    stock_stub(&t, b"unused");
    let port = helper_server(Helper::Ok, t.join("state"));
    // the request asks for 600 s, the helper's reply says 120 s (`ok_dump`): the reply wins
    let o = adb2_on(
        port,
        &[
            "-s", "emu-1", "--via", "agent", "ui", "dump", "--ttl", "600",
        ],
        &t,
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let entries: Vec<String> = std::fs::read_dir(t.join("state"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("ui-live."))
        .map(|e| std::fs::read_to_string(e.path()).unwrap())
        .collect();
    assert_eq!(entries.len(), 1, "{entries:?}");
    let f: Vec<&str> = entries[0].trim_end().split(' ').collect();
    assert_eq!(f[1], "s:emu-1");
    assert_eq!(f[3], "120", "{entries:?}");
}

/// An adb server whose device answers the transport switch, stalls the open of the helper's
/// socket for `stall`, and records every other service it is asked for (answering it FAIL).
fn stalled_helper_server(
    stall: std::time::Duration,
) -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{Read, Write};
    fn req(s: &mut std::net::TcpStream) -> Option<String> {
        let mut len = [0u8; 4];
        s.read_exact(&mut len).ok()?;
        let n = usize::from_str_radix(std::str::from_utf8(&len).ok()?, 16).ok()?;
        let mut b = vec![0u8; n];
        s.read_exact(&mut b).ok()?;
        String::from_utf8(b).ok()
    }
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { return };
            let log = log.clone();
            std::thread::spawn(move || {
                let Some(first) = req(&mut s) else { return };
                if first.starts_with("host:tport:") {
                    s.write_all(b"OKAY\x01\0\0\0\0\0\0\0").unwrap();
                } else if !first.starts_with("host:transport:") {
                    log.lock().unwrap().push(first);
                    let _ = s.write_all(b"FAIL0004stop");
                    return;
                } else {
                    s.write_all(b"OKAY").unwrap();
                }
                let Some(next) = req(&mut s) else { return };
                if next.starts_with("localabstract:") {
                    log.lock().unwrap().push(next);
                    std::thread::sleep(stall);
                    return;
                }
                log.lock().unwrap().push(next);
                let _ = s.write_all(b"FAIL0004stop");
            });
        }
    });
    (port, seen)
}

#[test]
fn a_stalled_probe_never_turns_a_call_stock_completes_into_a_timeout() {
    // `--timeout 280`: the probe may take 25% of what is left (70 ms), not all of it; then the
    // command runs on, un-released, and has its own time (it was rc 124 when the probe shared the
    // caller's deadline)
    let t = tempdir("stall");
    let state = t.join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("secret"), [9u8; 32]).unwrap();
    std::fs::set_permissions(state.join("secret"), std::fs::Permissions::from_mode(0o600)).unwrap();
    let (port, seen) = stalled_helper_server(std::time::Duration::from_secs(3));
    let started = std::time::Instant::now();
    let o = adb2_on(
        port,
        &[
            "--timeout",
            "280",
            "-s",
            "emu-1",
            "shell",
            "uiautomator",
            "dump",
        ],
        &t,
    );
    let took = started.elapsed();
    let log = seen.lock().unwrap().clone();
    assert!(log[0].starts_with("localabstract:adb2-ui-"), "{log:?}");
    assert!(
        log.len() > 1,
        "the command never ran after the probe: rc {:?} {log:?} stderr {}",
        o.status.code(),
        stderr(&o)
    );
    assert!(!log.iter().any(|r| r.contains("release")), "{log:?}");
    assert_ne!(o.status.code(), Some(124), "{}", stderr(&o));
    assert!(took < std::time::Duration::from_secs(2), "{took:?}");
}

/// Run `adb2 <args>` (a `shell` command) through `helper` with a secret in place, stdin `/dev/null` (so a served
/// dump is allowed), and return the ops the helper saw.
fn passthrough_ops(mode: Helper, name: &str, args: &[std::ffi::OsString]) -> Vec<u8> {
    let t = tempdir(name);
    let state = t.join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("secret"), [9u8; 32]).unwrap();
    std::fs::set_permissions(state.join("secret"), std::fs::Permissions::from_mode(0o600)).unwrap();
    let (port, log) = helper_server_logged(mode, state);
    stock_stub(&t, b"");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_adb2"));
    cmd.hermetic()
        .args(["-P", &port.to_string()])
        .args(args)
        .path_stock()
        .env("PATH", &*t)
        .env("ADB2_TEST_SENTINEL", SENTINEL)
        .env("ADB2_STATE_DIR", t.join("state"))
        .env_remove("ADB2_RESIDENT")
        .stdin(Stdio::null());
    let _ = cmd.output().unwrap();
    ops_of(&log)
}

fn osargs(a: &[&str]) -> Vec<std::ffi::OsString> {
    a.iter().map(std::ffi::OsString::from).collect()
}

#[test]
fn a_dump_form_is_served_by_a_helper_of_our_jar_through_the_file_op() {
    // the baseline the two mutation tests below depend on: 0x22 is a dump_file
    let ops = passthrough_ops(
        Helper::RecordOps,
        "serve",
        &osargs(&[
            "-s",
            "emu-1",
            "shell",
            "uiautomator",
            "dump",
            "/sdcard/x.xml",
        ]),
    );
    assert_eq!(ops, [0x22]);
}

#[test]
fn a_helper_of_another_jar_is_only_released_never_asked_for_a_dump() {
    // an older adb2's helper may not know the op, or reply in the old format: it is released and
    // stock runs
    let ops = passthrough_ops(
        Helper::OtherJar,
        "oldjar",
        &osargs(&[
            "-s",
            "emu-1",
            "shell",
            "uiautomator",
            "dump",
            "/sdcard/x.xml",
        ]),
    );
    assert_eq!(ops, [0x21]);
}

#[test]
fn a_non_utf8_argument_anywhere_is_never_served_through_its_lossy_spelling() {
    // the serial is not part of the command, but the lossy `-s` would pick another device than
    // the one named: the exact form is not served, the helper is released and stock runs
    use std::os::unix::ffi::OsStringExt;
    let bad = std::ffi::OsString::from_vec(b"emu-\xff".to_vec());
    let args = vec![
        "-s".into(),
        bad,
        "shell".into(),
        "uiautomator".into(),
        "dump".into(),
    ];
    let ops = passthrough_ops(Helper::RecordOps, "nonutf8", &args);
    assert_eq!(ops, [0x21]);
}

#[test]
fn an_empty_dump_body_is_named_and_not_called_a_connection_failure() {
    let t = tempdir("emptybody");
    stock_stub(&t, b"");
    let port = helper_server(Helper::EmptyDump, t.join("state"));
    let o = adb2_on(
        port,
        &["-s", "emu-1", "--json", "--via", "agent", "ui", "dump"],
        &t,
    );
    let v = envelope_of(&o);
    let msg = v["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(!msg.contains("failed twice"), "{v}");
    assert!(msg.contains("not XML"), "{v}");
}

#[test]
fn a_one_raw_byte_escape_still_classifies_the_command_behind_it() {
    // stock takes the lone 0xff as `-e`'s value; read lossily it is three bytes and "rejected",
    // and the command would never be looked at (no probe, no release)
    use std::os::unix::ffi::OsStringExt;
    let args = vec![
        "-s".into(),
        "emu-1".into(),
        "shell".into(),
        "-e".into(),
        std::ffi::OsString::from_vec(vec![0xff]),
        "uiautomator".into(),
        "dump".into(),
        "/sdcard/x.xml".into(),
    ];
    let ops = passthrough_ops(Helper::RecordOps, "rawe", &args);
    assert_eq!(ops, [0x21]);
}

// ---- ui find (#73 slice 3) ----

/// The launcher screen of `stock-dump/shell-file`: "Play Store" is on two nodes ([50,1581][266,1834]
/// and [836,1929][1009,2124]), "Gmail" on one; centres worked out from the bounds by hand.
fn find_on_launcher(args: &[&str]) -> (Output, Tmp) {
    // the directory is the stub's PATH: no ':' or '/' in its name
    let name: String = args
        .iter()
        .flat_map(|a| a.chars())
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let t = tempdir(&format!("find-{name}"));
    let xml = fx("shell-file", "file.xml");
    stock_stub(&t, &recipe_output(&fx("shell-file", "stdout"), 0, &xml, 0));
    let mut a = vec!["-s", "emu-1", "--via", "stock"];
    a.extend_from_slice(args);
    let o = adb2(&a, &t);
    (o, t)
}

#[test]
fn ui_find_prints_one_line_per_match_with_the_tap_point() {
    let (o, t) = find_on_launcher(&["ui", "find", "--text", "Gmail"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    // path, centre, bounds, class, resource-id, text, content-desc: tab separated
    let line = String::from_utf8_lossy(&o.stdout).into_owned();
    let f: Vec<&str> = line.trim_end_matches('\n').split('\t').collect();
    assert_eq!(f.len(), 7, "{line:?}");
    assert_eq!(&f[1..3], ["413 1707", "305,1581,521,1834"], "{line:?}");
    assert_eq!(f[3], "android.widget.TextView");
    assert_eq!((f[5], f[6]), ("Gmail", "Gmail"));
    assert_eq!(line.matches('\n').count(), 1);
    assert!(o.stderr.is_empty());
    // the stock route is the recipe, one call
    let log = std::fs::read_to_string(t.join("calls.log")).unwrap();
    assert_eq!(
        log.lines()
            .filter(|l| l.starts_with("-s|emu-1|shell|"))
            .count(),
        1,
        "{log}"
    );
}

#[test]
fn ui_find_lists_every_match_in_document_order() {
    let (o, _t) = find_on_launcher(&["ui", "find", "--text", "Play Store"]);
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    let centres: Vec<&str> = out.lines().map(|l| l.split('\t').nth(1).unwrap()).collect();
    assert_eq!(centres, ["158 1707", "922 2026"], "{out:?}");
}

#[test]
fn ui_find_by_id_and_desc_and_contains() {
    let (o, _t) = find_on_launcher(&[
        "ui",
        "find",
        "--id",
        "com.google.android.googlequicksearchbox:id/googleapp_search_widget_voice_btn",
    ]);
    assert_eq!(String::from_utf8_lossy(&o.stdout).lines().count(), 1);
    let (o, _t) = find_on_launcher(&["ui", "find", "--desc", "Open mic"]);
    assert_eq!(String::from_utf8_lossy(&o.stdout).lines().count(), 2);
    // exact is not a substring...
    let (o, _t) = find_on_launcher(&["ui", "find", "--desc", "Open"]);
    assert_eq!(o.status.code(), Some(1));
    // ...unless asked
    let (o, _t) = find_on_launcher(&["ui", "find", "--desc", "Open", "--contains"]);
    assert_eq!(String::from_utf8_lossy(&o.stdout).lines().count(), 2);
}

#[test]
fn ui_find_json_envelope_has_the_match_fields_and_no_xml() {
    let (o, _t) = find_on_launcher(&["--json", "ui", "find", "--text", "Gmail"]);
    let v = envelope_of(&o);
    assert_eq!(
        (v["op"].clone(), v["ok"].clone()),
        ("ui find".into(), true.into())
    );
    assert_eq!(v["via"], "stock-adb");
    assert_eq!(v["count"], 1);
    assert_eq!(
        v["query"],
        serde_json::json!({"by": "text", "value": "Gmail", "contains": false})
    );
    assert!(v.get("xml").is_none() && v.get("xml_b64").is_none(), "{v}");
    let m = &v["matches"][0];
    assert_eq!(m["text"], "Gmail");
    assert_eq!(m["content_desc"], "Gmail");
    assert_eq!(m["resource_id"], "");
    assert_eq!(m["class"], "android.widget.TextView");
    assert_eq!(m["package"], "com.google.android.apps.nexuslauncher");
    assert_eq!(m["bounds"], serde_json::json!([305, 1581, 521, 1834]));
    assert_eq!(m["center"], serde_json::json!([413, 1707]));
    assert_eq!(
        (
            m["clickable"].clone(),
            m["enabled"].clone(),
            m["focused"].clone()
        ),
        (true.into(), true.into(), false.into())
    );
    assert!(m["path"].as_array().unwrap().iter().all(Value::is_u64));
    assert_eq!(v["status"], 0);
}

#[test]
fn ui_find_with_no_match_is_a_typed_status_and_an_empty_list() {
    let (o, _t) = find_on_launcher(&["ui", "find", "--text", "No such label"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
    assert_eq!(
        stderr(&o),
        "adb2: ui find: no node has text \"No such label\"\n"
    );
    let (o, _t) = find_on_launcher(&["--json", "ui", "find", "--id", "x:id/none", "--contains"]);
    assert_eq!(o.status.code(), Some(20));
    let v = envelope_of(&o);
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["kind"], "ui_no_match");
    assert_eq!(v["count"], 0);
    assert_eq!(v["matches"], serde_json::json!([]));
    assert_eq!(v["status"], 20);
}

#[test]
fn ui_find_argument_errors_are_usage_and_run_nothing() {
    let t = tempdir("find-usage");
    stock_stub(&t, b"unused");
    for args in [
        &["ui", "find"][..],
        &["ui", "find", "--text"],
        &["ui", "find", "--text", "a", "--id", "b"],
        &["ui", "find", "--text", "a", "--text", "b"],
        &["ui", "find", "--text", ""],
        &["ui", "find", "--contains"],
        &["ui", "find", "--text", "a", "extra"],
        &["ui", "dump", "--text", "a"],
        &["--via", "stock", "ui", "find", "--text", "a", "--idle", "5"],
    ] {
        let o = adb2(args, &t);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
    }
    assert!(!t.join("calls.log").exists(), "nothing reached stock");
}

#[test]
fn a_find_that_hits_a_stock_failure_keeps_the_dumps_typed_error() {
    let t = tempdir("find-idle");
    stock_stub(&t, &recipe_output(&fx("idle-error", "stderr"), 0, b"", 1));
    let o = adb2(
        &["--json", "--via", "stock", "ui", "find", "--text", "a"],
        &t,
    );
    assert_eq!(o.status.code(), Some(20));
    assert_eq!(envelope_of(&o)["error"]["kind"], "ui_not_idle");
}

#[test]
fn a_cut_dump_is_unavailable_on_find_and_on_dump_never_no_match() {
    // the dumper logs a failed write and `uiautomator` still exits 0
    // (`cmds/uiautomator/library/core-src/com/android/uiautomator/core/AccessibilityNodeInfoDumper.java:99-103`,
    // android-17.0.0_r2),
    // so the recipe can hand over a file cut between two tags
    let xml = fx("shell-file", "file.xml");
    let cut_at = 2048 + xml[2048..].iter().position(|&b| b == b'>').unwrap() + 1;
    let t = tempdir("find-cut");
    stock_stub(
        &t,
        &recipe_output(&fx("shell-file", "stdout"), 0, &xml[..cut_at], 0),
    );
    let o = adb2(
        &[
            "--json", "-s", "emu-1", "--via", "stock", "ui", "find", "--text", "Gmail",
        ],
        &t,
    );
    assert_eq!(
        o.status.code(),
        Some(14),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = envelope_of(&o);
    assert_eq!(v["error"]["kind"], "ui_unavailable");
    assert!(v.get("matches").is_none(), "{v}");
    // plain mode: an error line, not the no-match line
    let o = adb2(
        &[
            "-s", "emu-1", "--via", "stock", "ui", "find", "--text", "Gmail",
        ],
        &t,
    );
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("cut"), "{}", stderr(&o));
    assert!(!stderr(&o).contains("no node has"), "{}", stderr(&o));
    // `ui dump` on the same recipe output: the same error, not the cut bytes
    let o = adb2(
        &["--json", "-s", "emu-1", "--via", "stock", "ui", "dump"],
        &t,
    );
    assert_eq!(envelope_of(&o)["error"]["kind"], "ui_unavailable");
    // an empty file
    let t2 = tempdir("find-empty");
    stock_stub(&t2, &recipe_output(&fx("shell-file", "stdout"), 0, b"", 0));
    let o = adb2(
        &[
            "--json", "-s", "emu-1", "--via", "stock", "ui", "find", "--text", "Gmail",
        ],
        &t2,
    );
    assert_eq!(envelope_of(&o)["error"]["kind"], "ui_unavailable");
}

#[test]
fn a_stray_closing_node_is_not_two_nodes_with_one_path() {
    let t = tempdir("find-stray");
    let xml = b"<?xml version='1.0' ?><hierarchy rotation=\"0\"><node text=\"a\" bounds=\"[0,0][1,1]\" /></node><node text=\"a\" bounds=\"[0,0][1,1]\" /></hierarchy>";
    stock_stub(&t, &recipe_output(b"", 0, xml, 0));
    let o = adb2(
        &[
            "--json", "-s", "emu-1", "--via", "stock", "ui", "find", "--text", "a",
        ],
        &t,
    );
    assert_eq!(envelope_of(&o)["error"]["kind"], "ui_unavailable");
}

#[test]
fn a_node_with_inverted_visible_bounds_has_the_floor_centre() {
    // `[221,2372][612,2361]`: the visible bounds of a node clipped at the screen edge, in real dumps
    let xml = std::fs::read(format!(
        "{}/../adb2-core/tests/fixtures/ui/find/settings.xml",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let t = tempdir("find-inverted");
    stock_stub(&t, &recipe_output(b"", 0, &xml, 0));
    let o = adb2(
        &[
            "-s",
            "emu-1",
            "--via",
            "stock",
            "ui",
            "find",
            "--text",
            "45% used - 4.40 GB free",
        ],
        &t,
    );
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert_eq!(out.split('\t').nth(1), Some("416 2366"), "{out:?}");
    assert_eq!(out.split('\t').nth(2), Some("221,2372,612,2361"));
}

#[test]
fn a_cut_dump_from_the_helper_is_unavailable_on_dump_as_on_stock() {
    // the helper calls the same `dumpWindowToFile` and reads the file back
    // (`android/ui-helper/src/dev/adb2/ui/UiHelper.java`), so a write the dumper swallowed
    // (`AccessibilityNodeInfoDumper.java:99-103`, android-17.0.0_r2) reaches its length-framed
    // reply cut; the stock route refuses that file
    let xml = fx("shell-file", "file.xml");
    let cut_at = 2048 + xml[2048..].iter().position(|&b| b == b'>').unwrap() + 1;
    let t = tempdir("cut-helper");
    stock_stub(
        &t,
        &recipe_output(&fx("shell-file", "stdout"), 0, &xml[..cut_at], 0),
    );
    let port = helper_server(Helper::CutDump, t.join("state"));
    for args in [
        &["--via", "agent", "ui", "dump"][..],
        &["ui", "dump"][..],
        &["--via", "agent", "ui", "find", "--text", "Gmail"][..],
    ] {
        let mut a = vec!["-s", "emu-1", "--json"];
        a.extend_from_slice(args);
        let o = adb2_on(port, &a, &t);
        let v = envelope_of(&o);
        assert_eq!(o.status.code(), Some(14), "{args:?}: {v}");
        assert_eq!(v["error"]["kind"], "ui_unavailable", "{args:?}: {v}");
        assert!(v.get("xml").is_none(), "{args:?}: {v}");
    }
    let r = serve_on(
        port,
        &t,
        concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"ui.dump","params":{"serial":"emu-1","via":"agent"}}"#,
            "\n"
        ),
    );
    assert_eq!(r[0]["error"]["data"]["kind"], "ui_unavailable", "{r:?}");
}

#[test]
fn a_cut_helper_dump_is_final_never_a_stock_run_into_the_slot_it_still_holds() {
    // the helper answered OK, so it holds UiAutomation until its TTL (`UiHelper.java` keeps the slot
    // after an OK dump reply): stock's `uiautomator dump` would be killed (137), and would read the
    // same storage that just failed to take the whole file
    let xml = fx("shell-file", "file.xml");
    for args in [&["ui", "dump"][..], &["ui", "find", "--text", "Gmail"][..]] {
        let t = tempdir("cut-final");
        slot_aware_stock_stub(&t, &recipe_output(&fx("shell-file", "stdout"), 0, &xml, 0));
        let port = helper_server(Helper::CutDumpHoldsSlot, t.join("state"));
        let mut a = vec!["-s", "emu-1", "--json"];
        a.extend_from_slice(args);
        let o = adb2_on(port, &a, &t);
        let v = envelope_of(&o);
        assert_eq!(v["error"]["kind"], "ui_unavailable", "{args:?}: {v}");
        assert_eq!(o.status.code(), Some(14), "{args:?}: {v}");
        assert_eq!(v["via"], "agent", "{args:?}: {v}");
        assert!(v.get("fallback_reason").is_none(), "{args:?}: {v}");
        assert!(!t.join("calls.log").exists(), "{args:?}: stock ran");
        // the helper still holds the slot, so the passthrough must know (`ui-live` marker)
        let markers = std::fs::read_dir(t.join("state"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("ui-live."))
            .count();
        assert_eq!(markers, 1, "{args:?}");
    }
}

/// A stock that writes the first half of the dump and leaves the rest to a later process is
/// refused as cut by the limit; one that writes it all and is only held open is served (#69).
#[test]
#[cfg(unix)]
fn a_dump_cut_by_the_time_limit_is_a_timeout_and_a_held_whole_one_is_served() {
    let mut xml = b"<?xml version='1.0'?><hierarchy rotation=\"0\">".to_vec();
    xml.extend(b"<node text=\"0123456789012345678901234567890123456789\" />".repeat(5000));
    xml.extend(b"</hierarchy>");
    let answer = recipe_output(&fx("shell-file", "stdout"), 0, &xml, 0);
    let half = answer.len() / 2;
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
        stock_stub(&t, &answer);
        let a = t.join("answer");
        std::fs::write(
            t.join("adb"),
            format!(
                "#!/bin/sh\nPATH=/usr/bin:/bin\na='{}'\n{script}\n",
                a.display()
            ),
        )
        .unwrap();
        let start = std::time::Instant::now();
        let o = adb2(
            &[
                "--json",
                "-s",
                "e",
                "--timeout",
                "1000",
                "--via",
                "stock",
                "ui",
                "dump",
            ],
            &t,
        );
        assert!(
            start.elapsed() < std::time::Duration::from_secs(3),
            "{what}"
        );
        let v = envelope_of(&o);
        if what == "half" {
            assert_eq!(
                (o.status.code(), &v["error"]["kind"]),
                (Some(30), &serde_json::json!("timeout")),
                "{v}"
            );
        } else {
            assert_eq!(o.status.code(), Some(0), "{v}");
            assert_eq!(v["xml"].as_str().unwrap().as_bytes(), xml);
        }
    }
}

/// An answer that arrived whole keeps its own reason, also with the pipe held until the limit: a
/// refusal of the dumper, or stock not finding the device (#69).
#[test]
#[cfg(unix)]
fn a_whole_refusal_held_open_keeps_its_reason() {
    let not_idle = recipe_output(b"ERROR: could not get idle state.\n", 0, b"", 1);
    for (what, answer, script, status, kind) in [
        ("idle", not_idle, "sleep 4 & cat \"$a\"", 20, "ui_not_idle"),
        (
            "gone",
            Vec::new(),
            "sleep 4 & echo \"adb: device 'e' not found\" >&2; exit 1",
            10,
            "device_not_found",
        ),
    ] {
        let t = tempdir(what);
        stock_stub(&t, &answer);
        let a = t.join("answer");
        std::fs::write(
            t.join("adb"),
            format!(
                "#!/bin/sh\nPATH=/usr/bin:/bin\na='{}'\n{script}\n",
                a.display()
            ),
        )
        .unwrap();
        let o = adb2(
            &[
                "--json",
                "-s",
                "e",
                "--timeout",
                "1000",
                "--via",
                "stock",
                "ui",
                "dump",
            ],
            &t,
        );
        let v = envelope_of(&o);
        assert_eq!(
            (o.status.code(), &v["error"]["kind"]),
            (Some(status), &serde_json::json!(kind)),
            "{v}"
        );
    }
}
