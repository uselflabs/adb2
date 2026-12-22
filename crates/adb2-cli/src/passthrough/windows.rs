//! Windows primitives for passthrough: PATHEXT lookup, canonical-path identity, spawn + wait.
//!
//! Differences from Unix, all deliberate:
//! - No `exec`: adb2 spawns stock with inherited stdio, waits, and exits with the child's exit
//!   code (the full 32-bit value, not truncated to a byte).
//! - Ctrl-C and Ctrl-Break go to every process attached to the console. adb2 installs a handler
//!   that swallows them for itself while the child runs, so only stock reacts and adb2 reports
//!   whatever status stock exits with. (`SetConsoleCtrlHandler(NULL, TRUE)` is not used: that
//!   flag is inherited and would make stock ignore Ctrl-C too.)
//! - Identity is volume serial number + file index (`GetFileInformationByHandle`), so case,
//!   `.\\` segments, 8.3 names, symlinks and hardlinks to adb2 all match.
//! - Executable means a regular file whose extension is one of `.exe .com .bat .cmd` and is
//!   listed in `%PATHEXT%` (CreateProcess cannot start `.vbs`, `.js`, ...). `.exe` is spawned
//!   directly; `.cmd`/`.bat` go through `cmd.exe` and Rust refuses arguments it cannot quote
//!   safely for it (the spawn then fails with one stderr line).
//! - adb2 does not search the cwd first (unlike `cmd` and `where`): only PATH entries.
//! - Stock runs inside a Job Object with kill-on-close, so killing adb2 also ends stock and the
//!   caller's pipes close (no hang). `SILENT_BREAKAWAY_OK` makes stock's own children start
//!   outside the job: stock starts its server with `DETACHED_PROCESS` and no breakaway
//!   (adb.cpp), and that server must outlive adb2. Limitation: a `.cmd`/`.bat` stock leaves only
//!   `cmd.exe` in the job; the real `adb.exe` it starts breaks away and is not killed with adb2.
//!   The real stock is an `.exe`, so this matters only for wrapper scripts. Job membership is
//!   inherited at creation, so the spawn-to-assign gap only matters if adb2 itself dies inside
//!   it (stock would then be unguarded). `CREATE_SUSPENDED` would close the gap but is not
//!   reachable from stable `std::process::Command`. If the job cannot be created or assigned
//!   (adb2 already in a restrictive job), stock runs unguarded.
//! - Stdio handles: adb2 clears HANDLE_FLAG_INHERIT on its own std handles before spawning.
//!   `Command` hands stock *duplicates* of them, but the originals stay inheritable and, since
//!   `CreateProcess` runs with inherit=TRUE, would also flow into stock. Stock clears inherit only
//!   on the handle `GetStdHandle` returns (adb.cpp `_try_make_handle_noninheritable`) and then
//!   starts its server with bInheritHandles=TRUE, so the server would keep the caller's pipe open
//!   and the caller would never see EOF.
//! - Arguments are re-quoted by `std::process::Command` with the MSVCRT/CommandLineToArgvW rules,
//!   so the child sees the same argv strings adb2 parsed. Stock adb sees a command line that is
//!   equivalent, not necessarily byte-identical to the one adb2 received.
//! - Unlike POSIX, an empty PATH entry is skipped, not read as the cwd (see
//!   `EMPTY_PATH_ENTRY_IS_CWD`).

use std::ffi::{OsStr, OsString};
use std::os::windows::io::OwnedHandle;
use std::path::Path;
use std::process::{Command, ExitCode};

use super::{DEPTH_ENV, fail};

/// Volume serial number and 128-bit file id (ReFS / Dev Drive safe).
pub type FileId = (u64, u128);

pub fn file_id(p: &Path) -> Option<FileId> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ID_INFO, FileIdInfo, GetFileInformationByHandle,
        GetFileInformationByHandleEx,
    };
    const FILE_READ_ATTRIBUTES: u32 = 0x0080;
    const SHARE_ALL: u32 = 0x7;
    // Attribute access only: no read permission on the file is needed to identify it.
    let f = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(SHARE_ALL)
        .open(p)
        .ok()?;
    let h = f.as_raw_handle();
    // SAFETY: zeroed is a valid initial value for these plain-data structs, and `h` is a live
    // file handle owned by `f` for the whole function; sizes are those of the structs passed.
    unsafe {
        let mut id: FILE_ID_INFO = std::mem::zeroed();
        let size = std::mem::size_of::<FILE_ID_INFO>() as u32;
        if GetFileInformationByHandleEx(h, FileIdInfo, std::ptr::from_mut(&mut id).cast(), size)
            != 0
        {
            return Some((
                id.VolumeSerialNumber,
                u128::from_le_bytes(id.FileId.Identifier),
            ));
        }
        // Older file systems: 32-bit volume serial + 64-bit index.
        let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
        if GetFileInformationByHandle(h, &mut info) == 0 {
            return None;
        }
        let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
        Some((u64::from(info.dwVolumeSerialNumber), u128::from(index)))
    }
}

/// An empty PATH entry is not the cwd on Windows.
pub const EMPTY_PATH_ENTRY_IS_CWD: bool = false;

/// The only extensions CreateProcess can start.
const SUPPORTED: [&str; 4] = [".com", ".exe", ".bat", ".cmd"];

fn pathext() -> Vec<String> {
    let v = std::env::var("PATHEXT")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into());
    v.split(';')
        .map(str::to_lowercase)
        .filter(|e| SUPPORTED.contains(&e.as_str()))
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

