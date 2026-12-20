//! `adb2 --adb2-version [--json]`: adb2's own version, for bug reports. Stock's `--version` and
//! `version` are untouched (plain mode stays byte-identical to stock adb).

use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const GIT: &str = env!("ADB2_GIT_DESCRIBE");
const TARGET: &str = env!("ADB2_TARGET");

/// `Some(exit)` when `args` is exactly `--adb2-version` or `--json --adb2-version`.
pub fn try_run(args: &[OsString]) -> Option<ExitCode> {
    let a: Vec<&str> = args.iter().map(|s| s.to_str()).collect::<Option<_>>()?;
    let json = match a.as_slice() {
        ["--adb2-version"] => false,
        ["--json", "--adb2-version"] => true,
        _ => return None,
    };
    let line = if json {
        serde_json::json!({
            "schema": 1, "op": "adb2-version", "ok": true, "status": 0,
            "adb2": {"version": VERSION, "git": GIT, "target": TARGET},
        })
        .to_string()
    } else {
        format!("adb2 {VERSION} ({GIT})")
    };
    let _ = writeln!(std::io::stdout(), "{line}");
    Some(ExitCode::SUCCESS)
}
