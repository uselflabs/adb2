//! The resident listener (`adb2-agent --listen`): accept loop, per-connection authentication,
//! one thread per connection, idle TTL. The abstract-socket bind, daemonizing and `SO_PEERCRED`
//! are the thin OS parts; everything else works over any `UnixListener` so it is testable on the
//! host. Protocol and threat model: `docs/agent-protocol.md`, "Resident agent".

use crate::{Backend, ExecFail, Sink, secure_io};
use adb2_proto::auth::{AuthError, Server, ServerHello};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Default idle TTL (`docs/research/agent-cold-start.md`, approach 1).
pub const DEFAULT_TTL: Duration = Duration::from_secs(600);
/// Concurrent connections served; further ones are closed at once.
const MAX_CONNECTIONS: usize = 16;

pub struct Config {
    pub secret: [u8; 32],
    /// Exit after this long with no connection open and no request served.
    pub ttl: Duration,
    /// Longest a peer may take to finish the handshake.
    pub handshake_timeout: Duration,
    /// Peer uids served (`SO_PEERCRED`): adbd runs as shell (2000), or 0 on a root adbd.
    pub allowed_uids: Vec<u32>,
    pub hello: ServerHello,
}

/// `adb2-<first 12 hex of the executable's sha256>-<16 hex random>`: the version is in the name,
/// so a new client never reaches an old daemon (it exits on its TTL), and the random part is
/// unguessable to code that wants to squat it.
pub fn socket_name(sha256: &[u8; 32], rand: [u8; 8]) -> String {
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    format!("adb2-{}-{}", &hex(sha256)[..12], hex(&rand))
}

/// The 32-byte secret in `path`: a regular file (not a link), owned by this user, not readable or
/// writable by group or others, exactly 32 bytes.
pub fn read_secret(path: &std::path::Path) -> Result<[u8; 32], String> {
    let m =
        std::fs::symlink_metadata(path).map_err(|e| format!("secret {}: {e}", path.display()))?;
    if !m.file_type().is_file() {
        return Err(format!("secret {} is not a regular file", path.display()));
    }
    // SAFETY: geteuid has no preconditions.
    if m.uid() != unsafe { libc::geteuid() } {
        return Err(format!(
            "secret {} is owned by another user",
            path.display()
        ));
    }
    if m.mode() & 0o077 != 0 {
        return Err(format!(
            "secret {} is accessible by group or others (mode {:o})",
            path.display(),
            m.mode() & 0o777
        ));
    }
    let b = std::fs::read(path).map_err(|e| format!("secret {}: {e}", path.display()))?;
    b.try_into()
        .map_err(|_| format!("secret {} is not 32 bytes", path.display()))
}

/// `N` bytes from the kernel; never a fallback to something guessable.
pub fn random<const N: usize>() -> std::io::Result<[u8; N]> {
    let mut b = [0u8; N];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b)
}

