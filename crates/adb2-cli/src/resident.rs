//! The resident agent from the CLI (ADR-0004 rule 4): a one-shot only connects, and when there is
//! no daemon it takes the native route and starts one in the background for the next call;
//! sessions (`serve`) may start it inline. `ADB2_RESIDENT=off|connect|auto` overrides.

use adb2_core::agent::resident::StateDir;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resident {
    /// Never look for a daemon.
    Off,
    /// A one-shot: connect only. `start_bg`: after the call, start a daemon in the background.
    OneShot { start_bg: bool },
    /// A session (`serve`): connect; `start_inline`: start one when there is none.
    Session { start_inline: bool },
}

impl Resident {
    fn env() -> Option<String> {
        std::env::var("ADB2_RESIDENT").ok()
    }

    pub fn for_oneshot() -> Self {
        match Self::env().as_deref() {
            Some("off") => Resident::Off,
            Some("connect") => Resident::OneShot { start_bg: false },
            _ => Resident::OneShot { start_bg: true },
        }
    }

    pub fn for_session() -> Self {
        match Self::env().as_deref() {
            Some("off") => Resident::Off,
            Some("auto") => Resident::Session { start_inline: true },
            _ => Resident::Session {
                start_inline: false,
            },
        }
    }
}

/// Set when a one-shot found no usable daemon: the process starts one after its output is out.
static WANT_START: AtomicBool = AtomicBool::new(false);

pub fn want_start() {
    WANT_START.store(true, Ordering::Relaxed);
}

pub fn start_wanted() -> bool {
    WANT_START.load(Ordering::Relaxed)
}

pub fn state_dir() -> Option<StateDir> {
    StateDir::from_env()
}

/// `(size, mtime ns)` of the host's agent file for `triple`: a stat, never a read of 1.5 MB.
pub fn bin_stat(triple: &str) -> Option<(u64, u128)> {
    let m =
        std::fs::metadata(crate::serve::agent_dir()?.join(format!("adb2-agent-{triple}"))).ok()?;
    let mtime = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some((m.len(), mtime))
}

/// A one-shot's lock window: no second background start for the same device inside it.
pub const LOCK_WINDOW: Duration = Duration::from_secs(30);

/// The argv of the background start: the caller's server options (`-H`, `-P`, `--via`, ...) kept,
/// everything that would shape *this* process's output or budget dropped (`--json`, `--timeout`,
/// and the device selector, which is added once from `selector`).
pub fn background_args(
    prefix: &[std::ffi::OsString],
    selector: &[String],
) -> Vec<std::ffi::OsString> {
    background_args_for(prefix, selector, &["agent", "up", "--background"])
}

/// [`background_args`] with another command after the selector.
pub fn background_args_for(
    prefix: &[std::ffi::OsString],
    selector: &[String],
    tail: &[&str],
) -> Vec<std::ffi::OsString> {
    let mut out = Vec::new();
    let mut it = prefix.iter();
    while let Some(a) = it.next() {
        match a.to_str() {
            Some("--json" | "-d" | "-e") => {}
            Some("--timeout" | "--idle-timeout" | "-s" | "-t") => {
                it.next();
            }
            Some(x) if x.starts_with("--timeout=") || x.starts_with("--idle-timeout=") => {}
            _ => out.push(a.clone()),
        }
    }
    out.extend(selector.iter().map(std::ffi::OsString::from));
    out.extend(tail.iter().map(std::ffi::OsString::from));
    out
}

/// Make `c` a detached background process: no stdio, its own process group (a terminal's Ctrl-C
/// does not reach it), no inherited descriptors above 2 (`( adb2 ... 3>&1 ) | cat` must not wait
/// for it), and none of the caller's per-call environment.
pub fn detach(c: &mut std::process::Command) {
    c.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .env_remove("ADB2_TIMEOUT_MS")
        .env_remove("ADB2_JSON")
        .env_remove("ADB2_RESIDENT");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
        // SAFETY: only close/close_range/getdtablesize between fork and exec.
        unsafe {
            c.pre_exec(|| {
                #[cfg(any(target_os = "linux", target_os = "android"))]
                {
                    if libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 0u32) == 0 {
                        return Ok(());
                    }
                }
                let max = libc::getdtablesize();
                for fd in 3..max {
                    libc::close(fd);
                }
                Ok(())
            });
        }
    }
}

