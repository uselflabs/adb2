//! Host side of the resident agent: `adb2-agent --listen` on an abstract socket, reached through
//! adbd's `localabstract:` service (no fork on the device). Wire format, threat model and the
//! fallback rule: `docs/agent-protocol.md`, "Resident agent".
//!
//! Hit path: read the host record, open `localabstract:<name>`, handshake (the host proves the
//! 32-byte secret and so does the agent), compare the authenticated hello with the record, then
//! speak MAC'd frames. No other device service runs. Every failure before the first request is a
//! [`Miss`] with a reason; the caller takes another route and may start the daemon for next time.

use super::*;
use adb2_proto::auth::{AuthError, Client};
use std::path::PathBuf;

/// Longest the handshake may take (a squatter that never answers must not eat the deadline).
/// A hit completes in ~9 ms on USB; a daemon that has not proven itself in this long is a squatter
/// or wedged, and the call must still have time left for the native path.
/// How long a one-shot skips a daemon that accepted and then said nothing.
pub const HUNG_BACKOFF: Duration = Duration::from_secs(30);
/// How long the early reply is waited for (the handshake has [`HANDSHAKE_BUDGET`]).
const REPLY_CAP: Duration = Duration::from_secs(2);
const HANDSHAKE_BUDGET: Duration = Duration::from_millis(300);

/// `(size, mtime ns)` of the host's agent file for an ABI triple (a stat, not a read).
pub type BinStat<'a> = &'a dyn Fn(&str) -> Option<(u64, u128)>;

/// Why the resident agent was not used. Nothing was sent that could run anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Miss {
    NoRecord,
    NoSecret(String),
    /// adbd answered the `localabstract:` open with a FAIL: nothing listens on the name, so the
    /// daemon is gone (the only miss that proves it).
    NoSocket(String),
    /// The adb transport itself failed (no server, device offline, unauthorized, not found): says
    /// nothing about the daemon.
    Transport(String),
    /// The peer on the name could not prove the secret (a squatter, or another host's daemon), or
    /// refused ours.
    BadProof,
    Version(String),
    /// The authenticated hello is not what the record says (other executable or other boot).
    Mismatch(String),
    /// The host's agent binary is not the one the daemon was started from: a new version gets a
    /// new socket name, so the old daemon is left to its TTL.
    BinaryChanged,
    Other(String),
}

impl std::fmt::Display for Miss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Miss::NoRecord => write!(f, "no resident agent recorded for this device"),
            Miss::NoSecret(m) => write!(f, "no host secret for the resident agent: {m}"),
            Miss::NoSocket(m) => write!(f, "no resident agent socket ({m})"),
            Miss::Transport(m) => write!(f, "adb transport: {m}"),
            Miss::BadProof => write!(
                f,
                "resident agent socket squatted or not ours (the proof did not verify)"
            ),
            Miss::Version(m) => write!(f, "resident agent version: {m}"),
            Miss::Mismatch(m) => write!(f, "resident agent is not the recorded one ({m})"),
            Miss::BinaryChanged => write!(
                f,
                "agent binary changed since the resident agent was started"
            ),
            Miss::Other(m) => write!(f, "resident agent: {m}"),
        }
    }
}

#[derive(Debug)]
pub enum ConnectError {
    /// Fall back to another route (and possibly start the daemon).
    Miss(Miss),
    /// The caller's deadline passed: no time is left for another route.
    Fatal(AgentError),
}

/// What was verified when the daemon was started (once per boot), kept on the host per device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub serial: String,
    /// `adb2-<ver12>-<rand64>` (no leading `@`).
    pub name: String,
    pub boot_id: String,
    /// sha256 (hex) of the executable the daemon runs.
    pub sha256: String,
    pub triple: String,
    /// The host's agent file this was started from (size, mtime in ns): a cheap version check.
    pub bin_size: u64,
    pub bin_mtime_ns: u128,
    pub dev_path: String,
    /// `inode mtime size` of the device file when it was verified.
    pub dev_stat: String,
}

/// How a background start ended (see [`StateDir::finish_start`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartOutcome {
    Started,
    /// Left the lock in place: the next one-shot does not retry before it expires.
    Failed,
    /// Root adbd or missing tools: not retried for [`UNSUPPORTED_BACKOFF`].
    Unsupported,
}

