mod native;
mod opts;
#[cfg(unix)]
mod passthrough;
mod via;

use std::ffi::OsString;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if let Some(code) = native::try_run(&args) {
        return code;
    }
    via::note("stock-adb");
    fallback(&args)
}

/// Everything adb2 does not implement natively runs through stock adb (ADR-0002 §2).
#[cfg(unix)]
fn fallback(args: &[OsString]) -> ExitCode {
    passthrough::exec_stock(args)
}

/// Windows passthrough is ticket #16.
#[cfg(not(unix))]
fn fallback(_args: &[OsString]) -> ExitCode {
    eprintln!("adb2: passthrough is not implemented on this platform yet");
    ExitCode::from(1)
}
