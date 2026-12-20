#[cfg(any(unix, windows))]
mod passthrough;

use std::ffi::OsString;
use std::process::ExitCode;

/// Every command is passed through to stock adb for now (plain mode must equal stock, ADR-0003).
/// Native commands are matched on the raw bytes of the first argument before this fallback.
#[cfg(any(unix, windows))]
fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    passthrough::exec_stock(&args)
}

/// Other hosts have no passthrough.
#[cfg(not(any(unix, windows)))]
fn main() -> ExitCode {
    let _: Vec<OsString> = std::env::args_os().skip(1).collect();
    eprintln!("adb2: passthrough is not supported on this platform");
    ExitCode::from(1)
}