/// How long a device that cannot run the agent is left alone.
pub const UNSUPPORTED_BACKOFF: Duration = Duration::from_secs(600);

/// The adb2 state directory: the host secret and one record per device.
#[derive(Debug, Clone)]
pub struct StateDir(PathBuf);

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl StateDir {
    pub fn at(p: impl Into<PathBuf>) -> Self {
        StateDir(p.into())
    }

    /// `$ADB2_STATE_DIR`, else `$XDG_STATE_HOME/adb2`, else `~/.local/state/adb2`.
    pub fn from_env() -> Option<Self> {
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
        if let Some(d) = var("ADB2_STATE_DIR") {
            return Some(Self::at(d));
        }
        if let Some(d) = var("XDG_STATE_HOME") {
            return Some(Self::at(PathBuf::from(d).join("adb2")));
        }
        let home = var("HOME").or_else(|| var("USERPROFILE"))?;
        Some(Self::at(
            PathBuf::from(home)
                .join(".local")
                .join("state")
                .join("adb2"),
        ))
    }

    pub fn secret_path(&self) -> PathBuf {
        self.0.join("secret")
    }

    fn record_path(&self, serial: &str) -> PathBuf {
        self.0.join(format!(
            "dev-{}.rec",
            &hex(&sha256(serial.as_bytes()))[..16]
        ))
    }

    /// The secret if it exists and only we can read it.
    pub fn secret_existing(&self) -> std::io::Result<[u8; 32]> {
        let p = self.secret_path();
        let mut o = std::fs::OpenOptions::new();
        o.read(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut o, libc::O_NOFOLLOW);
        // open first, then look at what we opened: no gap for a swap between check and read
        let mut f = o.open(&p)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let m = f.metadata()?;
            // SAFETY: geteuid has no preconditions.
            if !m.file_type().is_file()
                || m.mode() & 0o077 != 0
                || m.uid() != unsafe { libc::geteuid() }
            {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!(
                        "{} must be a regular file of ours with mode 0600",
                        p.display()
                    ),
                ));
            }
        }
        let mut v = Vec::new();
        (&mut f).take(64).read_to_end(&mut v)?;
        v.try_into().map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "secret is not 32 bytes")
        })
    }

    /// The host secret, created on first use: written to a private temp file (0600) and linked
    /// into place, so concurrent creators agree on one value and nobody reads a partial file.
    pub fn secret(&self) -> std::io::Result<[u8; 32]> {
        if let Ok(s) = self.secret_existing() {
            return Ok(s);
        }
        self.create_dir()?;
        let tmp = self
            .0
            .join(format!("secret.tmp.{}.{:x}", std::process::id(), unique()));
        {
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
            o.open(&tmp)?.write_all(&random::<32>()?)?;
        }
        let linked = std::fs::hard_link(&tmp, self.secret_path());
        let _ = std::fs::remove_file(&tmp);
        match linked {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        self.secret_existing()
    }

    /// The state dir, private to us: created 0700; an existing one must be ours, and its mode is
    /// tightened to 0700 (a dir others can write would let them plant files next to the secret).
    fn create_dir(&self) -> std::io::Result<()> {
        let mut b = std::fs::DirBuilder::new();
        b.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        // a symlinked state dir would have its target chmod-ed: refuse it
        if std::fs::symlink_metadata(&self.0).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "{} is a symlink; point ADB2_STATE_DIR at the directory itself",
                    self.0.display()
                ),
            ));
        }
        b.create(&self.0)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            let m = std::fs::metadata(&self.0)?;
            // SAFETY: geteuid has no preconditions.
            if m.uid() != unsafe { libc::geteuid() } {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("{} is owned by another user", self.0.display()),
                ));
            }
            if m.mode() & 0o077 != 0 {
                std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700))?;
            }
        }
        Ok(())
    }

    pub fn load(&self, serial: &str) -> Option<Record> {
        let text = std::fs::read_to_string(self.record_path(serial)).ok()?;
        let get = |k: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(k)?.strip_prefix('='))
                .map(str::to_owned)
        };
        let r = Record {
            serial: get("serial")?,
            name: get("name")?,
            boot_id: get("boot_id")?,
            sha256: get("sha256")?,
            triple: get("triple")?,
            bin_size: get("bin_size")?.parse().ok()?,
            bin_mtime_ns: get("bin_mtime_ns")?.parse().ok()?,
            dev_path: get("dev_path")?,
            dev_stat: get("dev_stat")?,
        };
        (r.serial == serial).then_some(r)
    }

    pub fn store(&self, r: &Record) -> std::io::Result<()> {
        self.clear_hung(&r.serial);
        self.create_dir()?;
        for v in [
            &r.serial,
            &r.name,
            &r.boot_id,
            &r.sha256,
            &r.triple,
            &r.dev_path,
            &r.dev_stat,
        ] {
            if v.contains(['\n', '\r']) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "newline in record",
                ));
            }
        }
        let text = format!(
            "serial={}\nname={}\nboot_id={}\nsha256={}\ntriple={}\nbin_size={}\nbin_mtime_ns={}\ndev_path={}\ndev_stat={}\n",
            r.serial,
            r.name,
            r.boot_id,
            r.sha256,
            r.triple,
            r.bin_size,
            r.bin_mtime_ns,
            r.dev_path,
            r.dev_stat
        );
        // O_EXCL: a pre-planted name (or symlink) is never written through; try another name
        let mut last = None;
        for _ in 0..16 {
            let tmp = self.0.join(format!(
                "rec.tmp.{}.{:x}.{}",
                std::process::id(),
                unique(),
                hex(&random::<8>()?)
            ));
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
            match o.open(&tmp) {
                Ok(mut f) => {
                    let w = f.write_all(text.as_bytes());
                    drop(f);
                    let w = w.and_then(|()| std::fs::rename(&tmp, self.record_path(&r.serial)));
                    if w.is_err() {
                        let _ = std::fs::remove_file(&tmp);
                    }
                    return w;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
                Err(e) => return Err(e),
            }
        }
        Err(last.unwrap_or_else(|| std::io::Error::other("no free temp name")))
    }

    fn hung_path(&self, serial: &str) -> PathBuf {
        self.0.join(format!(
            "dev-{}.hung",
            &hex(&sha256(serial.as_bytes()))[..16]
        ))
    }

    /// Note that the daemon recorded for `serial` accepted a connection and then said nothing
    /// (stopped, wedged). One-shots skip it for [`HUNG_BACKOFF`], so only the first pays the wait.
    /// The record stays: the daemon may wake.
    pub fn mark_hung(&self, serial: &str) {
        let _ = std::fs::write(self.hung_path(serial), b"");
    }

    /// A hit, a new start or a stop ends the backoff.
    pub fn clear_hung(&self, serial: &str) {
        let _ = std::fs::remove_file(self.hung_path(serial));
    }

    /// Whether [`mark_hung`](Self::mark_hung) was called less than `window` ago.
    pub fn hung_within(&self, serial: &str, window: Duration) -> bool {
        std::fs::metadata(self.hung_path(serial))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < window)
    }

    fn flag_path(&self, key: &str) -> PathBuf {
        self.0
            .join(format!("flag-{}", &hex(&sha256(key.as_bytes()))[..16]))
    }

    /// Remember `key` (any string a caller derives from a device and a fact about it) until
    /// [`flagged_within`](Self::flagged_within) stops reporting it. Best effort: no state dir, no flag.
    pub fn flag(&self, key: &str) {
        if self.create_dir().is_ok() {
            let _ = std::fs::write(self.flag_path(key), b"");
        }
    }

    pub fn unflag(&self, key: &str) {
        let _ = std::fs::remove_file(self.flag_path(key));
    }

    /// Whether [`flag`](Self::flag) was called for `key` less than `window` ago.
    pub fn flagged_within(&self, key: &str, window: Duration) -> bool {
        std::fs::metadata(self.flag_path(key))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < window)
    }

    fn lock_path(&self, serial: &str) -> PathBuf {
        self.0.join(format!(
            "dev-{}.lock",
            &hex(&sha256(serial.as_bytes()))[..16]
        ))
    }

    /// Claim the right to start a daemon for `serial` in the background: `true` for exactly one
    /// caller per `window` (a start that died leaves a lock that expires; an unsupported device's
    /// lock lasts [`UNSUPPORTED_BACKOFF`]). Cheap: one `create_new`, or one stat when taken.
    pub fn lock_start(&self, serial: &str, window: Duration) -> bool {
        if self.create_dir().is_err() {
            return false;
        }
        let p = self.lock_path(serial);
        for _ in 0..2 {
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
            match o.open(&p) {
                Ok(_) => return true,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let age = std::fs::metadata(&p)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .unwrap_or(Duration::MAX);
                    let limit = if std::fs::read(&p).is_ok_and(|b| b == b"unsupported") {
                        UNSUPPORTED_BACKOFF
                    } else {
                        window
                    };
                    if age < limit {
                        return false;
                    }
                    let _ = std::fs::remove_file(&p);
                }
                Err(_) => return false,
            }
        }
        false
    }

    /// The cross-process lock that serialises connect-or-start for `serial`: an advisory file lock
    /// (released when the guard drops or the process dies), waited for until `deadline`. Without it
    /// two starters each launch a daemon and only one is recorded.
    pub fn start_guard(
        &self,
        serial: &str,
        deadline: Deadline,
    ) -> Result<std::fs::File, AgentError> {
        let f = self.open_guard(serial)?;
        loop {
            match f.try_lock() {
                Ok(()) => return Ok(f),
                Err(std::fs::TryLockError::WouldBlock) => {
                    deadline.remaining().map_err(|_| AgentError::Timeout)?;
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
            }
        }
    }

    fn open_guard(&self, serial: &str) -> std::io::Result<std::fs::File> {
        self.open_guard_as(serial, "start")
    }

    fn open_guard_as(&self, serial: &str, name: &str) -> std::io::Result<std::fs::File> {
        self.create_dir()?;
        let p = self.0.join(format!(
            "dev-{}.{name}",
            &hex(&sha256(serial.as_bytes()))[..16]
        ));
        let mut o = std::fs::OpenOptions::new();
        o.create(true).truncate(false).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        o.open(p)
    }

    /// [`start_guard`](Self::start_guard) without waiting: `None` when a start holds it.
    pub fn try_start_guard(&self, serial: &str) -> Option<std::fs::File> {
        let f = self.open_guard(serial).ok()?;
        f.try_lock().ok().map(|()| f)
    }

    /// The same kind of guard under its own name, for the screenshot agent install: it never
    /// blocks (or is blocked by) a resident agent start for the device. `None` when held.
    pub fn try_install_guard(&self, serial: &str) -> Option<std::fs::File> {
        let f = self.open_guard_as(serial, "install").ok()?;
        f.try_lock().ok().map(|()| f)
    }

    /// Whether files can be created in the state directory (it is made when missing). Callers
    /// whose records are the only proof of something need to know before they rely on them.
    pub fn writable(&self) -> bool {
        self.create_dir().is_ok() && std::fs::write(self.0.join(".probe"), b"").is_ok()
    }

    pub fn finish_start(&self, serial: &str, outcome: StartOutcome) {
        match outcome {
            StartOutcome::Started => {
                let _ = std::fs::remove_file(self.lock_path(serial));
            }
            StartOutcome::Failed => {}
            StartOutcome::Unsupported => {
                let _ = std::fs::write(self.lock_path(serial), b"unsupported");
            }
        }
    }

    pub fn remove(&self, serial: &str) {
        self.clear_hung(serial);
        let _ = std::fs::remove_file(self.record_path(serial));
    }
}

