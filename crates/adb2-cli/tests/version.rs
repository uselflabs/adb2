//! `adb2 --adb2-version [--json]`: who built this binary (for bug reports). Plain `--version` and
//! `version` stay stock's, so plain mode is still byte-identical to stock adb.

#[path = "support/hermetic.rs"]
mod hermetic;
use hermetic::Hermetic;
use std::process::Command;

const VER: &str = env!("CARGO_PKG_VERSION");

fn run_env(args: &[&str], env: &[(&str, &str)]) -> std::process::Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
    c.hermetic();
    c.args(args)
        .env_remove("ADB2_JSON")
        .env_remove("ADB2_TIMEOUT_MS")
        .env_remove("ANDROID_SERIAL")
        // no stock adb: any fall-through to passthrough is visible as a stock_adb error
        .env("PATH", "/nonexistent")
        .env("HOME", "/nonexistent-home") // no real SDK adb may be found (#105)
        .env_remove("ANDROID_HOME")
        .env("LOCALAPPDATA", "/nonexistent-localappdata")
        .env_remove("ANDROID_SDK_ROOT");
    for (k, v) in env {
        c.env(k, v);
    }
    c.output().unwrap()
}

fn run(args: &[&str]) -> std::process::Output {
    run_env(args, &[])
}

fn json_of(o: &std::process::Output) -> serde_json::Value {
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert!(o.stderr.is_empty());
    let s = std::str::from_utf8(&o.stdout).unwrap();
    assert_eq!(s.matches('\n').count(), 1, "{s:?}");
    serde_json::from_str(s).unwrap()
}

#[test]
fn plain_prints_one_line_with_semver_and_describe() {
    let o = run(&["--adb2-version"]);
    assert_eq!(o.status.code(), Some(0));
    let s = String::from_utf8(o.stdout).unwrap();
    assert!(s.starts_with(&format!("adb2 {VER} (")), "{s:?}");
    assert!(s.ends_with(")\n") && s.matches('\n').count() == 1, "{s:?}");
    assert!(o.stderr.is_empty());
}

#[test]
fn json_envelope_has_the_contract_fields() {
    let v = json_of(&run(&["--json", "--adb2-version"]));
    assert_eq!(v["schema"], 1);
    assert_eq!(v["op"], "adb2-version");
    assert_eq!(v["ok"], true);
    assert_eq!(v["via"], "adb2");
    assert_eq!(v["status"], 0);
    assert!(v["duration_ms"].is_u64());
    assert_eq!(v["adb2"]["version"], VER);
    assert!(!v["adb2"]["git"].as_str().unwrap().is_empty());
    assert!(v["adb2"]["target"].as_str().unwrap().contains('-'));
}

#[test]
fn it_follows_the_global_option_rules() {
    for args in [
        &["-s", "x", "--json", "--adb2-version"][..],
        &["--adb2-version", "--json"],
        &["--timeout", "500", "--json", "--adb2-version"],
        &["-P5139", "--json", "--adb2-version"],
    ] {
        assert_eq!(json_of(&run(args))["op"], "adb2-version", "{args:?}");
    }
    // `--timeout` and `-s` alone keep plain mode
    let o = run(&["--timeout", "500", "--adb2-version"]);
    assert!(String::from_utf8(o.stdout).unwrap().starts_with("adb2 "));
    // ADB2_JSON=1 turns JSON on, as everywhere else
    let v = json_of(&run_env(&["--adb2-version"], &[("ADB2_JSON", "1")]));
    assert_eq!(v["op"], "adb2-version");
}

#[test]
fn after_the_subcommand_it_belongs_to_the_command() {
    // `shell --adb2-version` runs that on the device: not intercepted (here: no stock adb, no server)
    let o = run_env(
        &["--json", "shell", "--adb2-version"],
        &[("ANDROID_ADB_SERVER_PORT", "5199")],
    );
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["op"], "shell");
}

#[cfg(unix)]
#[test]
fn under_the_name_adb_it_is_stock_identical_and_not_intercepted() {
    let d = std::env::temp_dir().join(format!("adb2-ver-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let link = d.join("adb");
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_adb2"), &link).unwrap();
    let o = Command::new(&link)
        .hermetic()
        .arg("--adb2-version")
        .env("PATH", "/nonexistent")
        .env("HOME", "/nonexistent-home") // no real SDK adb may be found (#105)
        .env_remove("ANDROID_HOME")
        .env("LOCALAPPDATA", "/nonexistent-localappdata")
        .env_remove("ANDROID_SDK_ROOT")
        .env_remove("ADB2_JSON")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&d);
    // passed to stock (absent here): the "stock adb not found" path, never our version line
    assert!(
        !String::from_utf8_lossy(&o.stdout).starts_with("adb2 "),
        "{o:?}"
    );
    assert_ne!(o.status.code(), Some(0));
}

#[test]
fn a_bad_timeout_is_a_usage_error_not_a_version() {
    for args in [
        &["--json", "--timeout", "abc", "--adb2-version"][..],
        &["--timeout", "0", "--adb2-version"],
    ] {
        let o = run(args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {o:?}");
        assert!(
            !String::from_utf8_lossy(&o.stdout).contains("0.1.0"),
            "{args:?}"
        );
    }
}

#[test]
fn a_bad_via_is_a_usage_error_not_a_version() {
    for args in [
        &["--via", "bogus", "--adb2-version"][..],
        &["--via=bogus", "--adb2-version"],
        &["--via=", "--adb2-version"],
        &["--via", "bogus", "--json", "--adb2-version"],
    ] {
        let o = run(args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {o:?}");
        assert!(
            !String::from_utf8_lossy(&o.stdout).contains("adb2 0."),
            "{args:?}"
        );
    }
    // --json: a usage envelope, not a version
    let o = run(&["--json", "--via", "bogus", "--adb2-version"]);
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    let v: serde_json::Value =
        serde_json::from_str(std::str::from_utf8(&o.stdout).unwrap().trim()).unwrap();
    assert_eq!(v["error"]["kind"], "usage", "{v}");
}

#[test]
fn a_valid_via_still_prints_the_version() {
    let plain = run(&["--adb2-version"]);
    for via in ["stock", "native", "agent"] {
        let o = run(&["--via", via, "--adb2-version"]);
        assert_eq!(o.status.code(), Some(0), "{via}: {o:?}");
        assert_eq!(o.stdout, plain.stdout, "{via}");
        assert_eq!(
            json_of(&run(&["--via", via, "--json", "--adb2-version"]))["op"],
            "adb2-version"
        );
    }
}
