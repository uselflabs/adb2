//! `adb2 info` and `adb2 settings get|put` (issue #34), through the binary. Two stand-ins:
//! a stock `adb` shell stub that answers each recipe command from a real capture
//! (`adb2-core/tests/fixtures/info/`, stock adb 1.0.41 on an Android 17 emulator), and the scripted
//! fake adb server for the native one-call route. Expected values are literals read off those
//! captures; output is parsed with serde_json.
#![cfg(unix)]

#[path = "support/envelope.rs"]
mod envelope;
#[path = "../../adb2-core/tests/fake_server.rs"]
mod fake_server;

#[path = "support/hermetic.rs"]
mod hermetic;
use adb2_core::helper::script;
use adb2_core::info::SECTIONS;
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
    let d = std::env::temp_dir().join(format!("adb2-helpers-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(format!(
        "{}/../adb2-core/tests/fixtures/info/{name}.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
}

/// A stock `adb` that logs its argv (one line per call, args joined by `|`) and answers the recipe
/// command (its last argument) with the capture of the same name; anything else prints
/// `STUB-UNKNOWN` and exits 7, `settings get` commands answer from `settings_answers`.
fn stock_stub(dir: &Path, settings_answers: &str) -> PathBuf {
    let log = dir.join("calls.log");
    let mut body = format!(
        "#!/bin/sh\nPATH=/usr/bin:/bin\nIFS='|'; echo \"$*\" >> '{}'\nunset IFS\nfor last; do :; done\ncase \"$last\" in\n",
        log.display()
    );
    for (name, cmd) in SECTIONS {
        body.push_str(&format!("'{}') cat '{}';;\n", cmd, fixture(name).display()));
    }
    body.push_str(settings_answers);
    body.push_str("*) echo STUB-UNKNOWN; exit 7;;\nesac\n");
    let p = dir.join("adb");
    std::fs::write(&p, body).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

fn calls(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("calls.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn adb2(args: &[&str], stock_dir: &Path, envs: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(args)
        .env_remove("ADB_SERVER_SOCKET")
        .env_remove("ANDROID_ADB_SERVER_ADDRESS")
        .env_remove("ANDROID_SERIAL")
        .env_remove("ADB2_JSON")
        .path_stock()
        .env("HOME", "/nonexistent-home")
        .env_remove("ANDROID_HOME")
        .env_remove("ANDROID_SDK_ROOT")
        .env("PATH", stock_dir)
        .env("ADB2_TEST_SENTINEL", SENTINEL)
        .envs(envs.iter().copied())
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn env_json(o: &Output) -> Value {
    envelope::assert_no_duplicate_keys(&o.stdout, "helper envelope");
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| {
        panic!(
            "not one JSON object: {e}: {}",
            String::from_utf8_lossy(&o.stdout)
        )
    })
}

const EXPECTED_INFO: &str = r#"{
  "model": "sdk_gphone64_arm64", "sdk": 37, "release": "17", "abi": "arm64-v8a", "locale": "en-US",
  "screen": {"width": 1080, "height": 2424, "density": 420},
  "battery": {"level": 100, "status": 2, "powered": true},
  "foreground": "com.google.android.apps.nexuslauncher/.NexusLauncherActivity",
  "ime": "com.google.android.inputmethod.latin/com.android.inputmethod.latin.LatinIME",
  "uptime_s": 139.57, "data_free_kb": 4044536
}"#;

// ---- the stock recipe (default route) ----

#[test]
fn info_via_stock_runs_the_stock_recipe_one_call_per_command() {
    let t = tempdir("a");
    stock_stub(&t, "");
    let o = adb2(
        &[
            "-P", "5999", "-s", "emu-1", "--via", "stock", "--json", "info",
        ],
        &t,
        &[],
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let v = env_json(&o);
    assert_eq!(v["op"], "info");
    assert_eq!(v["ok"], true);
    assert_eq!(v["via"], "stock-adb");
    assert_eq!(v["fallback_reason"], "--via stock");
    assert_eq!(v["serial"], "emu-1");
    assert_eq!(v["status"], 0);
    assert_eq!(
        v["info"],
        serde_json::from_str::<Value>(EXPECTED_INFO).unwrap()
    );
    // 13 stock calls, global options kept, `-n` so stdin is never eaten, the command as one arg
    let log = calls(&t);
    assert_eq!(log.len(), 13);
    assert_eq!(log[0], "-P|5999|-s|emu-1|shell|-n|getprop ro.product.model");
    assert_eq!(log[8], "-P|5999|-s|emu-1|shell|-n|dumpsys battery");
}

#[test]
fn info_plain_mode_prints_key_value_lines() {
    let t = tempdir("b");
    stock_stub(&t, "");
    let o = adb2(&["-s", "emu-1", "--via", "stock", "info"], &t, &[]);
    let out = String::from_utf8(o.stdout).unwrap();
    assert!(
        out.starts_with("model: sdk_gphone64_arm64\nsdk: 37\n"),
        "{out}"
    );
    assert!(out.contains("screen: 1080x2424 @420dpi\n"), "{out}");
    assert!(out.contains("data_free_kb: 4044536\n"), "{out}");
}

#[test]
fn via_stock_carries_its_fallback_reason_and_agent_is_usage() {
    let t = tempdir("c");
    stock_stub(&t, "");
    let o = adb2(&["--via", "stock", "--json", "info"], &t, &[]);
    let v = env_json(&o);
    // L2 (round 4): the helpers' default is native, so `--via stock` says why stock ran
    // (cli-contract.md:134)
    assert_eq!(
        (v["via"].as_str(), v["fallback_reason"].as_str()),
        (Some("stock-adb"), Some("--via stock"))
    );
    let o = adb2(&["--via", "agent", "--json", "info"], &t, &[]);
    assert_eq!(o.status.code(), Some(2));
    let v = env_json(&o);
    assert_eq!(
        (v["ok"].clone(), v["error"]["kind"].clone()),
        (json!(false), json!("usage"))
    );
    assert_eq!(calls(&t).len(), 13, "the usage error ran nothing more");
}

#[test]
fn stock_device_selection_failure_is_typed() {
    let t = tempdir("d");
    let p = t.join("adb");
    std::fs::write(&p, "#!/bin/sh\necho 'error: device offline' >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    let o = adb2(&["--via", "stock", "--json", "info"], &t, &[]);
    assert_eq!(o.status.code(), Some(13));
    let v = env_json(&o);
    assert_eq!(v["error"]["kind"], "offline");
    assert_eq!(v["ok"], false);
}

#[test]
fn a_failed_command_leaves_its_field_null_not_the_envelope_failed() {
    let t = tempdir("e");
    let p = t.join("adb");
    // everything fails on the device: exit 1, no output, no adb-level message
    std::fs::write(&p, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    let o = adb2(&["--via", "stock", "--json", "info"], &t, &[]);
    assert_eq!(o.status.code(), Some(0));
    let v = env_json(&o);
    assert_eq!(v["ok"], true);
    for k in [
        "model",
        "sdk",
        "screen",
        "battery",
        "foreground",
        "uptime_s",
        "data_free_kb",
    ] {
        assert!(v["info"][k].is_null(), "{k}");
    }
}

#[test]
fn timeout_stops_the_recipe_with_status_30() {
    let t = tempdir("f");
    let p = t.join("adb");
    std::fs::write(&p, "#!/bin/sh\nPATH=/usr/bin:/bin\nsleep 5\n").unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    let started = std::time::Instant::now();
    let o = adb2(
        &["--via", "stock", "--timeout", "300", "--json", "info"],
        &t,
        &[],
    );
    assert!(started.elapsed().as_secs() < 4);
    assert_eq!(o.status.code(), Some(30));
    assert_eq!(env_json(&o)["error"]["kind"], "timeout");
}

// ---- usage ----

#[test]
fn usage_errors_are_status_2_and_never_reach_stock() {
    let t = tempdir("g");
    stock_stub(&t, "");
    for args in [
        &["info", "extra"][..],
        &["settings"],
        &["settings", "get"],
        &["settings", "get", "nosuchns", "k"],
        &["settings", "get", "system"],
        &["settings", "get", "system", "bad key"],
        &["settings", "get", "system", "k", "k"],
        &["settings", "put", "system", "novalue"],
        &["settings", "put", "system", "a b=1"],
        &["settings", "put", "system", "k=a\nb"],
        &["settings", "list", "system"],
        &["settings", "--save", "f", "get", "system", "k"],
        &["settings", "get", "--restore", "system", "k"],
    ] {
        let mut full = vec!["--json"];
        full.extend_from_slice(args);
        let o = adb2(&full, &t, &[]);
        assert_eq!(
            o.status.code(),
            Some(2),
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stdout)
        );
        let v = env_json(&o);
        assert_eq!(v["error"]["kind"], "usage", "{args:?}");
        // plain mode: one stderr line, exit 2
        let o = adb2(args, &t, &[]);
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8_lossy(&o.stderr).starts_with("adb2: "),
            "{args:?}"
        );
    }
    assert!(calls(&t).is_empty(), "no usage error may run stock");
}

// ---- settings through the stock recipe ----

#[test]
fn settings_get_maps_null_to_json_null() {
    let t = tempdir("h");
    stock_stub(
        &t,
        "'settings get system screen_off_timeout') echo 2147483647;;\n'settings get system nosuch') echo null;;\n",
    );
    let o = adb2(
        &[
            "--via",
            "stock",
            "--json",
            "settings",
            "get",
            "system",
            "screen_off_timeout",
            "nosuch",
        ],
        &t,
        &[],
    );
    let v = env_json(&o);
    assert_eq!(v["op"], "settings get");
    assert_eq!(
        v["values"],
        json!({"screen_off_timeout": "2147483647", "nosuch": null})
    );
    assert_eq!(calls(&t).len(), 2);
    let o = adb2(
        &[
            "--via",
            "stock",
            "settings",
            "get",
            "system",
            "screen_off_timeout",
            "nosuch",
        ],
        &t,
        &[],
    );
    assert_eq!(String::from_utf8(o.stdout).unwrap(), "2147483647\nnull\n");
}

#[test]
fn settings_put_verifies_by_readback_and_reports_a_mismatch_as_20() {
    let t = tempdir("i");
    // k1 sticks; k2 "succeeds" but reads back something else
    stock_stub(
        &t,
        "\"settings put global k1 'v 1'\") ;;\n'settings get global k1') echo 'v 1';;\n\
\"settings put global k2 'x'\") ;;\n'settings get global k2') echo other;;\n",
    );
    let o = adb2(
        &[
            "--via", "stock", "--json", "settings", "put", "global", "k1=v 1", "k2=x",
        ],
        &t,
        &[],
    );
    assert_eq!(
        o.status.code(),
        Some(20),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = env_json(&o);
    assert_eq!(v["ok"], false);
    assert_eq!(
        v["results"],
        json!([{"key": "k1", "value": "v 1", "ok": true}, {"key": "k2", "value": "other", "ok": false}])
    );
    // each device action once: put, get, put, get
    let log = calls(&t);
    assert_eq!(log.len(), 4);
    assert!(log[0].ends_with("settings put global k1 'v 1'"), "{log:?}");
    let o = adb2(
        &[
            "--via", "stock", "settings", "put", "global", "k1=v 1", "k2=x",
        ],
        &t,
        &[],
    );
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("settings put k2"));
}

// ---- the native one-call route ----

fn service(cmds: &[(&str, &str)]) -> Vec<u8> {
    let s = format!("shell,v2,raw:{}", script(SENTINEL, cmds));
    format!("{:04x}{s}", s.len()).into_bytes()
}

fn packet(id: u8, data: &[u8]) -> Vec<u8> {
    let mut v = vec![id];
    v.extend_from_slice(&(data.len() as u32).to_le_bytes());
    v.extend_from_slice(data);
    v
}

/// Device stdout as the script makes it, from `(name, output, status)`.
fn device_out(parts: &[(&str, &[u8], i32)]) -> Vec<u8> {
    let mut o = Vec::new();
    for (n, out, c) in parts {
        o.extend_from_slice(format!("{SENTINEL} B {n}\n").as_bytes());
        o.extend_from_slice(out);
        o.extend_from_slice(format!("\n{SENTINEL} E {n} {c}\n").as_bytes());
    }
    o
}

fn native_server(cmds: &[(&str, &str)], out: Vec<u8>) -> Fake {
    let mut data = packet(1, &out);
    data.extend(packet(3, &[0]));
    Fake::start_v(vec![
        vec![expect(FEATURES_REQ), send(FEATURES_OK)],
        vec![
            expect(TPORT_REQ),
            send(TPORT_OK),
            Step::Expect(service(cmds)),
            send(b"OKAY"),
            expect(CLOSE),
            send(&data),
        ],
    ])
}

#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn info_via_native_is_one_shell_call_with_the_same_result() {
    let t = tempdir("j");
    stock_stub(&t, ""); // must stay unused
    let parts: Vec<(&str, Vec<u8>, i32)> = SECTIONS
        .iter()
        .map(|(n, _)| (*n, std::fs::read(fixture(n)).unwrap(), 0))
        .collect();
    let refs: Vec<(&str, &[u8], i32)> = parts
        .iter()
        .map(|(n, o, c)| (*n, o.as_slice(), *c))
        .collect();
    let f = native_server(SECTIONS, device_out(&refs));
    let port = f.addr.port().to_string();
    let o = adb2(
        &[
            "-P",
            &port,
            "-s",
            "emulator-5572",
            "--via",
            "native",
            "--json",
            "info",
        ],
        &t,
        &[],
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
    assert_eq!(v["transport_id"], 1);
    assert_eq!(
        v["info"],
        serde_json::from_str::<Value>(EXPECTED_INFO).unwrap()
    );
    assert!(calls(&t).is_empty(), "native must not start stock");
    f.finish();
}

#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn native_put_quotes_the_value_and_reads_it_back() {
    let t = tempdir("k");
    let cmds = [
        ("p0", "settings put secure k 'it'\\''s; $(id)'"),
        ("g0", "settings get secure k"),
    ];
    let f = native_server(
        &cmds,
        device_out(&[("p0", b"", 0), ("g0", b"it's; $(id)\n", 0)]),
    );
    let port = f.addr.port().to_string();
    let o = adb2(
        &[
            "-P",
            &port,
            "-s",
            "emulator-5572",
            "--via",
            "native",
            "--json",
            "settings",
            "put",
            "secure",
            "k=it's; $(id)",
        ],
        &t,
        &[],
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    assert_eq!(
        env_json(&o)["results"],
        json!([{"key": "k", "value": "it's; $(id)", "ok": true}])
    );
    f.finish();
}

#[test]
fn native_server_fail_is_typed_and_never_handed_to_stock() {
    let t = tempdir("l");
    stock_stub(&t, "");
    let f = Fake::start_v(vec![vec![
        expect(FEATURES_REQ),
        send(b"FAIL0014device 'x' not found"),
    ]]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &[
            "-P",
            &port,
            "-s",
            "emulator-5572",
            "--via",
            "native",
            "--json",
            "settings",
            "put",
            "system",
            "k=v",
        ],
        &t,
        &[],
    );
    // FAIL text from transport.cpp: "device 'x' not found" (20 bytes, 0x14) -> device_not_found
    let v = env_json(&o);
    assert_eq!(o.status.code(), Some(10));
    assert_eq!(v["error"]["kind"], "device_not_found");
    assert_eq!(v["ok"], false);
    assert!(
        calls(&t).is_empty(),
        "a native failure must not run the put through stock"
    );
    f.finish();
}

#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn a_cut_native_stream_is_a_protocol_error_not_a_partial_snapshot() {
    let t = tempdir("m");
    let mut cut = device_out(&[("model", b"Pixel\n", 0)]);
    cut.truncate(cut.len() - 5);
    let f = native_server(SECTIONS, cut);
    let port = f.addr.port().to_string();
    let o = adb2(
        &[
            "-P",
            &port,
            "-s",
            "emulator-5572",
            "--via",
            "native",
            "--json",
            "info",
        ],
        &t,
        &[],
    );
    assert_eq!(o.status.code(), Some(14));
    assert_eq!(env_json(&o)["error"]["kind"], "protocol");
    f.finish();
}

#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn a_hostile_value_cannot_forge_a_section() {
    // the setting's value imitates an end marker of another sentinel: it is just data
    let t = tempdir("n");
    let f = native_server(
        &[("s0", "settings get global k")],
        device_out(&[("s0", b"@@other@@ E s0 0\n", 0)]),
    );
    let port = f.addr.port().to_string();
    let o = adb2(
        &[
            "-P",
            &port,
            "-s",
            "emulator-5572",
            "--via",
            "native",
            "--json",
            "settings",
            "get",
            "global",
            "k",
        ],
        &t,
        &[],
    );
    assert_eq!(env_json(&o)["values"], json!({"k": "@@other@@ E s0 0"}));
    f.finish();
}

// ======== fixes for the PR #137 review ========

fn run_native_get(out: Vec<u8>) -> Output {
    let t = tempdir("r1");
    let f = native_server(&[("s0", "settings get global k")], out);
    let port = f.addr.port().to_string();
    let o = adb2(
        &[
            "-P",
            &port,
            "-s",
            "emulator-5572",
            "--via",
            "native",
            "--json",
            "settings",
            "get",
            "global",
            "k",
        ],
        &t,
        &[],
    );
    f.finish();
    o
}

fn exe_stub(dir: &Path, body: &str) {
    let p = dir.join("adb");
    std::fs::write(&p, body).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// F1: stock itself failing (not the device command) is an adb-level failure: typed `server`,
/// status 14, and the recipe stops at the first such call.
#[test]
fn f1_stock_adb_level_failure_fails_the_envelope_and_stops_the_recipe() {
    for stderr in [
        "adb: protocol fault (couldn't read status): Connection reset by peer",
        "error: closed",
    ] {
        let t = tempdir("f1");
        exe_stub(
            &t,
            &format!(
                "#!/bin/sh\necho x >> '{}'\necho \"{stderr}\" >&2\nexit 1\n",
                t.join("calls.log").display()
            ),
        );
        for args in [
            &["--via", "stock", "--json", "info"][..],
            &["--via", "stock", "--json", "settings", "get", "global", "k"][..],
            &[
                "--via", "stock", "--json", "settings", "put", "global", "k=1",
            ][..],
        ] {
            let _ = std::fs::remove_file(t.join("calls.log"));
            let o = adb2(args, &t, &[]);
            let v = env_json(&o);
            assert_eq!(v["ok"], false, "{args:?} {stderr}");
            assert_eq!(v["error"]["kind"], "server", "{args:?}");
            assert_eq!(v["status"], 14);
            assert_eq!(o.status.code(), Some(14));
            assert!(v["error"]["message"].as_str().unwrap().contains(stderr));
            assert_eq!(
                calls(&t).len(),
                1,
                "the recipe must stop at the first failure"
            );
        }
    }
}

/// F2: a read that failed on the device is not "unset".
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn f2_a_failed_get_is_not_null_on_either_route() {
    let o = run_native_get(device_out(&[("s0", b"", 255)]));
    let v = env_json(&o);
    assert_eq!(v["ok"], false);
    assert_eq!(v["status"], 20);
    assert_eq!(v["errors"], json!({"k": 255}));
    assert_eq!(v["values"], json!({"k": null}));
    assert_eq!(o.status.code(), Some(20));

    let t = tempdir("f2s");
    exe_stub(&t, "#!/bin/sh\nexit 255\n");
    let o = adb2(
        &["--via", "stock", "--json", "settings", "get", "global", "k"],
        &t,
        &[],
    );
    let v = env_json(&o);
    assert_eq!(v["ok"], false);
    assert_eq!(v["errors"], json!({"k": 255}));
    assert_eq!(o.status.code(), Some(20));
    // plain mode: a failure, not a `null` line (the key's line is empty; see the L3 test)
    let o = adb2(
        &["--via", "stock", "settings", "get", "global", "k"],
        &t,
        &[],
    );
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(o.stdout, b"\n");
}

/// F3: `put k=null` can never verify (`get` prints `null` for unset), so it is a usage error.
#[test]
fn f3_put_of_the_word_null_is_a_usage_error_and_nothing_runs() {
    let t = tempdir("f3");
    stock_stub(&t, "");
    let o = adb2(&["--json", "settings", "put", "global", "k=null"], &t, &[]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(env_json(&o)["error"]["kind"], "usage");
    assert!(calls(&t).is_empty());
}

/// F5: a global `server` must not be forwarded to every stock call.
#[test]
fn f5_global_server_is_a_usage_error() {
    let t = tempdir("f5");
    stock_stub(&t, "");
    let o = adb2(&["--json", "server", "info"], &t, &[]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(env_json(&o)["error"]["kind"], "usage");
    assert!(calls(&t).is_empty());
}

/// F6: the documented spelling works; `--json` after the word is still not accepted.
#[test]
fn f6_json_is_global_so_the_doc_must_say_so() {
    let doc = std::fs::read_to_string(format!(
        "{}/../../docs/agents/USING-ADB2.md",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert!(
        !doc.contains("adb2 info --json"),
        "USING-ADB2.md documents a form that is rc 2"
    );
    assert!(doc.contains("adb2 --json info"));
}

/// Default route: native (measured faster on both devices); stock never runs when native serves it.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn default_route_is_native_and_does_not_touch_stock() {
    let t = tempdir("dflt");
    stock_stub(&t, "");
    let f = native_server(
        &[("s0", "settings get global k")],
        device_out(&[("s0", b"v\n", 0)]),
    );
    let port = f.addr.port().to_string();
    let o = adb2(
        &[
            "-P",
            &port,
            "-s",
            "emulator-5572",
            "--json",
            "settings",
            "get",
            "global",
            "k",
        ],
        &t,
        &[],
    );
    f.finish();
    let v = env_json(&o);
    assert_eq!(v["via"], "native");
    assert!(v.get("fallback_reason").is_none());
    assert_eq!(v["values"], json!({"k": "v"}));
    assert!(calls(&t).is_empty());
}

// ======== fixes for the PR #137 re-review (N1-N3, L1-L5) ========

fn closed_port() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let p = l.local_addr().unwrap().port();
    drop(l);
    p.to_string()
}

fn via_log(t: &Path) -> (PathBuf, String) {
    let p = t.join("via.log");
    let s = p.to_str().unwrap().to_owned();
    (p, s)
}

/// N1: nothing was sent to the device (server down), so the default route hands the recipe to
/// stock, once per command, and says why.
#[test]
fn n1_default_route_server_down_runs_the_stock_recipe_with_a_reason() {
    let t = tempdir("n1a");
    stock_stub(&t, "");
    let port = closed_port();
    let (log, logs) = via_log(&t);
    let o = adb2(
        &["-P", &port, "-s", "emu-1", "--json", "info"],
        &t,
        &[("ADB2_VIA_LOG", &logs)],
    );
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = env_json(&o);
    assert_eq!(v["via"], "stock-adb");
    assert!(
        v["fallback_reason"]
            .as_str()
            .is_some_and(|r| r.contains("before anything ran")),
        "{v}"
    );
    assert_eq!(calls(&t).len(), 13);
    assert_eq!(std::fs::read_to_string(log).unwrap(), "stock-adb\n");
}

/// N1: a device without shell_v2 (`Error::Unsupported`) never got a command: stock serves it.
#[test]
fn n1_default_route_without_shell_v2_runs_the_stock_recipe() {
    let t = tempdir("n1b");
    stock_stub(&t, "");
    let f = Fake::start_v(vec![vec![expect(FEATURES_REQ), send(b"OKAY0007cmd,abb")]]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &["-P", &port, "-s", "emulator-5572", "--json", "info"],
        &t,
        &[],
    );
    f.finish();
    assert_eq!(o.status.code(), Some(0));
    let v = env_json(&o);
    assert_eq!(v["via"], "stock-adb");
    assert!(v["fallback_reason"].is_string());
    assert_eq!(calls(&t).len(), 13);
}

/// N1: plain mode follows the same rule (stock runs the recipe when native could not start).
#[test]
fn n1_plain_default_route_server_down_runs_the_stock_recipe() {
    let t = tempdir("n1c");
    stock_stub(&t, "");
    let port = closed_port();
    let o = adb2(&["-P", &port, "-s", "emu-1", "info"], &t, &[]);
    assert_eq!(o.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&o.stdout).starts_with("model: sdk_gphone64_arm64\n"));
    assert_eq!(calls(&t).len(), 13);
}

/// N1: once the service request went out, the failure is reported and stock never runs the put.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn n1_default_route_failure_after_the_service_request_never_reaches_stock() {
    let t = tempdir("n1d");
    stock_stub(&t, "");
    let mut cut = device_out(&[("p0", b"", 0)]);
    cut.truncate(cut.len() - 5);
    let cmds = [
        ("p0", "settings put global k 'v'"),
        ("g0", "settings get global k"),
    ];
    let f = native_server(&cmds, cut);
    let port = f.addr.port().to_string();
    let (log, logs) = via_log(&t);
    let o = adb2(
        &[
            "-P",
            &port,
            "-s",
            "emulator-5572",
            "--json",
            "settings",
            "put",
            "global",
            "k=v",
        ],
        &t,
        &[("ADB2_VIA_LOG", &logs)],
    );
    f.finish();
    assert_eq!(o.status.code(), Some(14));
    let v = env_json(&o);
    assert_eq!(v["error"]["kind"], "protocol");
    assert_eq!(v["via"], "native");
    assert!(v.get("fallback_reason").is_none());
    assert!(calls(&t).is_empty(), "the put must not run twice");
    assert_eq!(std::fs::read_to_string(log).unwrap(), "native\n");
}

/// N2 and the compat nit: a server FAIL before any device call (nonexistent serial, several
/// devices) is a native failure, labelled `native`, typed, and stock never ran.
#[test]
fn n2_default_route_selection_failure_is_labelled_native() {
    for (fail, kind, status) in [
        (&b"FAIL0014device 'x' not found"[..], "device_not_found", 10),
        (
            &b"FAIL001bmore than one device/emulator"[..],
            "multiple_devices",
            11,
        ),
    ] {
        let t = tempdir("n2");
        stock_stub(&t, "");
        let f = Fake::start_v(vec![vec![expect(FEATURES_REQ), send(fail)]]);
        let port = f.addr.port().to_string();
        let (log, logs) = via_log(&t);
        let o = adb2(
            &[
                "-P",
                &port,
                "-s",
                "emulator-5572",
                "--json",
                "settings",
                "get",
                "global",
                "k",
            ],
            &t,
            &[("ADB2_VIA_LOG", &logs)],
        );
        f.finish();
        let v = env_json(&o);
        assert_eq!(v["error"]["kind"], kind, "{v}");
        assert_eq!(o.status.code(), Some(status));
        assert_eq!(v["via"], "native", "stock never ran: {v}");
        assert!(v.get("fallback_reason").is_none());
        assert!(calls(&t).is_empty());
        assert_eq!(std::fs::read_to_string(log).unwrap(), "native\n");
    }
}

/// N3: stock names its errors with its own basename (`adb.exe: ` on Windows).
#[test]
fn n3_adb_level_failure_does_not_depend_on_the_stock_binary_name() {
    let t = tempdir("n3");
    let p = t.join("adb.exe");
    std::fs::write(
        &p,
        format!(
            "#!/bin/sh\necho x >> '{}'\necho 'adb.exe: protocol fault (couldn'\"'\"'t read status): Connection reset by peer' >&2\nexit 1\n",
            t.join("calls.log").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    for args in [
        &["--via", "stock", "--json", "info"][..],
        &["--via", "stock", "--json", "settings", "get", "global", "k"][..],
    ] {
        let _ = std::fs::remove_file(t.join("calls.log"));
        let o = adb2(args, &t, &[("ADB2_STOCK_ADB", p.to_str().unwrap())]);
        let v = env_json(&o);
        assert_eq!(v["error"]["kind"], "server", "{args:?} {v}");
        assert_eq!(o.status.code(), Some(14));
        assert_eq!(calls(&t).len(), 1);
    }
}

/// L1: the decline arm. `-a` has no native path, so the default route runs the stock recipe and
/// says so; without the fallback or the reason this fails.
#[test]
fn l1_a_declined_default_route_runs_the_stock_recipe_with_the_reason() {
    let t = tempdir("l1");
    stock_stub(&t, "");
    let o = adb2(&["-a", "-s", "emu-1", "--json", "info"], &t, &[]);
    assert_eq!(o.status.code(), Some(0));
    let v = env_json(&o);
    assert_eq!(v["via"], "stock-adb");
    assert_eq!(
        v["fallback_reason"],
        "no native path for these arguments (see --via native); ran the stock recipe"
    );
    assert_eq!(calls(&t).len(), 13);
}

/// L2: a stderr line alone does not make a stock failure: the device command may print it. Only
/// stock's own exit code (1) with empty stdout counts.
#[test]
fn l2_a_device_command_that_prints_an_error_line_is_not_a_server_failure() {
    for (stdout, code) in [("some-value\n", 1), ("", 3)] {
        let t = tempdir("l2");
        exe_stub(
            &t,
            &format!(
                "#!/bin/sh\nprintf '{stdout}'\necho 'error: no such thing' >&2\nexit {code}\n"
            ),
        );
        let o = adb2(
            &["--via", "stock", "--json", "settings", "get", "global", "k"],
            &t,
            &[],
        );
        let v = env_json(&o);
        assert_eq!(v["status"], 20, "stdout {stdout:?} code {code}: {v}");
        assert!(v["error"].is_null());
        assert_eq!(v["errors"], json!({"k": code}));
    }
}

/// L3: in plain mode the good values are still printed (one line per key, an empty line for the
/// one that failed), the failure goes to stderr and the exit status is 1.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn l3_plain_partial_get_prints_the_good_values() {
    let t = tempdir("l3");
    let f = native_server(
        &[
            ("s0", "settings get global a"),
            ("s1", "settings get global b"),
        ],
        device_out(&[("s0", b"good\n", 0), ("s1", b"", 255)]),
    );
    let port = f.addr.port().to_string();
    let o = adb2(
        &[
            "-P",
            &port,
            "-s",
            "emulator-5572",
            "settings",
            "get",
            "global",
            "a",
            "b",
        ],
        &t,
        &[],
    );
    f.finish();
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "good\n\n");
    assert!(String::from_utf8_lossy(&o.stderr).contains("settings get b"));
}

/// L3: the contract row for status 20 admits the per-key shape these envelopes have.
#[test]
fn l3_the_contract_row_for_20_matches_the_helper_envelopes() {
    let doc = std::fs::read_to_string(format!(
        "{}/../../docs/agents/cli-contract.md",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let row = doc.lines().find(|l| l.starts_with("| 20 |")).unwrap();
    assert!(
        row.contains("settings get") && row.contains("errors") && row.contains("results"),
        "{row}"
    );
}

/// L5: the status the contract gives a stock device-selection failure is the selection kind's.
#[test]
fn l5_the_contract_does_not_call_a_selection_failure_14() {
    let doc = std::fs::read_to_string(format!(
        "{}/../../docs/agents/cli-contract.md",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert!(
        !doc.contains("(or the device-selection kind), status 14"),
        "selection kinds are 10-13"
    );
}

// ======== round 4 ========

/// M1: with no `--timeout`, a setup request that stalls past the 5 s cap is reported as status 30
/// `via: native` in JSON mode, exactly like `shell --json` (json_run.rs), and stock (which has no
/// read timeout) never gets the recipe. Plain mode keeps the plain-`shell` behaviour.
#[test]
fn m1_json_setup_timeout_without_budget_is_status_30_and_never_reaches_stock() {
    let t = tempdir("m1");
    stock_stub(&t, "");
    let f = Fake::start_v(vec![vec![expect(FEATURES_REQ), Step::Sleep(7000)]]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &["-P", &port, "-s", "emulator-5572", "--json", "info"],
        &t,
        &[],
    );
    drop(f);
    assert_eq!(
        o.status.code(),
        Some(30),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = env_json(&o);
    assert_eq!(
        (v["via"].as_str(), v["error"]["kind"].as_str()),
        (Some("native"), Some("timeout"))
    );
    assert!(v.get("fallback_reason").is_none());
    assert!(
        calls(&t).is_empty(),
        "unbounded stock must not get the recipe"
    );
}

/// M10: a setup timeout inside a longer `--timeout` budget still goes to stock, bounded by what
/// is left of the budget.
#[test]
fn m10_setup_timeout_inside_a_longer_budget_runs_the_stock_recipe() {
    let t = tempdir("m10");
    stock_stub(&t, "");
    let f = Fake::start_v(vec![vec![expect(FEATURES_REQ), Step::Sleep(7000)]]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &[
            "-P",
            &port,
            "-s",
            "emulator-5572",
            "--timeout",
            "20000",
            "--json",
            "info",
        ],
        &t,
        &[],
    );
    drop(f);
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v = env_json(&o);
    assert_eq!(v["via"], "stock-adb");
    assert!(
        v["fallback_reason"]
            .as_str()
            .unwrap()
            .contains("before anything ran")
    );
    assert_eq!(calls(&t).len(), 13);
}

/// A budget that is spent during setup is ours: status 30, native, no stock.
#[test]
fn x6_budget_spent_during_setup_is_native_status_30() {
    let t = tempdir("x6");
    stock_stub(&t, "");
    let f = Fake::start_v(vec![vec![expect(FEATURES_REQ), Step::Sleep(4000)]]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &[
            "-P",
            &port,
            "-s",
            "emulator-5572",
            "--timeout",
            "1000",
            "--json",
            "info",
        ],
        &t,
        &[],
    );
    drop(f);
    assert_eq!(o.status.code(), Some(30));
    assert_eq!(env_json(&o)["via"], "native");
    assert!(calls(&t).is_empty());
}

/// M6 / x4: the connection resets right after the put's service request went out. adbd may have
/// forked the command, so stock must not run it again, in JSON and plain mode.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn x4_reset_after_the_service_request_never_reaches_stock() {
    for json in [true, false] {
        let t = tempdir(if json { "x4j" } else { "x4p" });
        stock_stub(&t, "");
        let cmds = [
            ("p0", "settings put global k 'v'"),
            ("g0", "settings get global k"),
        ];
        let f = Fake::start_v(vec![
            vec![expect(FEATURES_REQ), send(FEATURES_OK)],
            vec![
                expect(TPORT_REQ),
                send(TPORT_OK),
                Step::Expect(service(&cmds)),
                Step::Reset,
            ],
        ]);
        let port = f.addr.port().to_string();
        let mut args = vec!["-P", &port, "-s", "emulator-5572"];
        if json {
            args.push("--json");
        }
        args.extend(["settings", "put", "global", "k=v"]);
        let o = adb2(&args, &t, &[]);
        f.finish();
        assert!(
            calls(&t).is_empty(),
            "json={json}: the put ran again through stock"
        );
        assert_ne!(o.status.code(), Some(0), "json={json}");
        if json {
            let v = env_json(&o);
            assert_eq!(
                (v["via"].as_str(), v["ok"].clone()),
                (Some("native"), json!(false))
            );
            assert!(v.get("fallback_reason").is_none());
        }
    }
}

/// M9 / x5: `--timeout 500` and the server stalls after the service request, before and after its
/// OKAY. The timeout is ours (status 30, native) and stock never runs the put again; plain mode
/// exits 30 too.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "needs the debug-only ADB2_TEST_SENTINEL knob"
)]
fn x5_timeout_after_the_service_request_never_reaches_stock() {
    let cmds = [
        ("p0", "settings put global k 'v'"),
        ("g0", "settings get global k"),
    ];
    for (after_okay, json) in [(false, true), (true, true), (false, false), (true, false)] {
        let t = tempdir("x5");
        stock_stub(&t, "");
        let mut conn = vec![
            expect(TPORT_REQ),
            send(TPORT_OK),
            Step::Expect(service(&cmds)),
        ];
        if after_okay {
            conn.extend([send(b"OKAY"), expect(CLOSE)]);
        }
        conn.push(Step::Sleep(2500));
        let f = Fake::start_v(vec![vec![expect(FEATURES_REQ), send(FEATURES_OK)], conn]);
        let port = f.addr.port().to_string();
        let mut args = vec!["-P", &port, "-s", "emulator-5572", "--timeout", "500"];
        if json {
            args.push("--json");
        }
        args.extend(["settings", "put", "global", "k=v"]);
        let o = adb2(&args, &t, &[]);
        f.finish();
        let what = format!("after_okay={after_okay} json={json}");
        assert!(
            calls(&t).is_empty(),
            "{what}: the put ran again through stock"
        );
        assert_eq!(o.status.code(), Some(if json { 30 } else { 124 }), "{what}");
        if json {
            assert_eq!(env_json(&o)["via"], "native", "{what}");
        }
    }
}

/// M8: in plain mode a server FAIL before the service request goes to the stock recipe (nothing
/// ran), unlike `--json`, which reports it typed.
#[test]
fn m8_plain_server_fail_before_the_service_request_runs_the_stock_recipe() {
    let t = tempdir("m8");
    stock_stub(&t, "");
    let f = Fake::start_v(vec![vec![
        expect(FEATURES_REQ),
        send(b"FAIL0014device 'x' not found"),
    ]]);
    let port = f.addr.port().to_string();
    let (log, logs) = via_log(&t);
    let o = adb2(
        &["-P", &port, "-s", "emulator-5572", "info"],
        &t,
        &[("ADB2_VIA_LOG", &logs)],
    );
    f.finish();
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(calls(&t).len(), 13);
    assert_eq!(std::fs::read_to_string(log).unwrap(), "stock-adb\n");
}

/// M13: stock's own failure is read off its LAST stderr line; an earlier banner line
/// (`* daemon not running ...`) does not hide it.
#[test]
fn m13_stock_failure_is_read_from_the_last_stderr_line() {
    let t = tempdir("m13");
    exe_stub(
        &t,
        "#!/bin/sh\necho '* daemon not running; starting now at tcp:5037' >&2\necho 'adb: failed to start daemon' >&2\nexit 1\n",
    );
    let o = adb2(
        &["--via", "stock", "--json", "settings", "get", "global", "k"],
        &t,
        &[],
    );
    let v = env_json(&o);
    assert_eq!(v["error"]["kind"], "server", "{v}");
    assert_eq!(o.status.code(), Some(14));
}

/// L1: a signal during the stock recipe: JSON gives 128+n with stock's `exit_code`; plain dies of
/// the same signal, as passthrough does.
#[test]
fn l1_a_signal_during_the_stock_recipe_is_128_plus_n() {
    for json in [true, false] {
        let t = tempdir("sig");
        exe_stub(&t, "#!/bin/sh\nexec /bin/sleep 5\n");
        let mut args = vec!["--via", "stock", "-s", "emu-1"];
        if json {
            args.push("--json");
        }
        args.push("info");
        let child = Command::new(env!("CARGO_BIN_EXE_adb2"))
            .hermetic()
            .args(&args)
            .env_remove("ADB2_JSON")
            .path_stock()
            .env("PATH", &*t)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(700));
        // SAFETY: plain kill(2) on the pid of the child this test spawned.
        unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
        let o = child.wait_with_output().unwrap();
        if json {
            // JSON mode exits 128+n and the envelope carries stock's own status (143: it died of
            // the forwarded SIGTERM).
            assert_eq!(o.status.code(), Some(143));
            let v = env_json(&o);
            assert_eq!(v["error"]["kind"], "interrupted");
            assert_eq!(v["status"], 143);
            assert_eq!(v["exit_code"], 143, "{v}");
        } else {
            // plain mode dies of the same signal, as passthrough does (cli-contract.md)
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(o.status.signal(), Some(libc::SIGTERM), "{:?}", o.status);
        }
    }
}

/// O1: stock killed by a signal adb2 did not send (OOM kill, a crash) is not an empty device:
/// the recipe stops at that call (one call, never a second run) and reports it, as `shell --json`
/// does (status 20, `exit_code` 128+n); plain mode dies as passthrough does.
#[test]
fn o1_stock_dying_of_its_own_signal_stops_the_recipe_with_a_typed_failure() {
    for (sig, name, n) in [("SEGV", "SIGSEGV", 11), ("TERM", "SIGTERM", 15)] {
        let t = tempdir("o1");
        let log = t.join("calls.log");
        exe_stub(
            &t,
            &format!("#!/bin/sh\necho x >> '{}'\nkill -{sig} $$\n", log.display()),
        );
        for req in [
            vec!["info"],
            vec!["settings", "get", "global", "k"],
            vec!["settings", "put", "global", "k=v"],
        ] {
            std::fs::remove_file(&log).ok();
            let mut a = vec!["--via", "stock", "-s", "emu-1", "--json"];
            a.extend(&req);
            let o = adb2(&a, &t, &[]);
            let v = env_json(&o);
            let code = 128 + n;
            assert_eq!(v["ok"], false, "{sig} {req:?}: {v}");
            assert_eq!(v["status"], 20, "{sig} {req:?}: {v}");
            assert_eq!(o.status.code(), Some(20), "{sig} {req:?}");
            assert_eq!(v["exit_code"], code, "{sig} {req:?}: {v}");
            // as `shell --json` for the same death: status 20 and exit_code, no `error` object
            assert!(v.get("error").is_none(), "{sig} {req:?}: {v}");
            let calls = std::fs::read_to_string(&log).unwrap();
            assert_eq!(calls.lines().count(), 1, "{sig} {req:?}: stock ran twice");
            // plain: nothing on stdout, a line on stderr, a non-zero exit; never ok
            let mut p = vec!["--via", "stock", "-s", "emu-1"];
            p.extend(&req);
            std::fs::remove_file(&log).ok();
            let o = adb2(&p, &t, &[]);
            assert!(o.stdout.is_empty(), "{sig} {req:?}: {:?}", o.stdout);
            // ends as passthrough does: core signals (SEGV) exit 128+n, others die of the signal
            {
                use std::os::unix::process::ExitStatusExt;
                if sig == "SEGV" {
                    assert_eq!(o.status.code(), Some(139), "{sig} {req:?}: {:?}", o.status);
                } else {
                    assert_eq!(o.status.signal(), Some(n), "{sig} {req:?}: {:?}", o.status);
                }
            }
            assert!(String::from_utf8_lossy(&o.stderr).contains(name));
            assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);
        }
    }
}

/// N2: plain mode with no `--timeout` hands a setup timeout to the stock recipe (as plain `shell`
/// does); only JSON mode reports status 30.
#[test]
fn n2_plain_setup_timeout_without_budget_runs_the_stock_recipe() {
    let t = tempdir("n2plain");
    stock_stub(&t, "");
    let f = Fake::start_v(vec![vec![expect(FEATURES_REQ), Step::Sleep(7000)]]);
    let port = f.addr.port().to_string();
    let (log, logs) = via_log(&t);
    let o = adb2(
        &["-P", &port, "-s", "emulator-5572", "info"],
        &t,
        &[("ADB2_VIA_LOG", &logs)],
    );
    drop(f);
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(calls(&t).len(), 13);
    assert_eq!(std::fs::read_to_string(log).unwrap(), "stock-adb\n");
}

/// R6: stock that floods past the cap is killed by adb2 itself; that is `output_limit` (14 /
/// exit 1), never "stock died of SIGKILL".
#[test]
fn r6_over_cap_stock_is_output_limit_not_died_of_sigkill() {
    let t = tempdir("r6cap");
    exe_stub(
        &t,
        "#!/bin/sh\nexec /usr/bin/yes aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
    );
    let o = adb2(
        &["--via", "stock", "-s", "emu-1", "--json", "info"],
        &t,
        &[],
    );
    let v = env_json(&o);
    assert_eq!(v["error"]["kind"], "output_limit", "{v}");
    assert_eq!(v["status"], 14, "{v}");
    let o = adb2(&["--via", "stock", "-s", "emu-1", "info"], &t, &[]);
    assert_eq!(o.status.code(), Some(1), "{:?}", o.status);
}

/// `37` of `370`: what the time limit cut must not pass for the value (#69).
#[test]
#[cfg(unix)]
fn settings_get_does_not_answer_with_a_value_the_time_limit_cut() {
    let t = tempdir("cutvalue");
    let p = t.join("adb");
    std::fs::write(
        &p,
        "#!/bin/sh\nprintf 37; (/bin/sleep 2; echo 0) & exit 0\n",
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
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
            "settings",
            "get",
            "global",
            "x",
        ],
        &t,
        &[],
    );
    assert!(start.elapsed() < std::time::Duration::from_secs(3));
    let v = env_json(&o);
    // first: a value that got through is the point
    assert_eq!(v["values"], Value::Null, "{v}");
    assert_eq!(
        (o.status.code(), &v["error"]["kind"]),
        (Some(30), &json!("timeout")),
        "{v}"
    );
}