fn unique() -> u64 {
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

fn random<const N: usize>() -> std::io::Result<[u8; N]> {
    let mut b = [0u8; N];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b)
}

impl AgentSession {
    /// Reach the resident agent recorded for `serial`: one `localabstract:` open and the
    /// handshake, nothing else on the device. `bin_stat(triple)` is `(size, mtime ns)` of the
    /// host's agent file for that ABI (a stat, not a read).
    pub fn connect_resident(
        server: &Server,
        sel: &Selector,
        serial: &str,
        state: &StateDir,
        bin_stat: BinStat<'_>,
        deadline: Deadline,
    ) -> Result<Self, ConnectError> {
        connect(server, sel, serial, state, Some(bin_stat), deadline, None).map(|(s, _)| s)
    }

    /// [`connect_resident`](Self::connect_resident) with one `GETPROP_MANY` sent in the same write
    /// as the client hello (one round trip less; a squatter on the name sees the property names,
    /// nothing else). The values are returned only after the agent's proof verified.
    pub fn connect_resident_getprop(
        server: &Server,
        sel: &Selector,
        serial: &str,
        state: &StateDir,
        bin_stat: BinStat<'_>,
        deadline: Deadline,
        names: &[&str],
    ) -> Result<(Self, Vec<Vec<u8>>), ConnectError> {
        let mut p = Vec::new();
        encode_names(names, &mut p);
        let (s, v) = connect(
            server,
            sel,
            serial,
            state,
            Some(bin_stat),
            deadline,
            Some((OP_GETPROP_MANY, &p)),
        )?;
        let v = decode_names(&v.unwrap_or_default())
            .map_err(|e| ConnectError::Miss(Miss::Other(format!("bad reply: {e:?}"))))?;
        Ok((s, v))
    }
}

