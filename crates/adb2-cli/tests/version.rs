//! `adb2 --adb2-version [--json]`: who built this binary (for bug reports). Plain `--version` and
//! `version` stay stock's, so plain mode is still byte-identical to stock adb.

use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_adb2"))
        .args(args)
        .env_remove("ADB2_JSON")
        .output()
        .unwrap()
}

#[test]
fn plain_prints_one_line_with_semver_and_describe() {
    let o = run(&["--adb2-version"]);
    assert_eq!(o.status.code(), Some(0));
    let s = String::from_utf8(o.stdout).unwrap();
    assert!(s.starts_with("adb2 0.0.1 ("), "{s:?}");
    assert!(s.ends_with(")\n") && s.matches('\n').count() == 1, "{s:?}");
    assert!(o.stderr.is_empty());
}

#[test]
fn json_envelope_has_version_git_and_target() {
    let o = run(&["--json", "--adb2-version"]);
    assert_eq!(o.status.code(), Some(0));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["schema"], 1);
    assert_eq!(v["op"], "adb2-version");
    assert_eq!(v["ok"], true);
    assert_eq!(v["status"], 0);
    assert_eq!(v["adb2"]["version"], "0.0.1");
    assert!(!v["adb2"]["git"].as_str().unwrap().is_empty());
    assert!(v["adb2"]["target"].as_str().unwrap().contains('-'));
    assert!(o.stderr.is_empty());
}
