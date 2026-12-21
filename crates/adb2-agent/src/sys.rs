//! The real backend: bionic property area, `std::process`, `std::fs`.

use crate::{Backend, ExecFail, Sink};
use adb2_proto::agent::{KIND_STDERR, KIND_STDOUT, MAX_CHUNK};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::sync_channel;

const MAX_READ_FILE: u64 = 1024 * 1024;

#[cfg(target_os = "android")]
mod props {
    use std::ffi::{CString, c_char, c_void};

    unsafe extern "C" {
        fn __system_property_find(name: *const c_char) -> *const c_void;
        fn __system_property_read_callback(
            pi: *const c_void,
            cb: extern "C" fn(*mut c_void, *const c_char, *const c_char, u32),
            cookie: *mut c_void,
        );
    }

    extern "C" fn collect(cookie: *mut c_void, _n: *const c_char, value: *const c_char, _s: u32) {
        // SAFETY: cookie is the &mut Vec<u8> passed below; value is a NUL-terminated string
        // valid for the duration of the callback (bionic sys/system_properties.h).
        unsafe {
            let out = &mut *(cookie as *mut Vec<u8>);
            out.extend_from_slice(std::ffi::CStr::from_ptr(value).to_bytes());
        }
    }

    /// Read in the property area (mmap), no fork and no socket. Unset reads as empty, like getprop.
    pub fn get(name: &str) -> Result<Vec<u8>, String> {
        let c = CString::new(name).map_err(|_| "NUL in name".to_string())?;
        let mut out = Vec::new();
        // SAFETY: c outlives both calls; the callback only touches `out`.
        unsafe {
            let pi = __system_property_find(c.as_ptr());
            if !pi.is_null() {
                __system_property_read_callback(
                    pi,
                    collect,
                    &mut out as *mut Vec<u8> as *mut c_void,
                );
            }
        }
        Ok(out)
    }
}

#[cfg(not(target_os = "android"))]
mod props {
    pub fn get(_name: &str) -> Result<Vec<u8>, String> {
        Err("properties are only available on Android".into())
    }
}

/// The real backend. The executable's hash is taken once, from the running inode.
pub struct Sys {
    sha: Result<[u8; 32], String>,
    peer: Option<i32>,
}

impl Sys {
    pub fn new() -> Sys {
        Sys {
            sha: hash_self(),
            peer: None,
        }
    }

    /// For a resident daemon: the hash was taken once at start, not once per connection.
    pub fn with_sha(sha: [u8; 32]) -> Sys {
        Sys {
            sha: Ok(sha),
            peer: None,
        }
    }
}

impl Default for Sys {
    fn default() -> Self {
        Self::new()
    }
}

/// Hash what is executing, not what the path points at now: on Linux and Android
/// `/proc/self/exe` opens the running inode even after a newer deploy replaced the file (reading
/// the path through `current_exe()` then fails with "(deleted)"). Elsewhere, fall back to the path.
pub fn hash_self() -> Result<[u8; 32], String> {
    let mut f = std::fs::File::open("/proc/self/exe")
        .or_else(|_| std::fs::File::open(std::env::current_exe()?))
        .map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(h.finalize().into());
        }
        h.update(&buf[..n]);
    }
}

/// Read `r` in chunks of at most MAX_CHUNK and send them; the bounded channel is what stops a fast
/// child from outrunning a slow client (the reader blocks, the pipe fills, the child blocks).
fn pump(mut r: impl Read, kind: u8, tx: std::sync::mpsc::SyncSender<(u8, Vec<u8>)>) {
    let mut buf = vec![0u8; MAX_CHUNK];
    loop {
        match r.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                if tx.send((kind, buf[..n].to_vec())).is_err() {
                    return;
                }
            }
        }
    }
}

/// Has the peer closed (or reset) the socket? Pending data means it is still there.
fn peer_gone(fd: i32) -> bool {
    let mut b = [0u8; 1];
    // SAFETY: a 1-byte buffer and MSG_PEEK|MSG_DONTWAIT: nothing is consumed, nothing blocks.
    let n = unsafe {
        libc::recv(
            fd,
            b.as_mut_ptr().cast(),
            1,
            libc::MSG_PEEK | libc::MSG_DONTWAIT,
        )
    };
    n == 0
        || (n < 0
            && !matches!(
                std::io::Error::last_os_error().raw_os_error(),
                Some(libc::EAGAIN) | Some(libc::EINTR)
            ))
}

