//! Run the stock adb for every command adb2 does not implement natively (ADR-0002 §2, ADR-0003).
//! Plain mode is a real `exec`: same argv, same environment, no extra output, stock's exit status.

use std::ffi::{OsStr, OsString};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const STOCK_ENV: &str = "ADB2_STOCK_ADB";

/// `$ADB2_STOCK_ADB`, else the first `adb` on PATH that is not this executable (recursion guard).
fn find_stock_adb() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(STOCK_ENV).filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let me = std::env::current_exe().ok()?.canonicalize().ok()?;
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join("adb"))
        .filter(|c| is_executable_file(c))
        .find(|c| c.canonicalize().is_ok_and(|real| real != me))
}

fn is_executable_file(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Replace this process with stock adb. Only returns on failure.
pub fn exec_stock(args: &[OsString]) -> ExitCode {
    let Some(stock) = find_stock_adb() else {
        eprintln!("adb2: stock adb not found on PATH; set ${STOCK_ENV} to its path");
        return ExitCode::from(1);
    };
    let err = Command::new(&stock)
        .args(args.iter().map(OsString::as_os_str).map(OsStr::new))
        .exec();
    eprintln!("adb2: cannot exec {}: {err}", stock.display());
    ExitCode::from(1)
}
