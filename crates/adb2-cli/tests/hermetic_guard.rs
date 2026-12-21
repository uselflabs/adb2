//! Guard for #125: no test may spawn adb2 (or anything that can reach stock adb) without the
//! shared hermetic environment of `support/hermetic.rs`.
//!
//! Why a source scan: a spawn site that forgets to pin `ANDROID_ADB_SERVER_PORT` or to hide the
//! SDK lets stock adb autostart a server on 5037 (seen during #105, PID 36045). A runtime check
//! cannot see a test that was never routed through the builder, so this reads the sources.

use std::path::{Path, PathBuf};

/// Programs that cannot reach adb: spawning them needs no scrubbed environment. Not `/bin/sh`:
/// a shell hands its environment to whatever its script runs, which was adb2 in four tests.
const BENIGN_PROGRAMS: &[&str] = &[
    "\"true\"",
    "\"sleep\"",
    "\"pgrep\"",
    "\"rustc\"",
    "\"taskkill\"",
    "\"git\"",
];

/// Files exempt from the scan, each with a reason. Add a row only with a follow-up to remove it.
const ALLOWLIST: &[(&str, &str)] = &[
    // crates/adb2-cli/tests/idle_timeout.rs lands with #155: migrate it (or list it here with a
    // reason) once that PR merges.
    (
        "settings_plan.rs",
        "adb2-core test: /bin/sh runs a settings() shell function stub, no adb on any path",
    ),
    (
        "helper_sections.rs",
        "adb2-core test: /bin/sh runs a generated section script of printf/true commands, no adb",
    ),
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

/// `fn`, `pub fn`, `pub(crate) fn`, `async fn`: where one function's spawns end.
fn is_fn(line: &str) -> bool {
    let mut t = line.trim_start();
    if let Some(r) = t.strip_prefix("pub") {
        t = r
            .strip_prefix(|c| c != '(')
            .map_or_else(|| r.split_once(')').map_or(r, |x| x.1), |_| r);
        t = t.trim_start();
    }
    t = t.strip_prefix("async ").unwrap_or(t);
    t.starts_with("fn ")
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
            || code.contains("\"ANDROID_ADB_SERVER_PORT\", \"\"")
        {
            bad.push(format!(
                "{file}:{}: unsets or sets the default port: {}",
                i + 1,
                line.trim()
            ));
        }
        // path_stock() is the one opt-in, so the intent is visible and greppable.
        if code.contains("env_remove(\"ADB2_STOCK_ADB\")") {
            bad.push(format!(
                "{file}:{}: use .path_stock(): {}",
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
        // This spawn's builder call must appear before the next spawn or the next function, so a
        // later hermetic spawn cannot vouch for an earlier bare one.
        let rest = lines[i..]
            .iter()
            .enumerate()
            .take_while(|(j, l)| *j == 0 || (!is_fn(l) && !l.contains("Command::new(")))
            .map(|(_, l)| l.split("//").next().unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        match (rest.find(".hermetic()"), rest.find(".env_clear()")) {
            (None, _) => bad.push(format!(
                "{file}:{}: spawn without .hermetic(): {}",
                i + 1,
                line.trim()
            )),
            (Some(h), Some(c)) if c > h => bad.push(format!(
                "{file}:{}: env_clear() after .hermetic() drops the pin; clear first: {}",
                i + 1,
                line.trim()
            )),
            _ => {}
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
    assert!(violations("a.rs", "fn t() { Command::new(\"true\"); }").is_empty());
    let sh = "fn t() {\n    Command::new(\"/bin/sh\").arg(\"-c\");\n}\n";
    assert_eq!(
        violations("a.rs", sh).len(),
        1,
        "a shell inherits the runner's env"
    );
    let clear =
        "fn t() {\n    let mut c = Command::new(x);\n    c.hermetic();\n    c.env_clear();\n}\n";
    assert_eq!(violations("a.rs", clear).len(), 1);
    let clear_first =
        "fn t() {\n    let mut c = Command::new(x);\n    c.env_clear().hermetic();\n}\n";
    assert!(violations("a.rs", clear_first).is_empty());
    let later =
        "fn t() {\n    Command::new(x).output();\n    Command::new(y).hermetic().output();\n}\n";
    assert_eq!(
        violations("a.rs", later).len(),
        1,
        "a later hermetic spawn must not vouch"
    );
    let pubfn = "fn t() {\n    Command::new(x).output();\n}\npub fn u() {\n    c.hermetic();\n}\n";
    assert_eq!(violations("a.rs", pubfn).len(), 1);
    let asyncfn =
        "fn t() {\n    Command::new(x).output();\n}\nasync fn u() {\n    c.hermetic();\n}\n";
    assert_eq!(violations("a.rs", asyncfn).len(), 1);
    let empty = "fn t() { c.env(\"ANDROID_ADB_SERVER_PORT\", \"\"); }\n";
    assert_eq!(
        violations("a.rs", empty).len(),
        1,
        "an empty port means 5037"
    );
    let raw = "fn t() { c.env_remove(\"ADB2_STOCK_ADB\"); }\n";
    assert_eq!(violations("a.rs", raw).len(), 1);
}