impl Backend for Sys {
    fn abi(&self) -> &str {
        if cfg!(target_arch = "aarch64") {
            "aarch64-linux-android"
        } else if cfg!(target_arch = "x86_64") {
            "x86_64-linux-android"
        } else {
            "unknown"
        }
    }

    fn sha256(&self) -> Result<[u8; 32], String> {
        self.sha.clone()
    }

    fn getprop(&mut self, name: &str) -> Result<Vec<u8>, String> {
        props::get(name)
    }

    fn exec(&mut self, argv: &[Vec<u8>], sink: &mut Sink<'_>) -> Result<i32, ExecFail> {
        let prog = std::ffi::OsStr::from_bytes(&argv[0]);
        let mut cmd = Command::new(prog);
        cmd.args(argv[1..].iter().map(|a| std::ffi::OsStr::from_bytes(a)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // its own process group: a vanished client takes the whole tree down (see below)
            .process_group(0);
        // SAFETY: only async-signal-safe calls (signal, sigprocmask) between fork and exec.
        unsafe {
            cmd.pre_exec(|| {
                // the daemon ignores SIGHUP (daemonize) and may block signals: a command must start
                // with default dispositions and an empty mask, as under adbd
                for sig in 1..32 {
                    if sig != libc::SIGKILL && sig != libc::SIGSTOP {
                        libc::signal(sig, libc::SIG_DFL);
                    }
                }
                let mut set: libc::sigset_t = std::mem::zeroed();
                libc::sigemptyset(&mut set);
                libc::sigprocmask(libc::SIG_SETMASK, &set, std::ptr::null_mut());
                Ok(())
            });
        }
        let mut child = cmd.spawn().map_err(|e| ExecFail::Spawn(e.to_string()))?;
        let (tx, rx) = sync_channel::<(u8, Vec<u8>)>(2);
        let out = child.stdout.take().expect("piped");
        let err = child.stderr.take().expect("piped");
        let tx2 = tx.clone();
        let t1 = std::thread::spawn(move || pump(out, KIND_STDOUT, tx));
        let t2 = std::thread::spawn(move || pump(err, KIND_STDERR, tx2));
        let mut sink_err = None;
        loop {
            match rx.recv_timeout(std::time::Duration::from_millis(100)) {
                Ok((kind, data)) => {
                    if let Err(e) = sink(kind, &data) {
                        sink_err = Some(e);
                        break;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    // a silent command: is the client still there?
                    if self.peer.is_some_and(peer_gone) {
                        sink_err = Some(std::io::Error::new(
                            std::io::ErrorKind::BrokenPipe,
                            "client disconnected",
                        ));
                        break;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        if let Some(e) = sink_err {
            // Client gone: SIGHUP to the command's process group (adbd also sends SIGHUP,
            // shell_service.cpp:580-595, but never SIGKILL and waits without limit); here SIGKILL
            // follows after 500 ms so a command that ignores SIGHUP cannot pin the daemon.
            let pg = child.id() as i32;
            // SAFETY: plain kill(2) on the group we created.
            unsafe { libc::kill(-pg, libc::SIGHUP) };
            let t0 = std::time::Instant::now();
            while child.try_wait().ok().flatten().is_none() && t0.elapsed().as_millis() < 500 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            // SAFETY: as above.
            unsafe { libc::kill(-pg, libc::SIGKILL) };
            let _ = child.kill();
            let _ = child.wait();
            // a pump blocked in `send` on the full channel only wakes when the receiver is gone
            drop(rx);
            let _ = (t1.join(), t2.join());
            return Err(ExecFail::Sink(e));
        }
        let _ = (t1.join(), t2.join());
        let status = child.wait().map_err(|e| ExecFail::Spawn(e.to_string()))?;
        // Like a shell: 128 + the signal number when the child was killed by a signal.
        Ok(status
            .code()
            .or_else(|| status.signal().map(|n| 128 + n))
            .unwrap_or(-1))
    }

    fn set_peer(&mut self, fd: i32) {
        self.peer = Some(fd);
    }

    fn stat(&mut self, path: &str) -> Result<(u32, u64, i64), String> {
        let m = std::fs::metadata(path).map_err(|e| e.to_string())?;
        Ok((m.mode(), m.size(), m.mtime()))
    }

    fn read_file(&mut self, path: &str) -> Result<Vec<u8>, String> {
        let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let mut v = Vec::new();
        f.take(MAX_READ_FILE + 1)
            .read_to_end(&mut v)
            .map_err(|e| e.to_string())?;
        if v.len() as u64 > MAX_READ_FILE {
            return Err("file larger than 1 MiB".into());
        }
        Ok(v)
    }
}