fn connect(
    server: &Server,
    sel: &Selector,
    serial: &str,
    state: &StateDir,
    bin_stat: Option<BinStat<'_>>,
    deadline: Deadline,
    early: Option<(u8, &[u8])>,
) -> Result<(AgentSession, Option<Vec<u8>>), ConnectError> {
    let miss = |m: Miss| ConnectError::Miss(m);
    let rec = state.load(serial).ok_or(miss(Miss::NoRecord))?;
    if let Some(stat) = bin_stat
        && stat(&rec.triple) != Some((rec.bin_size, rec.bin_mtime_ns))
    {
        return Err(miss(Miss::BinaryChanged));
    }
    // the one-shot route (an early request) does not retry a daemon that just hung
    if early.is_some() && state.hung_within(serial, HUNG_BACKOFF) {
        return Err(miss(Miss::Other(format!(
            "it did not answer in time a moment ago; not retried for {} s",
            HUNG_BACKOFF.as_secs()
        ))));
    }
    let secret = state
        .secret_existing()
        .map_err(|e| miss(Miss::NoSecret(e.to_string())))?;
    let nonce = random::<16>().map_err(|e| miss(Miss::NoSecret(format!("no randomness: {e}"))))?;
    // a stall in the handshake is a miss, never a failure: the caller still has the native path
    let full_wait = std::cell::Cell::new(false);
    let timed_out = |e: &dyn std::fmt::Display| {
        // a daemon that accepts and stays silent would cost every call this wait (not when a tiny
        // `--timeout` shortened the wait: that says nothing about the daemon)
        if full_wait.get() {
            state.mark_hung(serial);
        }
        miss(Miss::Other(format!("handshake: {e}")))
    };
    let mut io = server
        .with_deadline(deadline)
        .open_raw_unchecked(sel, &format!("localabstract:{}", rec.name), SETUP_IO)
        .map_err(|e| {
            // Fatal only when the caller's budget is gone; a stall of the open itself (SETUP_IO)
            // leaves time for stock
            if e.is_timeout() {
                return if deadline.remaining().is_err() {
                    ConnectError::Fatal(AgentError::Timeout)
                } else {
                    miss(Miss::Transport(format!("opening the socket: {e}")))
                };
            }
            match e {
                // adbd answers "closed" when nothing listens on the name (sockets.cpp:635); its
                // other FAILs here are transport loss ("device offline ...", :940, :946)
                Error::ServiceRequested(inner)
                    if matches!(&*inner, Error::Fail(m) if m.as_slice() == b"closed") =>
                {
                    // nothing listens on the recorded name: usually the daemon is gone (idle TTL,
                    // reboot), so drop the record and later calls skip this round trip. adbd also
                    // answers `closed` when it kicks the transport (sockets.cpp:955-959, 100-111,
                    // 631-636), so the daemon may be alive: then the next `agent up` finds no
                    // record and starts another (low impact, documented). Only under the start
                    // guard (never while a start is writing a record) and only if the record is
                    // still the one we read
                    if let Some(_guard) = state.try_start_guard(serial)
                        && state.load(serial).is_some_and(|r| r.name == rec.name)
                    {
                        state.remove(serial);
                    }
                    miss(Miss::NoSocket(inner.to_string()))
                }
                Error::ServiceRequested(inner) if matches!(*inner, Error::Fail(_)) => {
                    miss(Miss::Transport(inner.to_string()))
                }
                Error::ServiceRequested(inner) => {
                    miss(Miss::Other(format!("opening the socket: {inner}")))
                }
                e => miss(Miss::Transport(e.to_string())),
            }
        })?;
    let left = deadline
        .remaining()
        .map_err(|_| ConnectError::Fatal(AgentError::Timeout))?;
    full_wait.set(left / 3 >= HANDSHAKE_BUDGET);
    let by = Deadline::after(HANDSHAKE_BUDGET.min(left / 3));
    io.set_deadline(Some(by));
    let mut client = Client::new(secret, nonce);
    let (mut buf, mut sent) = ([0u8; 1024], false);
    let (hello, est) = loop {
        let n = match io.read(&mut buf) {
            Ok(0) if sent => return Err(miss(Miss::BadProof)),
            Ok(0) => return Err(miss(Miss::Other("the agent refused the connection".into()))),
            Ok(n) => n,
            Err(e) if is_timeout(&e) => return Err(timed_out(&e)),
            Err(e) => return Err(miss(Miss::Other(e.to_string()))),
        };
        let mut out = Vec::new();
        let r = client.feed(&buf[..n], &mut out).map_err(|e| match e {
            AuthError::BadProof => miss(Miss::BadProof),
            AuthError::BadVersion(v) => miss(Miss::Version(format!("auth v{v}"))),
            e => miss(Miss::Other(format!("not an adb2 agent socket ({e:?})"))),
        })?;
        if !out.is_empty() {
            if !sent && let Some((op, p)) = early {
                client
                    .seal_early(op, 1, p, &mut out)
                    .map_err(|e| miss(Miss::Other(format!("{e:?}"))))?;
            }
            io.write_all(&out).map_err(|e| {
                if is_timeout(&e) {
                    timed_out(&e)
                } else {
                    miss(Miss::Other(e.to_string()))
                }
            })?;
            sent = true;
        }
        if let Some(x) = r {
            break x;
        }
    };
    if hello.version != PROTOCOL_VERSION {
        return Err(miss(Miss::Version(format!(
            "agent speaks v{}, client v{PROTOCOL_VERSION}",
            hello.version
        ))));
    }
    if hex(&hello.sha256) != rec.sha256 {
        return Err(miss(Miss::Mismatch("another executable".into())));
    }
    if hello.boot_id != rec.boot_id {
        return Err(miss(Miss::Mismatch("another boot".into())));
    }
    if !est.leftover.is_empty() && early.is_none() {
        return Err(miss(Miss::Other(
            "unexpected data after the handshake".into(),
        )));
    }
    let mut sess = AgentSession {
        io,
        dec: FrameDecoder::new(),
        ready: Default::default(),
        next_id: 1,
        path: rec.dev_path,
        abi: hello.abi,
        pushed: false,
        chan: Some(est.channel),
    };
    let early_reply = if early.is_some() {
        // the early request was id 1; its answer is the first frame, readable only now that the
        // agent's proof verified
        sess.next_id = 2;
        // the answer may already have arrived with the proof (it is in the channel's buffer)
        if let Some(c) = sess.chan.as_mut() {
            let ready = &mut sess.ready;
            c.feed(&[], |f| ready.push_back(f))
                .map_err(|e| miss(Miss::Other(format!("{e:?}"))))?;
        }
        // The reply is the work itself, so it gets more than the handshake, but not the whole call:
        // a daemon that wedges after the handshake must leave time for stock. If the wait ends
        // with budget left it is a miss (stock runs; GETPROP_MANY may run twice, which is
        // harmless because it only reads) and the daemon is marked hung.
        let left = deadline.remaining().unwrap_or_default();
        // a wait cut short by a small `--timeout` says nothing about the daemon: no hung mark
        let full_reply_wait = left / 2 >= REPLY_CAP;
        sess.io
            .set_deadline(Some(Deadline::after(REPLY_CAP.min(left / 2))));
        let f = sess.recv().map_err(|e| match e {
            AgentError::Timeout if deadline.remaining().is_err() => {
                ConnectError::Fatal(AgentError::Timeout)
            }
            AgentError::Timeout => {
                if full_reply_wait {
                    state.mark_hung(serial);
                }
                miss(Miss::Other(format!("no reply in time ({e})")))
            }
            e => miss(Miss::Other(e.to_string())),
        })?;
        Some(AgentSession::check(f, 1).map_err(|e| miss(Miss::Other(e.to_string())))?)
    } else {
        None
    };
    sess.io.set_deadline(None);
    state.clear_hung(serial);
    Ok((sess, early_reply))
}

