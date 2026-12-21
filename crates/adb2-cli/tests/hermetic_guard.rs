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

/// Whole files exempt from the scan, as (repo-relative path, reason, tracking issue). Exact path
/// match only. For a file whose migration is pending; the issue must be open. A single spawn that
/// can never reach adb is marked on the spawn instead (`NO_ADB_MARK`), so the rest of its file is
/// still scanned.
const ALLOWLIST: &[(&str, &str, &str)] = &[
    // crates/adb2-cli/tests/idle_timeout.rs lands with #155: migrate it, or list it here with its
    // reason and issue, once that PR merges.
];

/// A `//` comment `guard: no-adb (<reason>)`, trailing on the spawn's own line or alone on the
/// line above it: this spawn runs neither adb2 nor adb, and says why. The marker is void when
/// "adb" appears on the spawn line after `Command::new(` and before the first `//` on that line
/// (a `//` inside a string also cuts the text short). That text may name the program; a program
/// held in a variable, on the next line, or after such a `//` is not seen, so the reason must be true.
const NO_ADB_MARK: &str = "guard: no-adb (";

/// The text of the real `//` comment on `line`, ignoring `//` inside a string literal.
fn comment_of(line: &str) -> Option<&str> {
    let (mut in_str, mut esc) = (false, false);
    let b = line.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        match (in_str, esc, c) {
            (true, true, _) => esc = false,
            (true, false, b'\\') => esc = true,
            (_, _, b'"') => in_str = !in_str,
            (false, _, b'/') if b.get(i + 1) == Some(&b'/') => return Some(&line[i + 2..]),
            _ => {}
        }
    }
    None
}

/// True when `line` carries the marker with a non-empty reason.
fn has_mark(line: &str) -> bool {
    comment_of(line)
        .and_then(|c| c.split_once(NO_ADB_MARK))
        .is_some_and(|(_, reason)| {
            reason
                .split(')')
                .next()
                .is_some_and(|r| !r.trim().is_empty())
        })
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn test_files() -> Vec<PathBuf> {
    let crates = root().join("crates");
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

/// `fn` with any of pub(..), const, async, unsafe, extern "C": where one function's spawns end.
fn is_fn(line: &str) -> bool {
    let mut t = line.trim_start();
    if let Some(r) = t.strip_prefix("pub") {
        t = r
            .strip_prefix(|c| c != '(')
            .map_or_else(|| r.split_once(')').map_or(r, |x| x.1), |_| r);
        t = t.trim_start();
    }
    for q in ["const ", "async ", "unsafe ", "extern \"C\" "] {
        t = t.strip_prefix(q).unwrap_or(t);
    }
    t.starts_with("fn ")
}

/// Spawn sites in `src` that skip the builder. Each is "line N: text".
fn violations(file: &str, src: &str) -> Vec<String> {
    violations_with(file, src, ALLOWLIST)
}

fn violations_with(file: &str, src: &str, allow: &[(&str, &str, &str)]) -> Vec<String> {
    // Windows paths use '\\'; every comparison below is on '/' names.
    let file = file.replace('\\', "/");
    let file = file.as_str();
    if file == "crates/adb2-cli/tests/support/hermetic.rs"
        || file == "crates/adb2-cli/tests/hermetic_guard.rs"
    {
        return Vec::new();
    }
    if allow.iter().any(|(f, _, _)| file == *f) {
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
        if BENIGN_PROGRAMS.iter().any(|p| arg.starts_with(p))
            || (!arg.contains("adb")
                && (has_mark(line)
                    || (i > 0
                        && lines[i - 1].trim_start().starts_with("//")
                        && has_mark(lines[i - 1]))))
        {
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
        match (rest.find(".hermetic()"), rest.rfind(".env_clear()")) {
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
        let name = p.strip_prefix(root()).unwrap().display().to_string();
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

    let again = "fn t() {\n    let mut c = Command::new(x);\n    c.env_clear().hermetic();\n    c.env_clear();\n}\n";
    assert_eq!(
        violations("a.rs", again).len(),
        1,
        "a second clear drops the pin too"
    );
    for kw in [
        "unsafe fn",
        "const fn",
        "pub unsafe fn",
        "pub(crate) const fn",
    ] {
        let src = format!(
            "fn t() {{\n    Command::new(x).output();\n}}\n{kw} u() {{\n    c.hermetic();\n}}\n"
        );
        assert_eq!(
            violations("a.rs", &src).len(),
            1,
            "{kw} is a function boundary"
        );
    }
}

#[test]
fn exemptions_are_scoped_to_one_spawn_or_one_exact_path() {
    let marked = "fn t() {\n    // guard: no-adb (runs printf)\n    Command::new(x).output();\n    Command::new(y).output();\n}\n";
    assert_eq!(
        violations("a.rs", marked).len(),
        1,
        "only the marked spawn is exempt"
    );
    let same_line = "fn t() {\n    Command::new(x).output(); // guard: no-adb (printf)\n}\n";
    assert!(violations("a.rs", same_line).is_empty());
    let bare = "fn t() {\n    Command::new(adb2_bin()).output();\n}\n";
    let allow = [("crates/adb2-core/tests/a.rs", "pending", "#1")];
    assert!(violations_with("crates/adb2-core/tests/a.rs", bare, &allow).is_empty());
    assert_eq!(
        violations_with("crates/adb2-cli/tests/a.rs", bare, &allow).len(),
        1
    );
    assert_eq!(
        violations_with("crates/adb2-core/tests/xa.rs", bare, &allow).len(),
        1
    );
    assert_eq!(violations("crates\\adb2-cli\\tests\\a.rs", bare).len(), 1);
    assert!(violations("crates\\adb2-cli\\tests\\hermetic_guard.rs", bare).is_empty());
    assert!(
        violations_with("crates\\adb2-core\\tests\\a.rs", bare, &allow).is_empty(),
        "a Windows-style name must match a '/' allowlist row"
    );
}

#[test]
fn the_no_adb_marker_is_narrow() {
    let spawn_x = "Command::new(\"/bin/sh\").output(); // guard: no-adb (printf)";
    let trailing_leak = format!("fn t() {{\n    {spawn_x}\n    Command::new(x).output();\n}}\n");
    assert_eq!(
        violations("a.rs", &trailing_leak).len(),
        1,
        "trailing marker must not leak down"
    );
    let on_adb =
        "fn t() {\n    // guard: no-adb (not really)\n    Command::new(adb2_bin()).output();\n}\n";
    assert_eq!(violations("a.rs", on_adb).len(), 1);
    let on_stock = "fn t() {\n    Command::new(\"adb\").output(); // guard: no-adb (x)\n}\n";
    assert_eq!(violations("a.rs", on_stock).len(), 1);
    let in_str = "fn t() {\n    Command::new(x).arg(\"// guard: no-adb (x)\").output();\n}\n";
    assert_eq!(
        violations("a.rs", in_str).len(),
        1,
        "a string literal is not a comment"
    );
    let no_reason = "fn t() {\n    // guard: no-adb ()\n    Command::new(x).output();\n}\n";
    assert_eq!(violations("a.rs", no_reason).len(), 1);
    let ok = "fn t() {\n    // guard: no-adb (runs printf)\n    Command::new(x).output();\n}\n";
    assert!(violations("a.rs", ok).is_empty());
    let ext =
        "fn t() {\n    Command::new(x).output();\n}\nextern \"C\" fn u() {\n    c.hermetic();\n}\n";
    assert_eq!(
        violations("a.rs", ext).len(),
        1,
        "extern \"C\" fn is a boundary"
    );
}
