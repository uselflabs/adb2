//! Guard for #125: no test may spawn adb2 (or anything that can reach stock adb) without the
//! shared hermetic environment of `support/hermetic.rs`.
//!
//! Why a source scan: a spawn site that forgets to pin `ANDROID_ADB_SERVER_PORT` or to hide the
//! SDK lets stock adb autostart a server on 5037 (seen during #105, PID 36045). A runtime check
//! cannot see a test that was never routed through the builder, so this reads the sources.

use std::path::{Path, PathBuf};

/// Programs that cannot reach adb: spawning them needs no scrubbed environment.
const BENIGN_PROGRAMS: &[&str] = &[
    "\"/bin/sh\"",
    "\"true\"",
    "\"sleep\"",
    "\"pgrep\"",
    "\"rustc\"",
    "\"taskkill\"",
    "\"git\"",
];

/// Files exempt from the scan, each with a reason. Add a row only with a follow-up to remove it.
const ALLOWLIST: &[(&str, &str)] = &[
    // (file name, reason): none today. crates/adb2-cli/tests/idle_timeout.rs lands with #155 and
    // is to be migrated (or listed here) once that PR merges.
];

fn test_files() -> Vec<PathBuf> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut out = Vec::new();
    for krate in std::fs::read_dir(crates).unwrap() {
        let tests = krate.unwrap().path().join("tests");
        let Ok(rd) = std::fs::read_dir(&tests) else {
            continue;
        };
        for f in rd {
            let p = f.unwrap().path();
            if p.extension().is_some_and(|e| e == "rs") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// Spawn sites in `src` that skip the builder. Each is "line N: text".
fn violations(file: &str, src: &str) -> Vec<String> {
    if file.ends_with("hermetic.rs") || file.ends_with("hermetic_guard.rs") {
        return Vec::new();
    }
    if ALLOWLIST.iter().any(|(f, _)| file.ends_with(f)) {
        return Vec::new();
    }
    let mut bad = Vec::new();
    let lines: Vec<&str> = src.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let code = line.split("//").next().unwrap();
        if code.contains("env_remove(\"ANDROID_ADB_SERVER_PORT\")")
            || code.contains("\"ANDROID_ADB_SERVER_PORT\", \"5037\"")
        {
            bad.push(format!(
                "{file}:{}: unsets or sets the default port: {}",
                i + 1,
                line.trim()
            ));
        }
        let Some(at) = code.find("Command::new(") else {
            continue;
        };
        let arg = &code[at + "Command::new(".len()..];
        if BENIGN_PROGRAMS.iter().any(|p| arg.starts_with(p)) {
            continue;
        }
        // The builder call must appear before the next function starts.
        let rest = lines[i..]
            .iter()
            .enumerate()
            .take_while(|(j, l)| *j == 0 || !l.trim_start().starts_with("fn "))
            .map(|(_, l)| *l)
            .collect::<Vec<_>>()
            .join("\n");
        if !rest.contains(".hermetic()") {
            bad.push(format!(
                "{file}:{}: spawn without .hermetic(): {}",
                i + 1,
                line.trim()
            ));
        }
    }
    bad
}

#[test]
fn every_spawn_goes_through_the_hermetic_env() {
    let mut bad = Vec::new();
    for p in test_files() {
        let name = p.display().to_string();
        bad.extend(violations(&name, &std::fs::read_to_string(&p).unwrap()));
    }
    assert!(
        bad.is_empty(),
        "spawn sites outside support/hermetic.rs:\n{}",
        bad.join("\n")
    );
}

#[test]
fn scanner_flags_a_bare_spawn_and_accepts_a_hermetic_one() {
    let bare = "fn t() {\n    let o = Command::new(adb2_bin()).args([\"x\"]).output();\n}\n";
    assert_eq!(violations("a.rs", bare).len(), 1);
    let ok = "fn t() {\n    let mut c = Command::new(adb2_bin());\n    c.hermetic();\n}\n";
    assert!(violations("a.rs", ok).is_empty());
    let unset = "fn t() { c.env_remove(\"ANDROID_ADB_SERVER_PORT\"); }\n";
    assert_eq!(violations("a.rs", unset).len(), 1);
    assert!(violations("a.rs", "fn t() { Command::new(\"/bin/sh\"); }").is_empty());
}