/// The device directory that holds this host's secret: one per secret, so two hosts sharing a
/// device never overwrite each other's file.
fn secret_dir(secret: &[u8; 32]) -> String {
    format!("{REMOTE_DIR}/adb2-s-{}", &hex(&sha256(secret))[..8])
}

/// Deploy (hash/mode/owner checked), push the host secret (stdin, never argv; a 0700 dir and a
/// 0600 file) and start the daemon over `exec:`. The daemon prints one line when it accepts.
/// `ttl_secs` is the idle TTL for tests (the daemon's default is 10 minutes).
///
/// Adb2 runs no daemon when adbd is root ([`AgentError::Unsupported`], same rule as the exec agent).
#[allow(clippy::too_many_arguments)]
pub fn start(
    server: &Server,
    sel: &Selector,
    serial: &str,
    state: &StateDir,
    bin_for: &dyn Fn(&str) -> Option<Vec<u8>>,
    bin_stat: BinStat<'_>,
    deadline: Deadline,
    ttl_secs: Option<u64>,
) -> Result<Record, AgentError> {
    start_exclusive(
        server, sel, serial, state, bin_for, bin_stat, deadline, ttl_secs,
    )
    .map(|(rec, _)| rec)
}

/// [`start`] under the per-device start lock: a second starter waits for the first, then finds the
/// daemon it recorded and connects instead of starting another. `true`: this call started it.
#[allow(clippy::too_many_arguments)]
pub fn start_exclusive(
    server: &Server,
    sel: &Selector,
    serial: &str,
    state: &StateDir,
    bin_for: &dyn Fn(&str) -> Option<Vec<u8>>,
    bin_stat: BinStat<'_>,
    deadline: Deadline,
    ttl_secs: Option<u64>,
) -> Result<(Record, bool), AgentError> {
    start_bounded(
        server, sel, serial, state, bin_for, bin_stat, deadline, ttl_secs, None,
    )
}

