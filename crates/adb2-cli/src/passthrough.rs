//! Run the stock adb for every command adb2 does not implement natively (ADR-0002 §2, ADR-0003).
//! Plain mode is a real `exec`: same argv, same environment, no extra output, stock's exit status.
//! Unix only; the Windows path is #16.
//!
//! Stock lookup:
//! - `$ADB2_STOCK_ADB` (empty = unset): a value containing a `/` is a path (relative to the cwd);
//!   a bare name takes the first executable match along PATH. Being an explicit setting, there is
//!   no silent skip: if the match is adb2 itself, adb2 refuses with one stderr line.
//! - otherwise the first `adb` on PATH that we can execute and that is not adb2 itself (same
//!   device and inode, so symlinks and hardlinks are skipped; a plain copy is a different file
//!   and is therefore a valid hop). An empty PATH entry means the cwd (POSIX).
//!
//! The exec target is always an absolute path. `ADB2_PASSTHROUGH_DEPTH` counts hops (missing or
//! garbage = 0) so a wrapper that re-runs adb2 stops at depth 5 instead of looping; stock adb
//! ignores the variable.

use std::ffi::{CString, OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const STOCK_ENV: &str = "ADB2_STOCK_ADB";
const DEPTH_ENV: &str = "ADB2_PASSTHROUGH_DEPTH";
const MAX_DEPTH: u32 = 5;

fn fail(msg: String) -> ExitCode {
    eprintln!("adb2: {msg}");
    ExitCode::from(1)
}

/// True if this process may execute the regular file `p` (what `sh` checks).
fn can_execute(p: &Path) -> bool {
    let Ok(c) = CString::new(p.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `c` is a valid NUL-terminated C string that outlives the call; `access` only reads it.
    p.metadata().is_ok_and(|m| m.is_file()) && unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0
}

fn same_file(p: &Path, me: (u64, u64)) -> bool {
    p.metadata().is_ok_and(|m| (m.dev(), m.ino()) == me)
}

/// Absolute executable candidates named `name` along PATH, in order.
fn path_candidates(name: &OsStr) -> Vec<PathBuf> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let Some(path) = std::env::var_os("PATH") else {
        return Vec::new();
    };
    std::env::split_paths(&path)
        .map(|d| if d.is_absolute() { d } else { cwd.join(d) })
        .map(|d| d.join(name))
        .filter(|c| can_execute(c))
        .collect()
}

fn depth() -> u32 {
    std::env::var(DEPTH_ENV)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// Replace this process with stock adb. Only returns on failure.
pub fn exec_stock(args: &[OsString]) -> ExitCode {
    let depth = depth();
    if depth >= MAX_DEPTH {
        let hint = if std::env::var_os(STOCK_ENV).is_some() {
            format!("check that ${STOCK_ENV} is not a wrapper that runs adb2")
        } else {
            format!("set ${STOCK_ENV} to the stock adb")
        };
        return fail(format!(
            "adb2 re-ran itself {depth} times (a wrapper or a copy of adb2 named adb on PATH?); {hint}"
        ));
    }
    let Some(me) = std::env::current_exe()
        .ok()
        .and_then(|p| p.metadata().ok())
        .map(|m| (m.dev(), m.ino()))
    else {
        return fail("cannot determine own executable".into());
    };
    let stock = match std::env::var_os(STOCK_ENV).filter(|p| !p.is_empty()) {
        Some(v) => {
            let cands = if v.as_bytes().contains(&b'/') {
                vec![std::env::current_dir().unwrap_or_default().join(&v)]
            } else {
                path_candidates(&v)
            };
            match cands.into_iter().find(|c| can_execute(c)) {
                Some(c) if same_file(&c, me) => {
                    return fail(format!(
                        "${STOCK_ENV}={} points at adb2 itself",
                        v.to_string_lossy()
                    ));
                }
                Some(c) => c,
                None => {
                    return fail(format!(
                        "${STOCK_ENV}={} is not an executable file",
                        v.to_string_lossy()
                    ));
                }
            }
        }
        None => match path_candidates(OsStr::new("adb"))
            .into_iter()
            .find(|c| !same_file(c, me))
        {
            Some(c) => c,
            None => {
                return fail(format!(
                    "stock adb not found on PATH; set ${STOCK_ENV} to its path"
                ));
            }
        },
    };
    let err = Command::new(&stock)
        .args(args)
        .env(DEPTH_ENV, (depth + 1).to_string())
        .exec();
    fail(format!("cannot exec {}: {err}", stock.display()))
}
