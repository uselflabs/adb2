//! Unix primitives for passthrough: `access(2)`, (dev, inode) identity, real `exec`.

use std::ffi::{CString, OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode};

use super::{DEPTH_ENV, fail};

/// An empty PATH entry means the cwd (POSIX).
pub const EMPTY_PATH_ENTRY_IS_CWD: bool = true;

/// Same device and inode: symlinks and hardlinks to adb2 match, a plain copy does not (and is
/// therefore a valid hop).
pub type FileId = (u64, u64);

pub fn file_id(p: &Path) -> Option<FileId> {
    p.metadata().ok().map(|m| (m.dev(), m.ino()))
}

/// True if this process may execute the regular file `p` (what `sh` checks).
pub fn can_execute(p: &Path) -> bool {
    let Ok(c) = CString::new(p.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `c` is a valid NUL-terminated C string that outlives the call; `access` only reads it.
    p.metadata().is_ok_and(|m| m.is_file()) && unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0
}

/// A `$ADB2_STOCK_ADB` value with a `/` is a path; anything else is a name looked up on PATH.
pub fn is_path_like(v: &OsStr) -> bool {
    v.as_bytes().contains(&b'/')
}

/// File names to try for `name` inside one directory: exactly `name`.
pub fn candidate_names(name: &OsStr) -> Vec<OsString> {
    vec![name.to_owned()]
}

/// Replace this process with stock adb. Only returns on failure.
pub fn launch(stock: &Path, args: &[OsString], depth: u32) -> ExitCode {
    let err = Command::new(stock)
        .args(args)
        .env(DEPTH_ENV, depth.to_string())
        .exec();
    fail(format!("cannot exec {}: {err}", stock.display()))
}
