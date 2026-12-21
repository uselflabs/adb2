//! `adb2 --json version` and `adb2 help --json` say that adb2 is running (#100). No device: the
//! stock adb is a script that prints stock's version text. Plain `version` stays stock's bytes.
#![cfg(unix)]

#[path = "support/hermetic.rs"]
mod hermetic;
use hermetic::Hermetic;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

const STOCK_TEXT: &str = "Android Debug Bridge version 1.0.41\nVersion 37.0.0-14910828\n";

fn fake_stock(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("adb2-vj-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join("adb");
    std::fs::write(
        &p,
        format!("#!/bin/sh\nprintf '{}'\n", STOCK_TEXT.replace('\n', "\\n")),
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

fn run(args: &[&str], stock: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(args)
        .env_remove("ADB2_JSON")
        .env_remove("ADB2_TIMEOUT_MS")
        .env("ADB2_STOCK_ADB", stock)
        .env("ADB2_AGENT_DIR", "/nonexistent-agent-dir")
        .output()
        .unwrap()
}

#[test]
fn json_version_keeps_stocks_stdout_and_adds_the_adb2_object() {
    let stock = fake_stock("v");
    let o = run(&["--json", "version"], &stock);
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["op"], "version");
    assert_eq!(v["stdout"], STOCK_TEXT);
    assert_eq!(v["adb2"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(!v["adb2"]["git"].as_str().unwrap().is_empty());
    assert_eq!(v["adb2"]["agents"], serde_json::json!([]));
}

#[test]
fn json_version_lists_the_agent_files_next_to_it() {
    let stock = fake_stock("a");
    let dir = stock.parent().unwrap().join("agents");
    std::fs::create_dir_all(&dir).unwrap();
    for n in [
        "adb2-agent-x86_64-linux-android",
        "adb2-agent-aarch64-linux-android",
        "other",
    ] {
        std::fs::write(dir.join(n), b"").unwrap();
    }
    let o = Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(["--json", "version"])
        .env("ADB2_STOCK_ADB", &stock)
        .env("ADB2_AGENT_DIR", &dir)
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(
        v["adb2"]["agents"],
        serde_json::json!(["aarch64-linux-android", "x86_64-linux-android"])
    );
}

#[test]
fn help_json_has_adb2_version() {
    let stock = fake_stock("h");
    let o = run(&["help", "--json"], &stock);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["adb2_version"], env!("CARGO_PKG_VERSION"));
}

#[test]
fn plain_version_and_dash_dash_version_are_stocks_bytes() {
    let stock = fake_stock("p");
    for args in [&["version"][..], &["--version"][..]] {
        let o = run(args, &stock);
        assert_eq!(o.status.code(), Some(0));
        assert_eq!(String::from_utf8_lossy(&o.stdout), STOCK_TEXT, "{args:?}");
        assert!(o.stderr.is_empty());
    }
}

#[test]
fn json_version_names_the_stock_adb_and_the_candidate_that_won() {
    let stock = fake_stock("s");
    let v: serde_json::Value =
        serde_json::from_slice(&run(&["--json", "version"], &stock).stdout).unwrap();
    assert_eq!(v["adb2"]["stock"]["via"], "env");
    assert_eq!(v["adb2"]["stock"]["path"], stock.to_str().unwrap());

    // no env var, empty PATH: the SDK root wins
    let sdk = stock.parent().unwrap().join("sdk");
    std::fs::create_dir_all(sdk.join("platform-tools")).unwrap();
    std::fs::copy(&stock, sdk.join("platform-tools/adb")).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(["--json", "version"])
        .path_stock()
        .env("PATH", "/nonexistent")
        .env("ANDROID_HOME", &sdk)
        .env_remove("ANDROID_SDK_ROOT")
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["adb2"]["stock"]["via"], "android_home", "{v}");
    assert!(
        v["adb2"]["stock"]["path"]
            .as_str()
            .unwrap()
            .ends_with("platform-tools/adb")
    );
}

#[test]
fn json_version_without_stock_reports_it_inside_a_typed_error() {
    let empty = std::env::temp_dir().join(format!("adb2-vj-{}-none", std::process::id()));
    std::fs::create_dir_all(&empty).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(["--json", "version"])
        .path_stock()
        .env("PATH", "/nonexistent")
        .env("HOME", &empty)
        .env_remove("ANDROID_HOME")
        .env_remove("ANDROID_SDK_ROOT")
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["kind"], "stock_adb");
    assert_eq!(v["adb2"]["stock"]["path"], serde_json::Value::Null);
    assert!(
        v["adb2"]["stock"]["error"]
            .as_str()
            .unwrap()
            .contains("not found")
    );
    assert_eq!(v["adb2"]["version"], env!("CARGO_PKG_VERSION"));
}

// ---- review fixes: `stock` describes the adb that ran; `via`; every version envelope ----

use std::path::{Path, PathBuf};

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("adb2-vj-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn script(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// adb2 with a cleared environment: only the hermetic pins and what the test names. The clear
/// comes first because it would wipe the pins; stock is found on the test's PATH.
fn bare(args: &[&str], env: &[(&str, &str)]) -> serde_json::Value {
    let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
    c.env_clear().hermetic().path_stock();
    c.args(args).env("ADB2_AGENT_DIR", "/nonexistent-agent-dir");
    for (k, v) in env {
        c.env(k, v);
    }
    let o = c.output().unwrap();
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {o:?}"))
}

#[test]
fn stock_is_the_adb_that_ran_even_if_it_removes_itself() {
    let d = scratch("selfrm");
    script(&d.join("t/adb"), "/bin/rm -f \"$0\"\necho ran-t");
    script(&d.join("p2/adb"), "echo ran-p2");
    let path = format!("{}:{}", d.join("t").display(), d.join("p2").display());
    let v = bare(&["--json", "version"], &[("PATH", &path)]);
    assert_eq!(v["stdout"], "ran-t\n");
    assert_eq!(
        v["adb2"]["stock"]["path"],
        d.join("t/adb").to_str().unwrap(),
        "{v}"
    );
    assert_eq!(v["adb2"]["stock"]["via"], "path");
    assert!(v["adb2"]["stock"].get("error").is_none());
}

#[test]
fn stock_is_null_when_nothing_ran_because_of_the_depth_guard() {
    let d = scratch("depth");
    script(&d.join("p/adb"), "echo hi");
    let v = bare(
        &["--json", "version"],
        &[
            ("PATH", d.join("p").to_str().unwrap()),
            ("ADB2_PASSTHROUGH_DEPTH", "5"),
        ],
    );
    assert_eq!(v["error"]["kind"], "stock_adb");
    assert_eq!(v["adb2"]["stock"]["path"], serde_json::Value::Null, "{v}");
    assert_eq!(v["adb2"]["stock"]["via"], serde_json::Value::Null);
    assert!(v["adb2"]["stock"]["error"].is_string());
}

#[test]
fn a_symlink_to_adb2_on_path_is_skipped_not_reported() {
    let d = scratch("selfskip");
    std::fs::create_dir_all(d.join("a")).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_adb2"), d.join("a/adb")).unwrap();
    // alone: nothing to run, and ok is false
    let v = bare(
        &["--json", "version"],
        &[("PATH", d.join("a").to_str().unwrap())],
    );
    assert_eq!(v["ok"], false, "{v}");
    assert_eq!(v["adb2"]["stock"]["path"], serde_json::Value::Null);
    // before a real adb: the real one is named
    script(&d.join("b/adb"), "echo real");
    let path = format!("{}:{}", d.join("a").display(), d.join("b").display());
    let v = bare(&["--json", "version"], &[("PATH", &path)]);
    assert_eq!(v["stdout"], "real\n");
    assert_eq!(
        v["adb2"]["stock"]["path"],
        d.join("b/adb").to_str().unwrap()
    );
}

#[test]
fn via_names_each_candidate() {
    let d = scratch("via");
    script(&d.join("p/adb"), "echo p");
    let v = bare(
        &["--json", "version"],
        &[("PATH", d.join("p").to_str().unwrap())],
    );
    assert_eq!(v["adb2"]["stock"]["via"], "path");

    script(&d.join("root/platform-tools/adb"), "echo r");
    let v = bare(
        &["--json", "version"],
        &[
            ("PATH", "/nonexistent"),
            ("ANDROID_SDK_ROOT", d.join("root").to_str().unwrap()),
        ],
    );
    assert_eq!(v["adb2"]["stock"]["via"], "android_sdk_root", "{v}");

    let sdk = if cfg!(target_os = "macos") {
        "Library/Android/sdk"
    } else {
        "Android/Sdk"
    };
    script(
        &d.join("home").join(sdk).join("platform-tools/adb"),
        "echo h",
    );
    let v = bare(
        &["--json", "version"],
        &[
            ("PATH", "/nonexistent"),
            ("HOME", d.join("home").to_str().unwrap()),
        ],
    );
    assert_eq!(v["adb2"]["stock"]["via"], "default_sdk", "{v}");
    assert_eq!(v["stdout"], "h\n");
}

#[test]
fn every_version_envelope_carries_adb2() {
    let d = scratch("every");
    // --version form
    script(&d.join("ok/adb"), "echo v");
    let ok = d.join("ok").to_str().unwrap().to_string();
    let v = bare(&["--json", "--version"], &[("PATH", &ok)]);
    assert_eq!(v["op"], "--version");
    assert_eq!(v["adb2"]["version"], env!("CARGO_PKG_VERSION"));
    // timeout
    script(&d.join("slow/adb"), "/bin/sleep 5");
    let v = bare(
        &["--json", "--timeout", "300", "version"],
        &[("PATH", d.join("slow").to_str().unwrap())],
    );
    assert_eq!(v["error"]["kind"], "timeout", "{v}");
    assert_eq!(
        v["adb2"]["stock"]["path"],
        d.join("slow/adb").to_str().unwrap()
    );
    // over the output cap
    script(
        &d.join("big/adb"),
        "echo 0123456789012345678901234567890123456789",
    );
    let v = bare(
        &["--json", "version"],
        &[
            ("PATH", d.join("big").to_str().unwrap()),
            ("ADB2_MAX_OUTPUT_BYTES", "5"),
        ],
    );
    assert_eq!(v["error"]["kind"], "output_limit", "{v}");
    assert!(v["adb2"]["version"].is_string());
    // stock's device-selection error text, classified
    script(
        &d.join("nodev/adb"),
        "echo 'adb: no devices/emulators found' >&2\nexit 1",
    );
    let v = bare(
        &["--json", "version"],
        &[("PATH", d.join("nodev").to_str().unwrap())],
    );
    assert_eq!(v["ok"], false);
    assert!(v["adb2"]["version"].is_string(), "{v}");
    assert_eq!(v["adb2"]["stock"]["via"], "path");
    // exit non-zero without a classified error
    script(&d.join("bad/adb"), "echo boom >&2\nexit 3");
    let v = bare(
        &["--json", "version"],
        &[("PATH", d.join("bad").to_str().unwrap())],
    );
    assert_eq!(v["exit_code"], 3);
    assert!(v["adb2"]["version"].is_string(), "{v}");
}

#[test]
fn agents_lists_only_regular_usable_triples() {
    let d = scratch("agents");
    let a = d.join("agents");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::write(a.join("adb2-agent-aarch64-linux-android"), b"x").unwrap();
    std::fs::create_dir(a.join("adb2-agent-x86_64-linux-android")).unwrap(); // a directory
    std::fs::write(a.join("adb2-agent-"), b"x").unwrap();
    std::fs::write(a.join("adb2-agent-aarch64-linux-android.bak"), b"x").unwrap();
    std::fs::write(a.join("adb2-agent-riscv64-linux-android"), b"x").unwrap(); // serve cannot use it
    script(&d.join("p/adb"), "echo v");
    let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
    c.hermetic();
    c.args(["--json", "version"])
        .env("ADB2_STOCK_ADB", d.join("p/adb"))
        .env("ADB2_AGENT_DIR", &a);
    let v: serde_json::Value = serde_json::from_slice(&c.output().unwrap().stdout).unwrap();
    assert_eq!(
        v["adb2"]["agents"],
        serde_json::json!(["aarch64-linux-android"])
    );
}

#[test]
fn agents_covers_every_abi_the_deployer_supports() {
    let d = scratch("abis");
    let a = d.join("agents");
    std::fs::create_dir_all(&a).unwrap();
    let mut want: Vec<&str> = Vec::new();
    for abi in adb2_core::agent::SUPPORTED_ABIS {
        let t = adb2_core::agent::rust_triple_for_abi(abi).expect("every listed ABI maps");
        std::fs::write(a.join(format!("adb2-agent-{t}")), b"x").unwrap();
        want.push(t);
    }
    want.sort();
    script(&d.join("p/adb"), "echo v");
    let o = Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(["--json", "version"])
        .env("ADB2_STOCK_ADB", d.join("p/adb"))
        .env("ADB2_AGENT_DIR", &a)
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["adb2"]["agents"], serde_json::json!(want));
}

/// #144: ops that never select a transport carry no `serial`, even with `-s` / `ANDROID_SERIAL`
/// set; ops that select a device keep it. Passthrough through a fake stock, no device. The server
/// port is private and has no server, so nothing dials 5037.
/// A port nothing listens on: bind an ephemeral one and drop it.
fn closed_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn run_env(args: &[&str], stock: &std::path::Path, serial_env: Option<&str>) -> serde_json::Value {
    let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
    c.hermetic();
    c.args(args)
        .env_remove("ADB2_JSON")
        .env_remove("ADB2_TIMEOUT_MS")
        .env_remove("ANDROID_SERIAL")
        .env_remove("ADB_SERVER_SOCKET")
        .env("ANDROID_ADB_SERVER_PORT", closed_port().to_string())
        .env("ADB2_STOCK_ADB", stock)
        .env("ADB2_AGENT_DIR", "/nonexistent-agent-dir");
    if let Some(s) = serial_env {
        c.env("ANDROID_SERIAL", s);
    }
    serde_json::from_slice(&c.output().unwrap().stdout).unwrap()
}

/// One case per `is_host_only` entry (op words as stock spells them).
const HOST_ONLY: &[&[&str]] = &[
    &["version"],
    &["--version"],
    &["help", "foo"],
    &["--help"],
    &["/?"],
    &["devices"],
    &["start-server"],
    &["kill-server"],
    &["connect", "127.0.0.1:1"],
    &["disconnect"],
    &["pair", "127.0.0.1:1", "123456"],
    &["mdns", "check"],
    &["keygen", "/nonexistent/k"],
    &["pubkey", "/nonexistent/k"],
    &["host-features"],
    &["server-status"],
    &["inc-server", "3", "4"],
    &["reconnect", "offline"],
    &["forward", "--list"],
    &[],
];

#[test]
fn host_only_ops_carry_no_serial_in_json() {
    let stock = fake_stock("h");
    for ops in HOST_ONLY {
        let mut a = vec!["--json", "-s", "emu-1"];
        a.extend_from_slice(ops);
        let v = run_env(&a, &stock, None);
        assert!(v.get("serial").is_none(), "-s {ops:?}: {v}");
        let mut a = vec!["--json"];
        a.extend_from_slice(ops);
        let v = run_env(&a, &stock, Some("emu-2"));
        assert!(v.get("serial").is_none(), "ANDROID_SERIAL {ops:?}: {v}");
    }
}

#[test]
fn device_ops_keep_serial_in_json() {
    let stock = fake_stock("d");
    for (ops, op) in [
        (&["get-state"][..], "get-state"),
        (&["install", "a.apk"], "install"),
        (&["reconnect"], "reconnect"),
        (&["reconnect", "device"], "reconnect"),
        (&["attach"], "attach"),
        (&["transport-id"], "transport-id"),
        (&["forward", "--remove-all"], "forward"),
        (&["forward", "tcp:1", "tcp:2"], "forward"),
        (&["reverse", "--list"], "reverse"),
    ] {
        let mut a = vec!["--json", "-s", "emu-1"];
        a.extend_from_slice(ops);
        let v = run_env(&a, &stock, None);
        assert_eq!(v["op"], op, "{v}");
        assert_eq!(v["serial"], "emu-1", "-s {ops:?}: {v}");
        let mut a = vec!["--json"];
        a.extend_from_slice(ops);
        let v = run_env(&a, &stock, Some("emu-2"));
        assert_eq!(v["serial"], "emu-2", "ANDROID_SERIAL {ops:?}: {v}");
    }
}