/// Start `adb2 <prefix> <selector> agent up --background` detached. The caller does not wait.
pub fn spawn_background_start(prefix: &[std::ffi::OsString], selector: &[String]) {
    spawn_args(background_args(prefix, selector));
}

/// Start `adb2 <prefix> <selector> <tail>` detached (see [`detach`]). The caller does not wait.
pub fn spawn_background(prefix: &[std::ffi::OsString], selector: &[String], tail: &[&str]) {
    spawn_args(background_args_for(prefix, selector, tail));
}

fn spawn_args(args: Vec<std::ffi::OsString>) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut c = std::process::Command::new(exe);
    c.args(args);
    detach(&mut c);
    let _ = c.spawn();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn os(v: &[&str]) -> Vec<OsString> {
        v.iter().map(OsString::from).collect()
    }

    #[test]
    fn a_background_start_gets_its_own_budget_and_a_single_selector() {
        let got = background_args(
            &os(&[
                "--json",
                "--timeout",
                "300",
                "-s",
                "X",
                "-H",
                "h",
                "--via=auto",
                "-P",
                "5",
            ]),
            &["-s".into(), "X".into()],
        );
        assert_eq!(
            got,
            os(&[
                "-H",
                "h",
                "--via=auto",
                "-P",
                "5",
                "-s",
                "X",
                "agent",
                "up",
                "--background"
            ])
        );
        let got = background_args(&os(&["--timeout=9", "-t", "4"]), &["-t".into(), "4".into()]);
        assert_eq!(got, os(&["-t", "4", "agent", "up", "--background"]));
    }

    #[cfg(unix)]
    #[test]
    fn the_detached_child_does_not_hold_the_callers_extra_descriptors() {
        use std::io::Read;
        use std::os::fd::FromRawFd;
        let mut fds = [0i32; 2];
        // SAFETY: plain pipe(2) into a 2-element array.
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        // `3>&1`-style: an inheritable write end the shell handed us
        // SAFETY: fds are valid; clearing FD_CLOEXEC only.
        unsafe { libc::fcntl(fds[1], libc::F_SETFD, 0) };
        let mut c = std::process::Command::new("sleep");
        c.arg("2");
        detach(&mut c);
        let mut child = c.spawn().unwrap();
        // SAFETY: we own both ends.
        let (mut r, w) = unsafe {
            (
                std::fs::File::from_raw_fd(fds[0]),
                std::fs::File::from_raw_fd(fds[1]),
            )
        };
        drop(w);
        let t = std::time::Instant::now();
        let mut b = Vec::new();
        r.read_to_end(&mut b).unwrap();
        let waited = t.elapsed();
        let _ = child.kill();
        let _ = child.wait();
        assert!(
            waited < Duration::from_millis(500),
            "held the pipe for {waited:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_descriptor_above_4096_is_not_inherited() {
        use std::io::Read;
        use std::os::fd::FromRawFd;
        let mut rl = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: plain getrlimit/setrlimit/pipe/dup2/close on descriptors this test owns.
        unsafe {
            libc::getrlimit(libc::RLIMIT_NOFILE, &mut rl);
            rl.rlim_cur = rl.rlim_max.min(10240);
            assert_eq!(libc::setrlimit(libc::RLIMIT_NOFILE, &rl), 0);
            let mut fds = [0i32; 2];
            assert_eq!(libc::pipe(fds.as_mut_ptr()), 0);
            assert_eq!(libc::dup2(fds[1], 5000), 5000);
            libc::close(fds[1]);
            let mut c = std::process::Command::new("sleep");
            c.arg("2");
            detach(&mut c);
            let mut child = c.spawn().unwrap();
            let (mut r, w) = (
                std::fs::File::from_raw_fd(fds[0]),
                std::fs::File::from_raw_fd(5000),
            );
            drop(w);
            let t = std::time::Instant::now();
            r.read_to_end(&mut Vec::new()).unwrap();
            let waited = t.elapsed();
            let _ = child.kill();
            let _ = child.wait();
            assert!(
                waited < Duration::from_millis(500),
                "held fd 5000 for {waited:?}"
            );
        }
    }
}