/// [`start_exclusive`] that waits at most `lock_wait` for the start lock; past that it fails with
/// `Protocol("another start is in progress")` (a session falls back instead of timing out).
#[allow(clippy::too_many_arguments)]
pub fn start_bounded(
    server: &Server,
    sel: &Selector,
    serial: &str,
    state: &StateDir,
    bin_for: &dyn Fn(&str) -> Option<Vec<u8>>,
    bin_stat: BinStat<'_>,
    deadline: Deadline,
    ttl_secs: Option<u64>,
    lock_wait: Option<Duration>,
) -> Result<(Record, bool), AgentError> {
    let _guard = match lock_wait {
        None => state.start_guard(serial, deadline)?,
        Some(w) => state
            .start_guard(
                serial,
                Deadline::after(w.min(deadline.remaining().unwrap_or(w))),
            )
            .map_err(|e| match e {
                AgentError::Timeout if deadline.remaining().is_ok() => {
                    AgentError::Protocol("another start is in progress".into())
                }
                e => e,
            })?,
    };
    // whoever held the lock may have started it
    match connect(server, sel, serial, state, Some(bin_stat), deadline, None) {
        Ok(_) => {
            if let Some(rec) = state.load(serial) {
                return Ok((rec, false));
            }
        }
        Err(ConnectError::Fatal(e)) => return Err(e),
        Err(ConnectError::Miss(_)) => {}
    }
    start_unlocked(
        server, sel, serial, state, bin_for, bin_stat, deadline, ttl_secs,
    )
    .map(|r| (r, true))
}

