mod budget;
mod json;
mod json_run;
mod native;
mod opts;
#[cfg(any(unix, windows))]
mod passthrough;
mod refuse;
mod rpc;
mod serve;
mod via;

use std::ffi::OsString;
use std::process::ExitCode;

fn main() -> ExitCode {
    let started = std::time::Instant::now();
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if let Some(code) = serve::try_run(&args) {
        return code;
    }
    let argv0 = std::env::args_os().next();
    let split = opts::split_json(&args, &|k| std::env::var_os(k), argv0.as_deref());
    let mut budget = split.timeout_ms.map(|ms| budget::Budget::new(ms, started));
    if split.timeout_from_env && !split.json && unbounded_plan(&split) {
        // ADB2_TIMEOUT_MS must not cut `shell` on a tty, `logcat`, `server nodaemon`...: only the
        // explicit flag does
        budget = None;
    }
    if split.json {
        return json_run::run(&split, budget);
    }
    if let Some(e) = &split.timeout_error {
        eprintln!("adb2: {e}");
        return ExitCode::from(2);
    }
    if let Some(code) = native::try_run(&split.args, budget) {
        return code;
    }
    via::note("stock-adb");
    match budget {
        // stock gets what is left of the budget; without --timeout the process is replaced
        #[cfg(any(unix, windows))]
        Some(b) => passthrough::run_bounded(&split.args, b),
        _ => fallback(&split.args),
    }
}

/// Everything adb2 does not implement natively runs through stock adb (ADR-0002 §2, ADR-0003).
#[cfg(any(unix, windows))]
fn fallback(args: &[OsString]) -> ExitCode {
    passthrough::exec_stock(args)
}

/// Other hosts have no passthrough.
#[cfg(not(any(unix, windows)))]
fn fallback(_args: &[OsString]) -> ExitCode {
    eprintln!("adb2: passthrough is not supported on this platform");
    ExitCode::from(1)
}

/// True for what `--json` refuses as unbounded or interactive (and the server modes).
fn unbounded_plan(split: &opts::Split) -> bool {
    if split.server_mode {
        return true;
    }
    let Some(i) = split.command else { return false };
    let word = split.args[i].to_string_lossy();
    let rest: Vec<String> = split.args[i + 1..]
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    refuse::refusal(&word, &rest).is_some()
}
