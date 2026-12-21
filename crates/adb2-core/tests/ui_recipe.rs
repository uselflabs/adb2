//! The stock `uiautomator dump` recipe (`adb2_core::uidump`), judged against bytes captured from
//! stock on an Android 17 emulator (`tests/fixtures/ui/stock-dump/*`, 2026-12-21).

use adb2_core::helper::{Section, parse_sections};
use adb2_core::uidump::{RecipeError, parse_recipe, recipe_script};
use std::path::PathBuf;

fn fx(name: &str, file: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ui/stock-dump")
        .join(name)
        .join(file);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn sec(name: &str, stdout: Vec<u8>, code: i32) -> Section {
    Section {
        name: name.into(),
        stdout,
        code,
    }
}

#[test]
fn a_successful_dump_is_exactly_the_files_bytes() {
    // stock printed its marker line and wrote the file; the second section is `cat` of it
    let xml = fx("shell-file", "file.xml");
    let got = parse_recipe(&[
        sec("dump", fx("shell-file", "stdout"), 0),
        sec("xml", xml.clone(), 0),
    ])
    .unwrap();
    assert_eq!(got, xml);
    assert!(got.starts_with(b"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>"));
}

#[test]
fn stocks_idle_error_exits_0_and_is_never_a_dump() {
    // captured over shell v2: rc 0, the error on STDERR (stdout empty), the old file left in place.
    // The recipe merges stderr into the section (`2>&1`), which is what the parser then sees.
    assert_eq!(fx("idle-error", "rc"), b"0\n");
    assert_eq!(fx("idle-error", "stdout"), b"");
    let said = fx("idle-error", "stderr");
    assert_eq!(said, b"ERROR: could not get idle state.\n");
    // the recipe removed the file first, so `cat` finds nothing (status 1): no stale tree exists
    let r = parse_recipe(&[sec("dump", said.clone(), 0), sec("xml", Vec::new(), 1)]);
    assert_eq!(r, Err(RecipeError::NotIdle));
    // even if a stale file were readable, the error line wins
    let r = parse_recipe(&[
        sec("dump", said.clone(), 0),
        sec("xml", b"OLDCONTENT\n".to_vec(), 0),
    ]);
    assert_eq!(r, Err(RecipeError::NotIdle));
}

#[test]
fn a_killed_uiautomator_means_another_client_holds_the_slot() {
    // measured: stock gets rc 137 while a helper (or Appium) owns UiAutomation
    let r = parse_recipe(&[sec("dump", Vec::new(), 137), sec("xml", Vec::new(), 1)]);
    assert_eq!(r, Err(RecipeError::SlotBusy(137)));
}

#[test]
fn other_failures_are_reported_with_what_the_device_said() {
    let r = parse_recipe(&[
        sec(
            "dump",
            b"ERROR: null root node returned by UiTestAutomationBridge.\n".to_vec(),
            0,
        ),
        sec("xml", Vec::new(), 1),
    ]);
    // the same device state as the helper route's `no_root`
    assert_eq!(r, Err(RecipeError::NoRoot));
    // success text but no usable file
    let r = parse_recipe(&[
        sec("dump", fx("shell-file", "stdout"), 0),
        sec("xml", b"not xml".to_vec(), 0),
    ]);
    assert!(matches!(r, Err(RecipeError::Failed(_))));
    let r = parse_recipe(&[sec("dump", Vec::new(), 2), sec("xml", Vec::new(), 1)]);
    assert!(matches!(r, Err(RecipeError::Failed(m)) if m.contains("exited 2")));
}

#[test]
fn the_script_uses_one_fresh_file_per_call_and_removes_it() {
    let s = recipe_script("@@S@@");
    // sections come back in order and parse with the shared splitter
    let out = b"@@S@@ B dump\nUI hierchary dumped to: /x\n\n@@S@@ E dump 0\n@@S@@ B xml\n<?xml ?>\n@@S@@ E xml 0\n";
    let secs = parse_sections("@@S@@", out, &["dump", "xml"]).unwrap();
    assert_eq!(secs[1].stdout, b"<?xml ?>");
    assert!(
        s.contains("rm -f"),
        "the file is removed before the dump: {s}"
    );
    assert!(s.matches("$$").count() >= 3, "per-call file name: {s}");
    assert!(s.contains("umask 077"));
}

#[test]
fn a_null_root_is_its_own_error_as_on_the_helper_route() {
    // DumpCommand.java (android-17.0.0_r2) prints this on stderr and exits 0
    let sec = |n: &str, o: &[u8], c| Section {
        name: n.into(),
        stdout: o.to_vec(),
        code: c,
    };
    let e = parse_recipe(&[
        sec(
            "dump",
            b"ERROR: null root node returned by UiTestAutomationBridge.\n",
            0,
        ),
        sec("xml", b"", 1),
    ])
    .unwrap_err();
    assert_eq!(e, RecipeError::NoRoot);
}