#[allow(clippy::too_many_arguments)]
fn start_unlocked(
    server: &Server,
    sel: &Selector,
    serial: &str,
    state: &StateDir,
    bin_for: &dyn Fn(&str) -> Option<Vec<u8>>,
    bin_stat: BinStat<'_>,
    deadline: Deadline,
    ttl_secs: Option<u64>,
) -> Result<Record, AgentError> {
    let secret = state.secret()?;
    let abi = device_abi(server, sel, deadline)?;
    let triple = rust_triple_for_abi(&abi).ok_or_else(|| AgentError::NoBinary(abi.clone()))?;
    let bin = bin_for(triple).ok_or_else(|| AgentError::NoBinary(abi.clone()))?;
    let (bin_size, bin_mtime_ns) =
        bin_stat(triple).ok_or_else(|| AgentError::NoBinary(abi.clone()))?;
    let (path, _) = deploy(server, sel, &bin, deadline)?;
    let dir = secret_dir(&secret);
    let spath = format!("{dir}/secret");
    let via = PushRoute::pick(server, sel, deadline)?;
    let cmd = format!(
        "umask 077; mkdir -p {dir} && chmod 700 {dir} || exit 1; t={spath}.part.$$; {{ head -c 32 > $t && chmod 600 $t && mv $t {spath} ; }} || {{ rm -f $t; exit 1; }}"
    );
    let r = capture(server, sel, &cmd, Some(&secret), deadline, via)?;
    if via == PushRoute::ShellV2 && r.exit != Some(0) {
        return Err(AgentError::Protocol(format!(
            "pushing the secret failed (exit {:?}): {}",
            r.exit,
            String::from_utf8_lossy(&r.stderr).trim()
        )));
    }
    let ttl = ttl_secs.map_or(String::new(), |t| format!(" --ttl {t}"));
    let out = exec_capture(
        server,
        sel,
        &format!(
            "if [ \"$(id -u 2>/dev/null || echo 0)\" = 0 ]; then echo ROOT; else stat -c '%i %Y %s' {path}; exec {path} --listen {spath}{ttl}; fi"
        ),
        None,
        deadline,
    )?;
    let text = String::from_utf8_lossy(&out);
    if text.trim_start().starts_with("ROOT") {
        return Err(AgentError::Unsupported("adbd runs as root".into()));
    }
    let want = hex(&sha256(&bin));
    let mut dev_stat = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("adb2-agent listening ") {
            let f: Vec<&str> = rest.split_whitespace().collect();
            let [name, boot_id, sha] = f.as_slice() else {
                break;
            };
            if *sha != want || !name.starts_with(&format!("adb2-{}-", &want[..12])) {
                return Err(AgentError::Protocol(
                    "the daemon is not the binary that was deployed".into(),
                ));
            }
            let rec = Record {
                serial: serial.into(),
                name: (*name).into(),
                boot_id: (*boot_id).into(),
                sha256: want,
                triple: triple.into(),
                bin_size,
                bin_mtime_ns,
                dev_path: path,
                dev_stat: dev_stat.unwrap_or_default(),
            };
            state.store(&rec)?;
            return Ok(rec);
        }
        dev_stat = Some(line.trim().to_string());
    }
    Err(AgentError::Protocol(format!(
        "the resident agent did not start: {}",
        text.trim()
    )))
}

