//! Windows primitives for passthrough: PATHEXT lookup, canonical-path identity, spawn + wait.
//!
//! Differences from Unix, all deliberate:
//! - No `exec`: adb2 spawns stock with inherited stdio, waits, and exits with the child's exit
//!   code (the full 32-bit value, not truncated to a byte).
//! - Ctrl-C and Ctrl-Break go to every process attached to the console. adb2 installs a handler
//!   that swallows them for itself while the child runs, so only stock reacts and adb2 reports
//!   whatever status stock exits with. (`SetConsoleCtrlHandler(NULL, TRUE)` is not used: that
//!   flag is inherited and would make stock ignore Ctrl-C too.)
//! - Identity is the canonical path (case and symlinks normalised). A hardlink to adb2 under
//!   another name is not detected; the depth counter still stops the loop at 5 hops.
//! - Executable means a regular file whose extension is in `%PATHEXT%`. `.exe` is spawned
//!   directly; `.cmd`/`.bat` go through `cmd.exe` and Rust refuses arguments it cannot quote
//!   safely for it (the spawn then fails with one stderr line).
//! - Arguments are re-quoted by `std::process::Command` with the MSVCRT/CommandLineToArgvW rules,
//!   so the child sees the same argv strings adb2 parsed. Stock adb sees a command line that is
//!   equivalent, not necessarily byte-identical to the one adb2 received.
//! - Unlike POSIX, an empty PATH entry is skipped, not read as the cwd.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use super::{DEPTH_ENV, fail};

pub type FileId = PathBuf;

pub fn file_id(p: &Path) -> Option<FileId> {
    let c = p.canonicalize().ok()?;
    // Windows paths are case-insensitive; canonicalize already returns the on-disk case, but
    // fold anyway so the comparison cannot depend on it.
    Some(PathBuf::from(c.to_string_lossy().to_lowercase()))
}

fn pathext() -> Vec<String> {
    let v = std::env::var("PATHEXT")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into());
    v.split(';')
        .filter(|e| e.starts_with('.') && e.len() > 1)
        .map(str::to_lowercase)
        .collect()
}

fn has_pathext(p: &OsStr) -> bool {
    let Some(ext) = Path::new(p).extension() else {
        return false;
    };
    let ext = format!(".{}", ext.to_string_lossy().to_lowercase());
    pathext().contains(&ext)
}

pub fn can_execute(p: &Path) -> bool {
    p.metadata().is_ok_and(|m| m.is_file()) && has_pathext(p.as_os_str())
}

/// A `$ADB2_STOCK_ADB` value with a separator or drive colon is a path; anything else is a name
/// looked up on PATH.
pub fn is_path_like(v: &OsStr) -> bool {
    v.to_string_lossy().contains(['/', '\\', ':'])
}

/// File names to try for `name`: itself if it already ends in a PATHEXT extension, else `name`
/// plus each PATHEXT extension in order.
pub fn candidate_names(name: &OsStr) -> Vec<OsString> {
    if has_pathext(name) {
        return vec![name.to_owned()];
    }
    pathext()
        .into_iter()
        .map(|e| {
            let mut n = name.to_owned();
            n.push(e);
            n
        })
        .collect()
}

type HandlerRoutine = unsafe extern "system" fn(u32) -> i32;

unsafe extern "system" {
    fn SetConsoleCtrlHandler(handler: Option<HandlerRoutine>, add: i32) -> i32;
}

/// Claim CTRL_C_EVENT (0) and CTRL_BREAK_EVENT (1) so the default handler (terminate adb2) does
/// not run; other events (close, logoff, shutdown) keep their default.
unsafe extern "system" fn swallow_ctrl_c(event: u32) -> i32 {
    i32::from(event == 0 || event == 1)
}

/// Spawn stock adb, wait, and exit with its exit code.
pub fn launch(stock: &Path, args: &[OsString], depth: u32) -> ExitCode {
    // SAFETY: `swallow_ctrl_c` is a valid handler routine for the whole process lifetime and only
    // reads its integer argument.
    unsafe { SetConsoleCtrlHandler(Some(swallow_ctrl_c), 1) };
    let status = Command::new(stock)
        .args(args)
        .env(DEPTH_ENV, depth.to_string())
        .status();
    match status {
        // `code()` is None only for signal termination, which Windows does not have.
        Ok(s) => std::process::exit(s.code().unwrap_or(1)),
        Err(err) => fail(format!("cannot run {}: {err}", stock.display())),
    }
}
