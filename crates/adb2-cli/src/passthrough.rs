//! Run the stock adb for every command adb2 does not implement natively (ADR-0002 §2, ADR-0003).
//! Plain mode: same argv, same environment, no extra output, stock's exit status. On Unix that is
//! a real `exec`; on Windows there is no `exec`, so adb2 spawns stock with inherited stdio, waits,
//! and exits with the child's exit code (see `passthrough/windows.rs`).
//!
//! Lookup and recursion guard are shared by both hosts; only the platform primitives in `sys`
//! differ (executable test, file identity, PATH candidates, launch).
//!
//! Stock lookup:
//! - `$ADB2_STOCK_ADB` (empty = unset): a value that looks like a path (`sys::is_path_like`) is
//!   taken relative to the cwd; a bare name takes the first executable match along PATH. Being an
//!   explicit setting, there is no silent skip: if the match is adb2 itself, adb2 refuses with
//!   one stderr line.
//! - otherwise the first `adb` on PATH that we can execute and that is not adb2 itself (see
//!   `sys::file_id`). An empty PATH entry means the cwd (POSIX; skipped on Windows, see
//!   `passthrough/windows.rs`).
//!
//! The launch target is always an absolute path. `ADB2_PASSTHROUGH_DEPTH` counts hops (missing or
//! garbage = 0) so a wrapper that re-runs adb2 stops at depth 5 instead of looping; stock adb
//! ignores the variable.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[cfg(unix)]
#[path = "passthrough/unix.rs"]
mod sys;
#[cfg(windows)]
#[path = "passthrough/windows.rs"]
mod sys;

const STOCK_ENV: &str = "ADB2_STOCK_ADB";
const DEPTH_ENV: &str = "ADB2_PASSTHROUGH_DEPTH";
const MAX_DEPTH: u32 = 5;

fn fail(msg: String) -> ExitCode {
    eprintln!("adb2: {msg}");
    ExitCode::from(1)
}

/// Absolute executable candidates named `name` along PATH, in order.
fn path_candidates(name: &OsStr) -> Vec<PathBuf> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let Some(path) = std::env::var_os("PATH") else {
        return Vec::new();
    };
    std::env::split_paths(&path)
        .filter(|d| sys::EMPTY_PATH_ENTRY_IS_CWD || !d.as_os_str().is_empty())
        .map(|d| if d.is_absolute() { d } else { cwd.join(d) })
        .flat_map(|d| {
            sys::candidate_names(name)
                .into_iter()
                .map(move |n| d.join(n))
        })
        .filter(|c| sys::can_execute(c))
        .collect()
}

fn depth() -> u32 {
    std::env::var(DEPTH_ENV)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// `me` is None if adb2 cannot identify its own executable; then only the depth counter guards.
fn same_file(p: &Path, me: &Option<sys::FileId>) -> bool {
    me.is_some() && sys::file_id(p) == *me
}

/// Find the stock adb, or the one-line reason there is none.
fn resolve_stock(me: &Option<sys::FileId>) -> Result<PathBuf, String> {
    match std::env::var_os(STOCK_ENV).filter(|p| !p.is_empty()) {
        Some(v) => {
            let cands = if sys::is_path_like(&v) {
                let p = std::env::current_dir().unwrap_or_default().join(&v);
                sys::candidate_names(p.as_os_str())
                    .into_iter()
                    .map(PathBuf::from)
                    .collect()
            } else {
                path_candidates(&v)
            };
            match cands.into_iter().find(|c| sys::can_execute(c)) {
                Some(c) if same_file(&c, me) => Err(format!(
                    "${STOCK_ENV}={} points at adb2 itself",
                    v.to_string_lossy()
                )),
                Some(c) => Ok(c),
                None => Err(format!(
                    "${STOCK_ENV}={} is not an executable file",
                    v.to_string_lossy()
                )),
            }
        }
        None => path_candidates(OsStr::new("adb"))
            .into_iter()
            .find(|c| !same_file(c, me))
            .ok_or_else(|| format!("stock adb not found on PATH; set ${STOCK_ENV} to its path")),
    }
}

/// Hand over to stock adb. Unix: replaces this process, only returns on failure. Windows: runs
/// stock to completion and exits with its code.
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
    let me = std::env::current_exe().ok().and_then(|p| sys::file_id(&p));
    match resolve_stock(&me) {
        Ok(stock) => sys::launch(&stock, args, depth + 1),
        Err(msg) => fail(msg),
    }
}
