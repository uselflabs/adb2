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
        (
            "cut",
            format!("{SENTINEL} B input\n"),
            "ui_unavailable",
            14,
        ),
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
    std::fs::write(t.join("dump"), section("dump", "ERROR: could not get idle state.", 0) + &section("xml", "", 1)).unwrap();
    let o = adb2(&["-s", "emu-1", "--json", "ui", "tap", "--text", "OK"], &t);
    let v = envelope_of(&o);
    assert_eq!(v["error"]["kind"], "ui_not_idle");
    assert_eq!(v["may_have_run"], false);
    assert_eq!(input_calls(&t), Vec::<String>::new());
}
