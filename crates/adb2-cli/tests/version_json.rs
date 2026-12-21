//! `adb2 --json version` and `adb2 help --json` say that adb2 is running (#100). No device: the
//! stock adb is a script that prints stock's version text. Plain `version` stays stock's bytes.
#![cfg(unix)]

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
        .args(["--json", "version"])
        .env_remove("ADB2_STOCK_ADB")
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
        .args(["--json", "version"])
        .env_remove("ADB2_STOCK_ADB")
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
