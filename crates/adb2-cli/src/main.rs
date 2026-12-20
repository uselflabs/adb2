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
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if let Some(code) = serve::try_run(&args) {
        return code;
    }
    let argv0 = std::env::args_os().next();
    let split = opts::split_json(&args, &|k| std::env::var_os(k), argv0.as_deref());
    if split.json {
        return json_run::run(&split);
    }
    if let Some(code) = native::try_run(&split.args) {
        return code;
    }
    via::note("stock-adb");
    fallback(&split.args)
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