/// Claim CTRL_C_EVENT and CTRL_BREAK_EVENT so the default handler (terminate adb2) does not run;
/// other events (close, logoff, shutdown) keep their default.
unsafe extern "system" fn swallow_ctrl_c(event: u32) -> i32 {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT};
    i32::from(event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT)
}

/// A kill-on-close job (breakaway-silent, see the module docs) holding `child`. Best effort: if
/// the job cannot be made (e.g. adb2 itself runs in a job that forbids it) stock still runs, just
/// without orphan protection. The returned handle must stay open until stock has exited.
fn guard_child(child: &std::process::Child) -> Option<OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    // SAFETY: plain Win32 calls; the job handle is wrapped in an OwnedHandle immediately, the
    // info struct is plain data (zeroed is valid) and outlives the call, and the child handle is
    // live because `child` is borrowed.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return None;
        }
        let job = OwnedHandle::from_raw_handle(job);
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
        let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
        let set = SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&info).cast(),
            size,
        );
        if set == 0 || AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) == 0 {
            return None;
        }
        Some(job)
    }
}

/// See the module docs ("Stdio handles"). Failures (no console, closed handle) are harmless.
fn make_std_handles_noninheritable() {
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    for id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: plain Win32 calls on this process's own std handles; invalid values just fail.
        unsafe { SetHandleInformation(GetStdHandle(id), HANDLE_FLAG_INHERIT, 0) };
    }
}

/// Spawn stock adb, wait, and exit with its exit code.
pub fn launch(stock: &Path, args: &[OsString], depth: u32) -> ExitCode {
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    // SAFETY: `swallow_ctrl_c` is a valid handler routine for the whole process lifetime and only
    // reads its integer argument.
    unsafe { SetConsoleCtrlHandler(Some(swallow_ctrl_c), 1) };
    make_std_handles_noninheritable();
    let mut child = match Command::new(stock)
        .args(args)
        .env(DEPTH_ENV, depth.to_string())
        .spawn()
    {
        Ok(c) => c,
        Err(err) => return fail(format!("cannot run {}: {err}", stock.display())),
    };
    let _job = guard_child(&child);
    match child.wait() {
        // `code()` is None only for signal termination, which Windows does not have.
        Ok(s) => std::process::exit(s.code().unwrap_or(1)),
        Err(err) => fail(format!("cannot wait for {}: {err}", stock.display())),
    }
}

// --- captured runs (JSON mode) ------------------------------------------------------------------

/// Same protections as `launch`: Ctrl-C reaches the child (same console) and adb2 outlives it to
/// report, std handles are not inherited by stock's own children, and a job object kills stock
/// when adb2 goes away.
pub fn prepare() {
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    // SAFETY: `swallow_ctrl_c` is a valid handler routine for the whole process lifetime.
    unsafe { SetConsoleCtrlHandler(Some(swallow_ctrl_c), 1) };
    make_std_handles_noninheritable();
}

/// Nothing to undo: there is no signal to lose, and `launch` installs the same handler.
pub fn restore() {}

/// No idle limit on the drain here: the read blocks until the pipe closes, and only `--timeout`
/// or Ctrl-C ends the wait for a process that holds it.
#[derive(Clone, Copy)]
pub struct PipeId;

pub fn pipe_id<T>(_pipe: &T) -> PipeId {
    PipeId
}

pub fn readable(_id: PipeId, _wait: std::time::Duration) -> bool {
    true
}

pub struct Guard(#[allow(dead_code)] Option<OwnedHandle>);

pub fn track(child: &std::process::Child) -> Guard {
    Guard(guard_child(child))
}

/// Waiting needs no care on Windows: the handle stays valid until the `Child` is dropped, and a
/// second `Child::wait` returns the cached status.
pub fn wait_unreaped(child: &mut std::process::Child) {
    let _ = child.wait();
}

/// Nothing to release on Windows.
pub fn release() {}

/// Windows has no signals; a Ctrl-C is swallowed by adb2 and the child's own exit decides.
pub fn signal_received() -> Option<i32> {
    None
}

pub type KillHandle = usize;

pub fn kill_handle(child: &std::process::Child) -> KillHandle {
    use std::os::windows::io::AsRawHandle;
    child.as_raw_handle() as usize
}

pub fn kill(h: KillHandle) {
    use windows_sys::Win32::System::Threading::TerminateProcess;
    // SAFETY: the handle belongs to a child that stays open until its readers have finished.
    unsafe { TerminateProcess(h as _, 1) };
}

/// Windows has no gentler stop: the process is terminated. The job object of `track` is created
/// with SILENT_BREAKAWAY_OK, so a child that stock starts detached (its server) is NOT taken down
/// with it; only children that stayed in the job die when the guard drops.
pub fn terminate(h: KillHandle) {
    kill(h);
}

/// Stock's exit code, as `launch` reports it.
pub fn exit_like(s: &std::process::ExitStatus) -> ExitCode {
    std::process::exit(s.code().unwrap_or(1))
}

/// Windows has no signals to re-raise: the shell-style status.
pub fn die_of(n: i32) -> ExitCode {
    ExitCode::from((128 + n) as u8)
}

/// No terminal state to save on Windows (the console mode is the child's own).
pub struct Tty;

pub fn save_tty() -> Tty {
    Tty
}

pub fn no_tty() -> Tty {
    Tty
}

impl Tty {
    pub fn restore(&self) {}
}