/// Linux boot id (changes every boot); empty when unreadable.
pub fn boot_id() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Bind `@name` in the abstract namespace (Linux and Android only).
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn bind_abstract(name: &str) -> std::io::Result<UnixListener> {
    #[cfg(target_os = "android")]
    use std::os::android::net::SocketAddrExt;
    #[cfg(target_os = "linux")]
    use std::os::linux::net::SocketAddrExt;
    let addr = std::os::unix::net::SocketAddr::from_abstract_name(name.as_bytes())?;
    UnixListener::bind_addr(&addr)
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub fn bind_abstract(_name: &str) -> std::io::Result<UnixListener> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "abstract sockets exist on Linux and Android only",
    ))
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn peer_uid(s: &UnixStream) -> std::io::Result<u32> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: u32::MAX,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: cred/len are valid for the duration of the call and len is its size.
    let r = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cred as *mut libc::ucred as *mut libc::c_void,
            &mut len,
        )
    };
    if r != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(cred.uid)
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub fn peer_uid(s: &UnixStream) -> std::io::Result<u32> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: valid fd and out pointers.
    if unsafe { libc::getpeereid(s.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(uid)
}

/// Become a daemon: `fork`, `setsid`, `fork` again, the intermediate child exits and the original
/// process **waits for it** before returning. Without the wait the starter can exit while its
/// child is still in the starter's session, and adbd's PTY hangup (SIGHUP) takes the daemon with
/// it (`docs/research/agent-cold-start.md`: 6/6 and 80/80 starts fine with the wait). Also ignores
/// SIGHUP and points stdio at /dev/null in the daemon, so the `exec:` stream that started it ends.
///
/// `Ok(true)`: this is the daemon. `Ok(false)`: this is the original process (the daemon exists
/// and its listener, bound before the fork, already accepts). Call before any thread exists.
pub fn daemonize() -> std::io::Result<bool> {
    // SAFETY: plain fork/setsid/waitpid/dup2 sequence; the caller has no other threads.
    unsafe {
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
        let a = libc::fork();
        if a < 0 {
            return Err(std::io::Error::last_os_error());
        }
        if a > 0 {
            let mut st = 0;
            loop {
                if libc::waitpid(a, &mut st, 0) >= 0 {
                    break;
                }
                if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                    break;
                }
            }
            return Ok(false);
        }
        libc::setsid();
        let b = libc::fork();
        if b < 0 {
            libc::_exit(1);
        }
        if b > 0 {
            libc::_exit(0);
        }
        let null = libc::open(c"/dev/null".as_ptr(), libc::O_RDWR);
        if null >= 0 {
            for fd in 0..3 {
                libc::dup2(null, fd);
            }
            if null > 2 {
                libc::close(null);
            }
        }
        Ok(true)
    }
}

struct Shared {
    cfg: Config,
    active: AtomicUsize,
    last: Mutex<Instant>,
    stop: AtomicBool,
    wake: OwnedFd,
}

impl Shared {
    fn touch(&self) {
        *self.last.lock().unwrap() = Instant::now();
    }
}

/// Wraps the OS backend of one connection; adds `OP_SHUTDOWN`.
struct Resident {
    inner: Box<dyn Backend + Send>,
    shared: Arc<Shared>,
}

impl Backend for Resident {
    fn abi(&self) -> &str {
        self.inner.abi()
    }
    fn sha256(&self) -> Result<[u8; 32], String> {
        self.inner.sha256()
    }
    fn getprop(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.inner.getprop(name)
    }
    fn exec(&mut self, argv: &[Vec<u8>], sink: &mut Sink<'_>) -> Result<i32, ExecFail> {
        self.inner.exec(argv, sink)
    }
    fn stat(&mut self, path: &str) -> Result<(u32, u64, i64), String> {
        self.inner.stat(path)
    }
    fn read_file(&mut self, path: &str) -> Result<Vec<u8>, String> {
        self.inner.read_file(path)
    }
    fn set_peer(&mut self, fd: i32) {
        self.inner.set_peer(fd)
    }
    fn shutdown(&mut self) -> Result<(), String> {
        self.shared.stop.store(true, Ordering::SeqCst);
        // SAFETY: writing one byte from a valid buffer to our own pipe.
        unsafe { libc::write(self.shared.wake.as_raw_fd(), b"x".as_ptr().cast(), 1) };
        Ok(())
    }
}

/// Counts reads as activity.
struct Touch<R> {
    inner: R,
    shared: Arc<Shared>,
}

impl<R: Read> Read for Touch<R> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(b)?;
        self.shared.touch();
        Ok(n)
    }
}

