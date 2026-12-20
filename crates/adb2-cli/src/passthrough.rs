//! Run the stock adb for every command adb2 does not implement natively (ADR-0002 §2, ADR-0003).
//! Plain mode is a real `exec`: same argv, same environment, no extra output, stock's exit status.
//! The target is always an absolute path that is not adb2 itself, so adb2 can never exec itself.

use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const STOCK_ENV: &str = "ADB2_STOCK_ADB";
/// Backstop against loops the path checks miss (hardlinks, wrapper scripts). Stock ignores it.
const DEPTH_ENV: &str = "ADB2_PASSTHROUGH_DEPTH";

fn fail(msg: String) -> ExitCode {
    eprintln!("adb2: {msg}");
    ExitCode::from(1)
}

fn is_executable_file(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Absolute candidate paths for `name` along PATH. POSIX: an empty entry means the cwd.
fn path_candidates(name: &str) -> Vec<PathBuf> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let Some(path) = std::env::var_os("PATH") else {
        return Vec::new();
    };
    std::env::split_paths(&path)
        .map(|d| if d.is_absolute() { d } else { cwd.join(d) })
        .map(|d| d.join(name))
        .filter(|c| is_executable_file(c))
        .collect()
}

/// First candidate whose canonical path is not `me`.
fn first_not_me(cands: Vec<PathBuf>, me: &Path) -> Option<PathBuf> {
    cands
        .into_iter()
        .find(|c| c.canonicalize().is_ok_and(|real| real != me))
}

/// Replace this process with stock adb. Only returns on failure.
pub fn exec_stock(args: &[OsString]) -> ExitCode {
    if std::env::var_os(DEPTH_ENV).is_some() {
        return fail(format!(
            "passthrough loop detected ({DEPTH_ENV} already set); set ${STOCK_ENV} to the stock adb"
        ));
    }
    let Some(me) = std::env::current_exe()
        .ok()
        .and_then(|p| p.canonicalize().ok())
    else {
        return fail("cannot determine own executable path".into());
    };
    let stock = match std::env::var_os(STOCK_ENV).filter(|p| !p.is_empty()) {
        Some(v) => {
            let v = PathBuf::from(v);
            let cands = if v.components().count() > 1 || v.is_absolute() {
                vec![std::env::current_dir().unwrap_or_default().join(v)]
            } else {
                path_candidates(&v.to_string_lossy())
            };
            let first = cands.into_iter().find(|c| is_executable_file(c));
            match first {
                Some(c) if c.canonicalize().is_ok_and(|r| r != me) => Some(c),
                Some(_) => return fail(format!("${STOCK_ENV} points at adb2 itself")),
                None => None,
            }
        }
        None => first_not_me(path_candidates("adb"), &me),
    };
    let Some(stock) = stock else {
        return fail(format!(
            "stock adb not found on PATH; set ${STOCK_ENV} to its path"
        ));
    };
    let err = Command::new(&stock).args(args).env(DEPTH_ENV, "1").exec();
    fail(format!("cannot exec {}: {err}", stock.display()))
}