/// Stop the recorded daemon with an authenticated `SHUTDOWN`, then forget the record and remove
/// our secret directory on the device. `Ok(false)`: it was not running. The record is forgotten
/// only when the daemon is proven gone (it was shut down, or the name is not listening): a
/// refusal, a bad proof or another executable leaves it, so `down` can be retried.
pub fn stop(
    server: &Server,
    sel: &Selector,
    serial: &str,
    state: &StateDir,
    deadline: Deadline,
) -> Result<bool, AgentError> {
    let r = match connect(server, sel, serial, state, None, deadline, None) {
        Ok((mut s, _)) => {
            s.set_deadline(Some(deadline));
            s.call(OP_SHUTDOWN, &[])?;
            Ok(true)
        }
        Err(ConnectError::Fatal(e)) => return Err(e),
        Err(ConnectError::Miss(Miss::NoRecord)) => return Ok(false),
        Err(ConnectError::Miss(Miss::NoSocket(_))) => Ok(false),
        // the transport failed: nothing says the daemon is gone, so keep the record
        Err(ConnectError::Miss(Miss::Transport(m))) => {
            return Err(AgentError::Transport(Error::Status(m)));
        }
        Err(ConnectError::Miss(m)) => return Err(AgentError::Protocol(m.to_string())),
    };
    state.remove(serial);
    // best effort: the secret directory is ours alone (one per host secret); the agent binary is
    // content-addressed and shared, so it stays
    if let Ok(secret) = state.secret_existing()
        && let Ok(via) = PushRoute::pick(server, sel, deadline)
    {
        let _ = capture(
            server,
            sel,
            &format!("rm -rf {}", secret_dir(&secret)),
            None,
            deadline,
            via,
        );
    }
    r
}