fn handshake(
    s: &mut UnixStream,
    shared: &Shared,
) -> Result<(adb2_proto::auth::Established, ()), String> {
    let nonce = random::<16>().map_err(|e| format!("random: {e}"))?;
    let mut server = Server::new(shared.cfg.secret, nonce, &shared.cfg.hello);
    // one deadline for the whole handshake: a peer that trickles a byte at a time is dropped too
    let end = Instant::now() + shared.cfg.handshake_timeout;
    s.set_write_timeout(Some(shared.cfg.handshake_timeout))
        .map_err(|e| e.to_string())?;
    s.write_all(&server.greeting()).map_err(|e| e.to_string())?;
    let mut buf = [0u8; 1024];
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("handshake took too long".into());
        }
        s.set_read_timeout(Some(left)).map_err(|e| e.to_string())?;
        let n = s.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("closed during the handshake".into());
        }
        let mut out = Vec::new();
        match server.feed(&buf[..n], &mut out) {
            Ok(Some(est)) => {
                s.write_all(&out).map_err(|e| e.to_string())?;
                s.set_read_timeout(None).map_err(|e| e.to_string())?;
                s.set_write_timeout(None).map_err(|e| e.to_string())?;
                return Ok((est, ()));
            }
            Ok(None) => {}
            Err(AuthError::BadProof) => return Err("bad proof".into()),
            Err(e) => return Err(format!("{e:?}")),
        }
    }
}

fn connection(
    mut s: UnixStream,
    shared: Arc<Shared>,
    make: Arc<dyn Fn() -> Box<dyn Backend + Send> + Send + Sync>,
) {
    // A refused uid hears nothing: not even the greeting.
    match peer_uid(&s) {
        Ok(u) if shared.cfg.allowed_uids.contains(&u) => {}
        _ => return,
    }
    let Ok((est, ())) = handshake(&mut s, &shared) else {
        return;
    };
    let fd = s.as_raw_fd();
    let Ok(w) = s.try_clone() else { return };
    let Ok((rd, wr)) = secure_io::split(
        Touch {
            inner: s,
            shared: shared.clone(),
        },
        w,
        est.channel,
        &est.leftover,
    ) else {
        return;
    };
    let mut b = Resident {
        inner: make(),
        shared: shared.clone(),
    };
    b.set_peer(fd);
    let _ = crate::serve_session(rd, wr, &mut b);
}

/// Serve until the idle TTL passes with no connection open, or an authenticated `OP_SHUTDOWN`.
/// Returns `Ok` then; the caller exits the process.
pub fn run<F>(listener: UnixListener, cfg: Config, make: F) -> std::io::Result<()>
where
    F: Fn() -> Box<dyn Backend + Send> + Send + Sync + 'static,
{
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: fds has room for two descriptors.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: both fds are fresh from pipe() and owned here.
    let (rd, wake) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    let shared = Arc::new(Shared {
        cfg,
        active: AtomicUsize::new(0),
        last: Mutex::new(Instant::now()),
        stop: AtomicBool::new(false),
        wake,
    });
    let make: Arc<dyn Fn() -> Box<dyn Backend + Send> + Send + Sync> = Arc::new(make);
    loop {
        if shared.stop.load(Ordering::SeqCst) {
            // let the OK for the shutdown request leave before the process exits
            std::thread::sleep(Duration::from_millis(100));
            return Ok(());
        }
        let wait = if shared.active.load(Ordering::SeqCst) > 0 {
            shared.touch();
            Duration::from_secs(1)
        } else {
            let idle = shared.last.lock().unwrap().elapsed();
            match shared.cfg.ttl.checked_sub(idle) {
                Some(left) if !left.is_zero() => left,
                _ => return Ok(()),
            }
        };
        let mut p = [
            libc::pollfd {
                fd: listener.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: rd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let ms = wait.as_millis().min(i32::MAX as u128) as i32 + 1;
        // SAFETY: p is a valid array of two pollfds.
        let r = unsafe { libc::poll(p.as_mut_ptr(), 2, ms) };
        if r < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(std::io::Error::last_os_error());
        }
        if p[0].revents & libc::POLLIN != 0 {
            let (s, _) = match listener.accept() {
                Ok(x) => x,
                Err(_) => continue,
            };
            shared.touch();
            if shared.active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                shared.active.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
            let (sh, mk) = (shared.clone(), make.clone());
            let spawned = std::thread::Builder::new()
                .stack_size(512 * 1024)
                .spawn(move || {
                    connection(s, sh.clone(), mk);
                    sh.active.fetch_sub(1, Ordering::SeqCst);
                    sh.touch();
                });
            if spawned.is_err() {
                shared.active.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }
}
