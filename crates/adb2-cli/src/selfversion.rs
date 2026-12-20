//! `adb2 --adb2-version [--json]`: adb2's own version, for bug reports. Stock's `--version` and
//! `version` are untouched (plain mode stays byte-identical to stock adb).

use crate::opts;
use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;
use std::time::Instant;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const GIT: &str = env!("ADB2_GIT_DESCRIBE");
const TARGET: &str = env!("ADB2_TARGET");

/// `Some(exit)` when, after the global options, the command line is exactly `--adb2-version`
/// (or `--adb2-version --json`). Global options are read by the shared splitter, so `-s x`,
/// `--timeout`, `--json` and `ADB2_JSON=1` behave as for any command. Under the name `adb` it
/// never answers: there adb2 stands in for stock.
pub fn try_run(
    args: &[OsString],
    env: &dyn Fn(&str) -> Option<OsString>,
    argv0: Option<&std::ffi::OsStr>,
    started: Instant,
) -> Option<ExitCode> {
    if opts::invoked_as_adb(argv0) {
        return None;
    }
    let split = opts::split_json(args, env, argv0);
    if split.timeout_error.is_some() {
        return None; // the usual usage error (exit 2) reports it
    }
    let at = split.command?;
    let rest: Vec<&str> = split.args[at..]
        .iter()
        .map(|s| s.to_str())
        .collect::<Option<_>>()?;
    let json = match rest.as_slice() {
        ["--adb2-version"] => split.json,
        ["--adb2-version", "--json"] => true,
        _ => return None,
    };
    let line = if json {
        serde_json::json!({
            "schema": 1, "op": "adb2-version", "ok": true, "via": "adb2", "status": 0,
            "duration_ms": started.elapsed().as_millis() as u64,
            "adb2": {"version": VERSION, "git": GIT, "target": TARGET},
        })
        .to_string()
    } else {
        format!("adb2 {VERSION} ({GIT})")
    };
    let _ = writeln!(std::io::stdout(), "{line}");
    Some(ExitCode::SUCCESS)
}
