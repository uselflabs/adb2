//! `Transport::Server`: talk to Google's adb server over its smart socket.

use adb2_proto::shell::{self, Decoder};
use adb2_proto::smart::{
    self, LenDecoder, Reply, ReplyDecoder, ReplyError, Selector, TportDecoder, TportReply,
};
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Bound on connecting and on each setup reply. Streaming a command's output has no bound.
const SETUP_TIMEOUT: Duration = Duration::from_secs(5);
/// Exit code when the stream ends without an exit packet (`read_and_dump_protocol`,
/// `client/commandline.cpp:298`: "OpenSSH returns 255 on unexpected disconnection").
const NO_EXIT_PACKET: i32 = 255;
/// SIGPIPE + 128 (`client/commandline.cpp:308,313`).
const EXIT_WRITE_ERROR: i32 = 141;
const FEATURE_SHELL_V2: &str = "shell_v2";
/// The only `host:version` answer adb2 accepts: `OKAY`, length `0004`, version `0029` (41 =
/// `ADB_SERVER_VERSION`, adb.h:72; capture bench/probes/captures/c/conn1.s2c).
pub const SERVER_VERSION_REPLY: &[u8] = b"OKAY00040029";
/// The protocol version [`SERVER_VERSION_REPLY`] encodes (`adb.h` `ADB_SERVER_VERSION`).
pub const SERVER_VERSION: u32 = 0x29;

/// `strerror(0)`: what stock's `perror_str` appends after a clean EOF (errno is 0,
/// `adb_io.cpp:91-93`). Platform text: "Undefined error: 0" on macOS, "Success" on glibc.
fn strerror_0() -> String {
    #[cfg(unix)]
    {
        // SAFETY: strerror returns a NUL-terminated string that is valid until the next call.
        unsafe { std::ffi::CStr::from_ptr(libc::strerror(0)) }
            .to_string_lossy()
            .into_owned()
    }
    #[cfg(not(unix))]
    {
        "No error".to_owned() // MSVC strerror(0)
    }
}

/// An absolute point in time by which a whole request must be finished.
#[derive(Debug, Clone, Copy)]
pub struct Deadline(Instant);

impl Deadline {
    pub fn after(d: Duration) -> Self {
        Deadline(Instant::now() + d)
    }

    /// The deadline at a given instant (a whole-run budget that started before this call).
    pub fn at(t: Instant) -> Self {
        Deadline(t)
    }

    /// Time left, or a `TimedOut` error once it has passed. Never zero (a zero socket timeout
    /// means "block forever").
    pub fn remaining(&self) -> std::io::Result<Duration> {
        let left = self.0.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        Ok(left.max(Duration::from_millis(1)))
    }
}

/// The no-progress timer of a stream ran out (see [`Server::with_idle_timeout`]). It is the
/// payload of the `TimedOut` I/O error the stream returns; [`Error::idle_timeout`] finds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdleTimeout {
    /// The limit that passed with nothing received and, for a shell, no stdin written.
    pub idle_ms: u64,
    /// Payload bytes delivered to the caller before the stream went silent: the exec stream's
    /// bytes, or a shell's decoded stdout plus stderr (not the packet headers).
    pub bytes_received: u64,
}

impl std::fmt::Display for IdleTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "no data for {} ms ({} bytes received)",
            self.idle_ms, self.bytes_received
        )
    }
}

impl std::error::Error for IdleTimeout {}

/// How long one pump write may block before it reports the bytes accepted so far.
const WRITE_SLICE: Duration = Duration::from_millis(100);

/// `write_all` that, with `slices`, calls `progress` after every write that moved bytes. `slices`
/// means the socket has a send timeout ([`WRITE_SLICE`]), so a timed-out write is retried, not an
/// error: a device that stops reading makes no progress and the idle timer, not this loop, ends
/// the session. Without `slices` it is a plain `write_all` and `progress` is never called.
fn write_counting_progress(
    w: &mut TcpStream,
    mut b: &[u8],
    slices: bool,
    progress: impl Fn(),
) -> std::io::Result<()> {
    if !slices {
        return w.write_all(b);
    }
    while !b.is_empty() {
        match w.write(b) {
            Ok(0) => return Err(std::io::ErrorKind::WriteZero.into()),
            Ok(n) => {
                b = &b[n..];
                progress();
            }
            Err(e) if is_timeout(&e) || e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Forward `stdin` to the device as STDIN packets and end it with CLOSE_STDIN at EOF. The end of
/// input goes through the same retry loop as the data, so a send timeout cannot drop it.
fn pump(mut stdin: impl Read, mut writer: TcpStream, track_writes: bool, stamp: impl Fn()) {
    let mut buf = vec![0u8; 5 + 64 * 1024];
    loop {
        let n = match stdin.read(&mut buf[5..]) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => 0,
        };
        if n == 0 {
            let mut p = Vec::with_capacity(5);
            shell::encode_packet(shell::ID_CLOSE_STDIN, &[], &mut p);
            let _ = write_counting_progress(&mut writer, &p, track_writes, &stamp);
            return;
        }
        buf[0] = shell::ID_STDIN;
        buf[1..5].copy_from_slice(&(n as u32).to_le_bytes());
        if write_counting_progress(&mut writer, &buf[..5 + n], track_writes, &stamp).is_err() {
            return;
        }
    }
}

/// Bound the next stream read by what is left of the deadline and by the idle limit, whichever is
/// sooner. `Err(TimedOut)` once the deadline has passed. Best effort on the socket option: macOS
/// refuses setsockopt (EINVAL) once the peer's RST has arrived, and a readable stream must not
/// become an error.
fn arm_read(
    stream: &TcpStream,
    deadline: Option<Deadline>,
    idle: Option<Duration>,
) -> std::io::Result<()> {
    let left = match deadline {
        Some(d) => Some(d.remaining()?),
        None => None,
    };
    let t = match (left, idle) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    if t.is_some() {
        let _ = stream.set_read_timeout(t.map(|t| t.max(Duration::from_millis(1))));
    }
    Ok(())
}

/// The error for a read that timed out: the deadline's plain `TimedOut` when it has passed, else
/// the idle limit's [`IdleTimeout`].
fn read_timeout_error(
    deadline: Option<Deadline>,
    idle: Option<Duration>,
    received: u64,
) -> std::io::Error {
    match (deadline.map(|d| d.remaining()), idle) {
        (Some(Err(_)), _) | (_, None) => std::io::ErrorKind::TimedOut.into(),
        (_, Some(i)) => std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            IdleTimeout {
                idle_ms: i.as_millis() as u64,
                bytes_received: received,
            },
        ),
    }
}

/// True for the errors a socket read or write returns when its timeout fires.
pub fn is_timeout(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    )
}

#[derive(Debug)]
pub enum Error {
    /// Could not connect to the server (not running, wrong address).
    Connect(std::io::Error),
    Io(std::io::Error),
    /// The server answered FAIL with this message (raw bytes, not necessarily UTF-8).
    Fail(Vec<u8>),
    /// The server ended the stream where a reply was due. Callers see it as [`Error::Status`]
    /// when the failure is in a status read.
    Eof,
    /// A status read failed the way stock's `adb_status` reports it; the text is stock's, ready
    /// to print after `error: ` (`client/adb_client.cpp:134-153`).
    Status(String),
    /// `host:version` did not answer exactly [`SERVER_VERSION_REPLY`]. Stock kills and restarts a
    /// server of another version (`client/adb_client.cpp:308-333`); nothing has been written to
    /// the device, so the caller hands the whole command to stock.
    StaleServer(String),
    Protocol(String),
    /// A required feature is missing on the selected device.
    Unsupported(String),
    /// The failure happened at or after writing the service request. adbd starts the command
    /// before it answers (`create_local_service_socket`, adb.cpp:529, then READY at :543; the host
    /// relays OKAY only after READY, sockets.cpp:620-624), so the command may be running: callers
    /// must not retry it by other means.
    ServiceRequested(Box<Error>),
    /// Only from a [`Server::tag_feature_query_failures`] server: the failure is that of the
    /// `host-serial:<s>:features` query that `shell` makes first. Stock reports it differently
    /// from a later failure (`adb: <msg>` through `error_exit`, not `RemoteShell`'s `error: <msg>`),
    /// so a caller that prints stock's wording needs the stage.
    FeatureQuery(Box<Error>),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Connect(e) => write!(f, "cannot connect to server: {e}"),
            Error::Io(e) => write!(f, "i/o error: {e}"),
            Error::Fail(m) => write!(f, "{}", String::from_utf8_lossy(m)),
            Error::Eof => write!(f, "server closed the connection"),
            Error::Status(m) => write!(f, "{m}"),
            Error::StaleServer(m) => write!(f, "{m}"),
            Error::Protocol(m) => write!(f, "protocol error: {m}"),
            Error::Unsupported(feat) => write!(f, "device lacks feature {feat}"),
            Error::ServiceRequested(e) | Error::FeatureQuery(e) => write!(f, "{e}"),
        }
    }
}

impl Error {
    /// True if the service request was (or may have been) delivered. Only failures for which
    /// this is false are safe to hand to another client: nothing has run on the device.
    pub fn command_may_have_started(&self) -> bool {
        matches!(self, Error::ServiceRequested(_))
    }

    /// Set when the stream's no-progress timer ([`Server::with_idle_timeout`]) ended it, as
    /// opposed to the whole-run deadline or a setup cap.
    pub fn idle_timeout(&self) -> Option<IdleTimeout> {
        match self {
            Error::Io(e) => e.get_ref()?.downcast_ref::<IdleTimeout>().copied(),
            Error::ServiceRequested(e) | Error::FeatureQuery(e) => e.idle_timeout(),
            _ => None,
        }
    }

    /// True when a socket wait ran out (the request's deadline, or a setup cap).
    pub fn is_timeout(&self) -> bool {
        match self {
            Error::Io(e) | Error::Connect(e) => is_timeout(e),
            Error::ServiceRequested(e) | Error::FeatureQuery(e) => e.is_timeout(),
            _ => false,
        }
    }

    /// The message as bytes, for printing after `error: `: a server FAIL message is written raw,
    /// as stock does, whatever its encoding.
    pub fn message_bytes(&self) -> Vec<u8> {
        match self {
            Error::Fail(m) => m.clone(),
            Error::ServiceRequested(e) | Error::FeatureQuery(e) => e.message_bytes(),
            other => other.to_string().into_bytes(),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<ReplyError> for Error {
    fn from(e: ReplyError) -> Self {
        match e {
            // adb_status (client/adb_client.cpp:146-149)
            ReplyError::BadStatus([a, b, c, d]) => Error::Status(format!(
                "protocol fault (status {a:02x} {b:02x} {c:02x} {d:02x}?!)"
            )),
            other => Error::Protocol(format!("{other:?}")),
        }
    }
}

/// An adb server reachable over TCP.
#[derive(Debug, Clone)]
pub struct Server {
    addr: SocketAddr,
    /// When set, every wait (connect, each reply, the service OKAY) is bounded by what is left of
    /// it, in addition to the usual setup cap. See [`Server::with_deadline`].
    deadline: Option<Deadline>,
    /// No-progress limit on an open stream (exec / shell): see [`Server::with_idle_timeout`].
    idle: Option<Duration>,
    /// See [`Server::tag_feature_query_failures`].
    tag_features: bool,
}

/// One connection plus bytes already read past the last decoded reply.
#[derive(Debug)]
struct Conn {
    stream: TcpStream,
    pending: Vec<u8>,
    /// Cap on each wait (`None`: no cap of its own, only the deadline).
    cap: Option<Duration>,
    deadline: Option<Deadline>,
}

impl Conn {
    fn connect(addr: SocketAddr, deadline: Option<Deadline>) -> Result<Conn, Error> {
        let t = match deadline {
            Some(d) => SETUP_TIMEOUT.min(d.remaining().map_err(Error::Connect)?),
            None => SETUP_TIMEOUT,
        };
        let stream = TcpStream::connect_timeout(&addr, t).map_err(Error::Connect)?;
        // The server and stock adb both do this (`socket_spec_connect`, socket_spec.cpp:262-267).
        stream.set_nodelay(true)?;
        let c = Conn {
            stream,
            pending: Vec::new(),
            cap: Some(SETUP_TIMEOUT),
            deadline,
        };
        c.arm_write()?;
        Ok(c)
    }

    /// The timeout for the next wait: the cap and what is left of the deadline, whichever is less.
    fn wait_limit(&self) -> std::io::Result<Option<Duration>> {
        Ok(match (self.cap, self.deadline) {
            (Some(c), Some(d)) => Some(c.min(d.remaining()?)),
            (Some(c), None) => Some(c),
            (None, Some(d)) => Some(d.remaining()?),
            (None, None) => None,
        })
    }

    /// Arm the read timeout. An expired deadline is an error; a refused `setsockopt` is not
    /// (macOS answers EINVAL once the peer's RST has arrived, and the read then fails on its own).
    fn arm_read(&self) -> std::io::Result<()> {
        let _ = self.stream.set_read_timeout(self.wait_limit()?);
        Ok(())
    }

    fn arm_write(&self) -> std::io::Result<()> {
        let _ = self.stream.set_write_timeout(self.wait_limit()?);
        Ok(())
    }

    fn send_request(&mut self, payload: &str) -> Result<(), Error> {
        let mut buf = Vec::new();
        smart::encode_request(payload.as_bytes(), &mut buf)
            .map_err(|e| Error::Protocol(format!("request too long ({} bytes)", e.0)))?;
        self.arm_write()?;
        self.stream.write_all(&buf)?;
        Ok(())
    }

    /// Feed pending and then fresh bytes to `step` until it yields a value. A decoder that
    /// returns `None` has consumed everything it was given; any bytes it did not consume once it
    /// yields stay in `pending` for the next stage.
    fn wait<T>(
        &mut self,
        mut step: impl FnMut(&[u8]) -> Result<(usize, Option<T>), ReplyError>,
    ) -> Result<T, Error> {
        let mut buf = [0u8; 4096];
        loop {
            let chunk = if self.pending.is_empty() {
                self.arm_read()?;
                let n = self.stream.read(&mut buf)?;
                if n == 0 {
                    return Err(Error::Eof);
                }
                buf[..n].to_vec()
            } else {
                std::mem::take(&mut self.pending)
            };
            let (n, r) = step(&chunk)?;
            if let Some(v) = r {
                self.pending = chunk[n..].to_vec();
                return Ok(v);
            }
        }
    }

    fn expect_okay(&mut self) -> Result<(), Error> {
        let mut d = ReplyDecoder::new();
        let reply = match self.wait(|b| d.feed(b)) {
            Ok(r) => r,
            Err(Error::Eof) => {
                return Err(Error::Status(format!(
                    "protocol fault (couldn't read status): {}",
                    strerror_0()
                )));
            }
            Err(e) => return Err(e),
        };
        match reply {
            Reply::Okay => Ok(()),
            Reply::Fail(m) => Err(Error::Fail(m)),
        }
    }
}

impl Server {
    /// Connect and switch the connection to the selected device (`host:tport:..`).
    fn switch(&self, sel: &Selector) -> Result<(Conn, Option<u64>), Error> {
        crate::phase::mark("tcp_start");
        let mut c = Conn::connect(self.addr, self.deadline)?;
        crate::phase::mark("tcp_connected");
        let (service, reads_id) = smart::switch_service(sel);
        c.send_request(&service)?;
        let mut d = TportDecoder::new(reads_id);
        let transport_id = match c.wait(|b| d.feed(b))? {
            TportReply::Okay(id) => id,
            TportReply::Fail(m) => {
                return Err(Error::Fail(m));
            }
        };
        crate::phase::mark("tport_okay");
        Ok((c, transport_id))
    }

    /// The transport id of the device `sel` selects now (`host:tport:..`), so that several requests
    /// can be held to that one device: the server gives an id to one connection of one device
    /// (`transport.cpp` `acquire_one_transport`, android-17.0.0_r2). Nothing reaches the device.
    /// No device, or several, is the server's `FAIL` as an `Err`.
    pub fn transport_id(&self, sel: &Selector) -> Result<u64, Error> {
        match sel {
            Selector::TransportId(id) => Ok(*id),
            _ => self
                .switch(sel)?
                .1
                .ok_or_else(|| Error::Protocol("the server gave no transport id".into())),
        }
    }

    /// Open any device service (`exec:..`, `shell:..`) and hand back its raw byte stream. Reads
    /// and writes time out after `io_timeout`; an error before the service request is written
    /// means nothing ran.
    pub fn open_raw(
        &self,
        sel: &Selector,
        service: &str,
        io_timeout: Duration,
    ) -> Result<RawSession, Error> {
        self.check_version()?;
        self.open_raw_unchecked(sel, service, io_timeout)
    }

    /// [`open_raw`](Self::open_raw) without the `host:version` round trip. For a service whose
    /// failure costs nothing (the resident agent's `localabstract:`): if the server is stale or
    /// gone, the open fails and the caller takes a route that does check.
    pub fn open_raw_unchecked(
        &self,
        sel: &Selector,
        service: &str,
        io_timeout: Duration,
    ) -> Result<RawSession, Error> {
        let (mut c, _) = self.switch(sel)?;
        c.cap = Some(io_timeout);
        let started = |e: Error| Error::ServiceRequested(Box::new(e));
        c.send_request(service).map_err(started)?;
        c.expect_okay().map_err(started)?;
        crate::phase::mark("service_okay");
        Ok(RawSession {
            stream: c.stream,
            pending: c.pending,
            pos: 0,
            io_timeout,
            deadline: None,
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn new(addr: SocketAddr) -> Self {
        Self {
            addr,
            deadline: None,
            idle: None,
            tag_features: false,
        }
    }

    /// The same server, with every wait bounded by `d` (connect, each reply, the service OKAY).
    /// Running out is a timeout error ([`Error::is_timeout`]), never a stale-server verdict.
    pub fn with_deadline(&self, d: Deadline) -> Server {
        Server {
            deadline: Some(d),
            ..self.clone()
        }
    }

    /// The same server, with a no-progress limit on the streams it opens (`exec:`, shell): the
    /// timer restarts on every read (and, for a shell, on every stdin write), and when `idle` passes with nothing received (and no stdin written) the socket is
    /// shut down and the op fails with a timeout whose [`Error::idle_timeout`] is set. Independent
    /// of [`Server::with_deadline`] (the earlier of the two ends the stream). Default: none, like
    /// stock. Setup waits are not affected.
    pub fn with_idle_timeout(&self, idle: Duration) -> Server {
        Server {
            idle: Some(idle),
            ..self.clone()
        }
    }

    /// The same server, where a failed feature query in [`Server::open_shell`] comes back as
    /// [`Error::FeatureQuery`] so the caller can tell it from a failure of the service open.
    pub fn tag_feature_query_failures(&self) -> Server {
        Server {
            tag_features: true,
            ..self.clone()
        }
    }

    /// `host:version` on its own connection, as stock does before any other request
    /// (`__adb_check_server_version`, `client/adb_client.cpp:251-338`, called from `adb_connect` :358). Only
    /// the exact reply [`SERVER_VERSION_REPLY`] passes; every other outcome (older or newer
    /// version, FAIL, junk, EOF, a timeout) is [`Error::StaleServer`] and means: let stock decide
    /// (it kills and restarts the server, or starts one).
    pub fn check_version(&self) -> Result<(), Error> {
        let stale = |e: &dyn std::fmt::Display| Error::StaleServer(format!("host:version: {e}"));
        let mut c = Conn::connect(self.addr, self.deadline)?;
        c.send_request("host:version")?;
        let mut got = Vec::with_capacity(SERVER_VERSION_REPLY.len());
        let mut buf = [0u8; 64];
        while got.len() < SERVER_VERSION_REPLY.len() {
            c.arm_read()?;
            match c.stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => got.extend_from_slice(&buf[..n]),
                // out of time is not "stale": the caller must see a timeout
                // (also without a deadline: a silent server is a timeout, JSON mode reports it as such
                // instead of handing the command to a stock client that would block as long)
                Err(e) if is_timeout(&e) => return Err(Error::Io(e)),
                Err(e) => return Err(stale(&e)),
            }
            if !SERVER_VERSION_REPLY.starts_with(&got[..got.len().min(SERVER_VERSION_REPLY.len())])
            {
                break;
            }
        }
        if got == SERVER_VERSION_REPLY {
            Ok(())
        } else {
            // OKAY, a 4-hex length of 4, then the version as 4 hex digits: say which version it is.
            let version = got
                .strip_prefix(b"OKAY0004")
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u32::from_str_radix(h, 16).ok());
            match version {
                Some(v) => Err(Error::StaleServer(format!(
                    "adb server version {v} doesn't match this client ({})",
                    SERVER_VERSION
                ))),
                None => Err(stale(&String::from_utf8_lossy(&got))),
            }
        }
    }

    /// `host[-serial:..]:features` on its own connection (it cannot share the shell connection:
    /// a host service ends with the reply).
    pub fn features(&self, sel: &Selector) -> Result<Vec<u8>, Error> {
        let mut c = Conn::connect(self.addr, self.deadline)?;
        c.send_request(&smart::host_query(sel, "features"))?;
        c.expect_okay()?;
        let mut d = LenDecoder::new();
        c.wait(|b| d.feed(b))
    }

    /// `host[-serial:..]:get-serialno`: the serial of the device the selector resolves to. Answered
    /// by the adb server from its device list; nothing reaches the device. With no device, or
    /// several and no selector, the server answers FAIL with the reason (`adb.cpp:1503-1513`,
    /// `acquire_one_transport` ambiguity at `transport.cpp:1032`, android-17.0.0_r2), which is an
    /// `Err` here.
    pub fn serialno(&self, sel: &Selector) -> Result<String, Error> {
        let mut c = Conn::connect(self.addr, self.deadline)?;
        c.send_request(&smart::host_query(sel, "get-serialno"))?;
        c.expect_okay()?;
        let mut d = LenDecoder::new();
        let b = c.wait(|b| d.feed(b))?;
        Ok(String::from_utf8_lossy(&b).trim().to_owned())
    }

    /// Open `shell,v2` on one connection (`host:tport:` then the service; no version preflight),
    /// after checking that the device advertises `shell_v2` (ADR-0002 §1).
    pub fn open_shell(
        &self,
        sel: &Selector,
        term: Option<&str>,
        command: &str,
    ) -> Result<ShellSession, Error> {
        self.open_shell_with(sel, term, command, true)
    }

    /// As [`Server::open_shell`], optionally without the feature check. Only for measuring what
    /// the check costs; the CLI always gates.
    pub fn open_shell_with(
        &self,
        sel: &Selector,
        term: Option<&str>,
        command: &str,
        gate_on_features: bool,
    ) -> Result<ShellSession, Error> {
        self.check_version()?;
        if gate_on_features
            && !smart::has_feature(
                &self.features(sel).map_err(|e| {
                    if self.tag_features {
                        Error::FeatureQuery(Box::new(e))
                    } else {
                        e
                    }
                })?,
                FEATURE_SHELL_V2,
            )
        {
            return Err(Error::Unsupported(FEATURE_SHELL_V2.into()));
        }
        let (c, transport_id) = self.open_service(sel, &shell::shell_service(term, command))?;
        Ok(ShellSession {
            conn: c,
            transport_id,
            deadline: self.deadline,
            idle: self.idle,
        })
    }

    /// Does the device advertise `shell_v2`? One `host:features` round trip.
    pub fn supports_shell_v2(&self, sel: &Selector) -> Result<bool, Error> {
        Ok(smart::has_feature(&self.features(sel)?, FEATURE_SHELL_V2))
    }

    /// Open `shell,v2,raw:<command>` as a byte stream for adb2's own bulk traffic: no PTY on the
    /// device (adbd runs `exec:` on a raw-mode PTY, `daemon/services.cpp:398-400`, which costs
    /// ~7x throughput), separate stdout/stderr, an exit code, and a real CLOSE_STDIN. The caller
    /// must have checked [`Server::supports_shell_v2`]; this does not query features.
    pub fn open_shell_v2_raw(
        &self,
        sel: &Selector,
        command: &str,
        io_timeout: Duration,
    ) -> Result<ShellV2Raw, Error> {
        let io = self.open_raw(sel, &shell::shell_service(None, command), io_timeout)?;
        Ok(ShellV2Raw {
            io,
            demux: shell::Demux::new(STDERR_KEEP),
            out: Vec::new(),
            pos: 0,
            wbuf: Vec::new(),
            eof: false,
        })
    }

    /// Open `exec:` (the raw service behind `adb exec-out`): `host:tport:` then `service`, which
    /// is the whole `exec:<cmd>` string. Stock sends no feature query for it: a non-`host`
    /// service gets the `tport` switch from `_adb_connect` (`client/adb_client.cpp:171-181`), then
    /// the request (`client/commandline.cpp:1823-1824`), and nothing is ever written to the
    /// device afterwards (`exec-out` copies only device to stdout, `:1830-1834`).
    pub fn open_exec(&self, sel: &Selector, service: &str) -> Result<ExecSession, Error> {
        self.check_version()?;
        let (conn, _) = self.open_service(sel, service)?;
        Ok(ExecSession {
            conn,
            deadline: self.deadline,
            idle: self.idle,
        })
    }

    /// `host:devices` / `host:devices-l` on its own connection (`adb_query_command`,
    /// `client/commandline.cpp:1491-1499`). Returns the reply text exactly as the server sent it.
    /// The query is read-only, so any failure is safe to retry elsewhere.
    pub fn devices(&self, long: bool) -> Result<Vec<u8>, Error> {
        self.check_version()?;
        let mut c = Conn::connect(self.addr, self.deadline)?;
        c.send_request(smart::devices_service(long))?;
        c.expect_okay()?;
        let mut d = LenDecoder::new();
        c.wait(|b| d.feed(b))
    }

    /// `host:tport:` (or `host:transport-id:`), then `service`. Everything up to the service
    /// request is a failure that ran nothing; from the request on adbd may already have forked
    /// the command (see [`Error::ServiceRequested`]).
    fn open_service(&self, sel: &Selector, service: &str) -> Result<(Conn, Option<u64>), Error> {
        let (mut c, transport_id) = self.switch(sel)?;
        // Boundary: up to here a failure (including the 5 s setup timeout) means nothing ran, so the
        // caller may fall back to stock. From the request on, wait without a timeout, like stock's
        // blocking `adb_status` (adb_client.cpp:134-153), and report failures as ServiceRequested.
        c.cap = None;
        let started = |e: Error| Error::ServiceRequested(Box::new(e));
        c.send_request(service).map_err(started)?;
        c.expect_okay().map_err(started)?;
        Ok((c, transport_id))
    }
}

/// An open `exec:` service: the device's stdout as a raw byte stream, no framing, no exit code.
#[derive(Debug)]
pub struct ExecSession {
    conn: Conn,
    /// Inherited from the [`Server`] that opened it: the whole copy ends by then.
    deadline: Option<Deadline>,
    idle: Option<Duration>,
}

impl ExecSession {
    /// Copy everything the device sends to `out` until it closes the stream, flushing after each
    /// chunk. Like stock's `copy_to_file` (`client/commandline.cpp:394-436`): write errors are
    /// ignored and the stream is still drained, and a read error just ends the copy.
    pub fn copy_to(self, out: &mut impl Write) -> std::io::Result<()> {
        self.copy(out, false).map(|_| ())
    }

    /// As [`ExecSession::copy_to`], but reports how the copy ended, and with `stop_on_write_error`
    /// stops at the first write error instead of draining (JSON mode's output cap).
    ///
    /// With a deadline (see [`Server::with_deadline`]) a silent device ends the copy with a
    /// `TimedOut` error at that moment, so a caller can tell it from a clean end.
    pub fn copy(self, out: &mut impl Write, stop_on_write_error: bool) -> std::io::Result<CopyEnd> {
        let (deadline, idle) = (self.deadline, self.idle);
        let Conn {
            mut stream,
            pending,
            ..
        } = self.conn;
        // bytes that arrived in the same read as the service's OKAY count too
        let mut received = pending.len() as u64;
        // best effort: macOS refuses setsockopt (EINVAL) once the peer's RST has arrived, and a
        // stream that can still be read must not become an error. The deadline is also checked
        // against the clock before every read, and a dead socket fails its read at once.
        let _ = stream.set_read_timeout(None);
        let mut end = CopyEnd::default();
        if !pending.is_empty() && out.write_all(&pending).and_then(|()| out.flush()).is_err() {
            end.write_failed = true;
            if stop_on_write_error {
                return Ok(end);
            }
        }
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            if let Err(e) = arm_read(&stream, deadline, idle) {
                let _ = stream.shutdown(Shutdown::Both);
                return Err(e);
            }
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    received += n as u64;
                    if out.write_all(&buf[..n]).and_then(|()| out.flush()).is_err() {
                        end.write_failed = true;
                        if stop_on_write_error {
                            break;
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) if (deadline.is_some() || idle.is_some()) && is_timeout(&e) => {
                    let _ = stream.shutdown(Shutdown::Both);
                    return Err(read_timeout_error(deadline, idle, received));
                }
                Err(e) => {
                    end.read_error = Some(e);
                    break;
                }
            }
        }
        Ok(end)
    }
}

/// How [`ExecSession::copy`] ended.
#[derive(Debug, Default)]
pub struct CopyEnd {
    /// The read failed (reset, timeout) instead of reaching a clean EOF.
    pub read_error: Option<std::io::Error>,
    /// A write to `out` failed at least once.
    pub write_failed: bool,
}

/// An open `shell,v2` service.
pub struct ShellSession {
    conn: Conn,
    transport_id: Option<u64>,
    deadline: Option<Deadline>,
    idle: Option<Duration>,
}

impl ShellSession {
    /// Give up when `d` passes (default: wait forever, like stock). `run` then fails with
    /// `TimedOut`, so a caller can tell it from a command that ended.
    pub fn with_deadline(mut self, d: Deadline) -> Self {
        self.deadline = Some(d);
        self
    }

    /// Transport id the server reported (absent when the device was selected with `-t`).
    pub fn transport_id(&self) -> Option<u64> {
        self.transport_id
    }

    /// Pump the session: forward `stdin` as STDIN packets and close it with CLOSE_STDIN at EOF,
    /// write STDOUT/STDERR packets to `out`/`err` as they arrive (flushed per packet), and return
    /// the device exit code (255 when the stream ends without one).
    ///
    /// Stock ignores write errors on stdout/stderr and keeps draining (`commandline.h:55-63`,
    /// `returnErrors` is false unless `--exit-on-write-error`); `stop_on_write_error` selects the
    /// latter, returning 141.
    pub fn run(
        self,
        stdin: impl Read + Send + 'static,
        out: &mut impl Write,
        err: &mut impl Write,
        stop_on_write_error: bool,
    ) -> std::io::Result<i32> {
        self.run_outcome(stdin, out, err, stop_on_write_error)
            .map(|o| o.code)
    }

    /// As [`ShellSession::run`], but says whether the code came from the device.
    pub fn run_outcome(
        self,
        stdin: impl Read + Send + 'static,
        out: &mut impl Write,
        err: &mut impl Write,
        stop_on_write_error: bool,
    ) -> std::io::Result<ShellOutcome> {
        let ShellSession {
            conn,
            deadline,
            idle,
            ..
        } = self;
        let Conn {
            mut stream,
            pending,
            ..
        } = conn;
        // best effort, see `ExecSession::copy`
        let _ = stream.set_read_timeout(None);
        let _ = stream.set_write_timeout(None);

        // A command that reads stdin and prints nothing until EOF (`cat > f`) is making progress
        // while the pump writes: the idle timer counts the last successful STDIN write too.
        let base = Instant::now();
        let stdin_progress = Arc::new(AtomicU64::new(0));
        let pump_progress = stdin_progress.clone();
        let track_writes = idle.is_some();
        if track_writes {
            // A blocking write of a 64 KiB packet returns only when the local kernel has accepted
            // all of it, which hides a slow but steady reader from the idle timer. With a send
            // timeout the write returns the bytes accepted so far. Only this clone writes; the reader sets
            // read timeouts only.
            let _ = stream.set_write_timeout(Some(WRITE_SLICE));
        }

        let writer = stream.try_clone()?;
        // Detached on purpose: it may sit in a blocking stdin read until the process exits
        // (stock does the same, `commandline.cpp:692`).
        let stamp = move || {
            pump_progress.store(base.elapsed().as_millis() as u64, Ordering::Relaxed);
        };
        std::thread::spawn(move || pump(stdin, writer, track_writes, stamp));

        let mut dec = Decoder::new();
        let mut code = NO_EXIT_PACKET;
        let mut exit_seen = false;
        let mut read_failed = false;
        let mut stopped = false;
        // decoded stdout + stderr handed to the caller: what `IdleTimeout::bytes_received` reports
        let delivered = std::cell::Cell::new(0u64);
        let mut handle = |chunk: &[u8]| {
            dec.feed(chunk, |id, data| match id {
                shell::ID_STDOUT | shell::ID_STDERR => {
                    delivered.set(delivered.get() + data.len() as u64);
                    let ok = if id == shell::ID_STDOUT {
                        out.write_all(data).and_then(|()| out.flush())
                    } else {
                        err.write_all(data).and_then(|()| err.flush())
                    }
                    .is_ok();
                    if !ok && stop_on_write_error {
                        stopped = true;
                    }
                }
                shell::ID_EXIT => {
                    if let Some(&b) = data.first() {
                        code = i32::from(b);
                        exit_seen = true;
                    }
                }
                _ => {}
            });
            stopped
        };
        if !pending.is_empty() && handle(&pending) {
            let _ = stream.shutdown(Shutdown::Both);
            return Ok(ShellOutcome {
                code: EXIT_WRITE_ERROR,
                exit_seen: false,
                read_failed: false,
                write_stopped: true,
            });
        }
        let mut buf = vec![0u8; 64 * 1024];
        let mut last_read = Instant::now();
        // time since the last sign of life in either direction
        let quiet_for = |last_read: Instant| {
            let stdin_at = base + Duration::from_millis(stdin_progress.load(Ordering::Relaxed));
            Instant::now().saturating_duration_since(last_read.max(stdin_at))
        };
        loop {
            let idle_left = idle.map(|i| i.saturating_sub(quiet_for(last_read)));
            if let Err(e) = arm_read(&stream, deadline, idle_left) {
                let _ = stream.shutdown(Shutdown::Both);
                return Err(e);
            }
            let n = match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    last_read = Instant::now();
                    n
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) if (deadline.is_some() || idle.is_some()) && is_timeout(&e) => {
                    // stdin moved while this read waited: not idle yet, wait for the rest of the window
                    if idle.is_some_and(|i| quiet_for(last_read) < i)
                        && deadline.is_none_or(|d| d.remaining().is_ok())
                    {
                        continue;
                    }
                    let _ = stream.shutdown(Shutdown::Both);
                    return Err(read_timeout_error(deadline, idle, delivered.get()));
                }
                // stock: `Read()` false on error ends the loop (shell_service_protocol.cpp:33-36)
                Err(_) => {
                    read_failed = true;
                    break;
                }
            };
            if handle(&buf[..n]) {
                let _ = stream.shutdown(Shutdown::Both);
                return Ok(ShellOutcome {
                    code: EXIT_WRITE_ERROR,
                    exit_seen: false,
                    read_failed: false,
                    write_stopped: true,
                });
            }
        }
        let _ = stream.shutdown(Shutdown::Both);
        Ok(ShellOutcome {
            code,
            exit_seen,
            read_failed,
            write_stopped: false,
        })
    }
}

/// How a shell session ended (see [`ShellSession::run_outcome`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellOutcome {
    /// The exit code stock would return: the device's, 255 without an exit packet, 141 after a
    /// stopped write.
    pub code: i32,
    /// An exit packet arrived, so `code` is the device command's own status.
    pub exit_seen: bool,
    /// The stream ended with a read error rather than a clean EOF.
    pub read_failed: bool,
    /// The session was stopped because a write failed (`stop_on_write_error`).
    pub write_stopped: bool,
}

/// The byte stream of an open service. Bytes the server sent right behind OKAY are served first.
pub struct RawSession {
    stream: TcpStream,
    pending: Vec<u8>,
    pos: usize,
    io_timeout: Duration,
    deadline: Option<Deadline>,
}

impl RawSession {
    /// Bound every following read and write by `d` (replaces the per-call timeout).
    /// With `None` the per-call timeout given to `open_raw` applies again.
    pub fn set_deadline(&mut self, d: Option<Deadline>) {
        self.deadline = d;
        if d.is_none() {
            let _ = self.stream.set_read_timeout(Some(self.io_timeout));
            let _ = self.stream.set_write_timeout(Some(self.io_timeout));
        }
    }

    fn arm(&self, read: bool) -> std::io::Result<()> {
        let t = match self.deadline {
            Some(d) => d.remaining()?,
            None => return Ok(()),
        };
        // best effort, see `Conn::arm_read`
        let _ = if read {
            self.stream.set_read_timeout(Some(t))
        } else {
            self.stream.set_write_timeout(Some(t))
        };
        Ok(())
    }

    /// Read until the service ends (or the deadline passes: `TimedOut`).
    pub fn read_to_end_vec(&mut self) -> std::io::Result<Vec<u8>> {
        let mut v = Vec::new();
        self.read_to_end(&mut v)?;
        Ok(v)
    }

    pub fn io_timeout(&self) -> Duration {
        self.io_timeout
    }
}

impl Read for RawSession {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos < self.pending.len() {
            let n = buf.len().min(self.pending.len() - self.pos);
            buf[..n].copy_from_slice(&self.pending[self.pos..self.pos + n]);
            self.pos += n;
            return Ok(n);
        }
        self.arm(true)?;
        self.stream.read(buf)
    }
}

impl Write for RawSession {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.arm(false)?;
        self.stream.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

/// Stderr kept for error messages from a [`ShellV2Raw`] stream.
const STDERR_KEEP: usize = 4096;

/// A `shell,v2,raw:` service as plain `Read`/`Write`: reads yield the command's stdout, writes
/// become STDIN packets. Stderr (capped) and the exit code are kept aside.
pub struct ShellV2Raw {
    io: RawSession,
    demux: shell::Demux,
    out: Vec<u8>,
    pos: usize,
    wbuf: Vec<u8>,
    eof: bool,
}

impl ShellV2Raw {
    /// Bound every following read and write by `d`.
    pub fn set_deadline(&mut self, d: Option<Deadline>) {
        self.io.set_deadline(d);
    }

    /// Send CLOSE_STDIN (`shell_protocol.h` kIdCloseStdin): the device command sees EOF.
    pub fn close_stdin(&mut self) -> std::io::Result<()> {
        self.wbuf.clear();
        shell::encode_packet(shell::ID_CLOSE_STDIN, &[], &mut self.wbuf);
        self.io.write_all(&self.wbuf)
    }

    /// The command's exit code, once its exit packet has been read.
    pub fn exit_code(&self) -> Option<u8> {
        self.demux.exit()
    }

    /// The first bytes the command wrote to stderr.
    pub fn stderr(&self) -> &[u8] {
        self.demux.stderr()
    }

    /// Read stdout to the end of the stream, straight into one buffer.
    pub fn read_stdout_to_end(&mut self) -> std::io::Result<Vec<u8>> {
        let mut v = self.out.split_off(self.pos);
        self.out.clear();
        self.pos = 0;
        let mut buf = vec![0u8; 64 * 1024];
        while !self.eof {
            let n = self.io.read(&mut buf)?;
            self.note(n, &buf[..n], &mut v)?;
        }
        Ok(v)
    }

    fn note(&mut self, n: usize, chunk: &[u8], out: &mut Vec<u8>) -> std::io::Result<()> {
        if n == 0 {
            self.eof = true;
            if self.demux.is_mid_packet() {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
        } else {
            self.demux.feed(chunk, out);
        }
        Ok(())
    }
}

impl Read for ShellV2Raw {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if self.pos < self.out.len() {
                let n = buf.len().min(self.out.len() - self.pos);
                buf[..n].copy_from_slice(&self.out[self.pos..self.pos + n]);
                self.pos += n;
                return Ok(n);
            }
            if self.eof {
                return Ok(0);
            }
            self.out.clear();
            self.pos = 0;
            let mut raw = [0u8; 16 * 1024];
            let n = self.io.read(&mut raw)?;
            let mut out = std::mem::take(&mut self.out);
            let r = self.note(n, &raw[..n], &mut out);
            self.out = out;
            r?;
        }
    }
}

impl Write for ShellV2Raw {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.wbuf.clear();
        shell::encode_stdin(buf, &mut self.wbuf);
        self.io.write_all(&self.wbuf)?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.io.flush()
    }
}

/// `host:track-devices`: the server pushes the full device list (`serial\tstate\n` lines) once on
/// connect and again on every change.
pub struct DeviceTracker {
    conn: Conn,
}

impl Server {
    pub fn track_devices(&self) -> Result<DeviceTracker, Error> {
        self.check_version()?;
        let mut c = Conn::connect(self.addr, self.deadline)?;
        c.send_request("host:track-devices")?;
        c.expect_okay()?;
        // Setup is over: the deadline bounded getting here, not the endless stream of changes.
        c.cap = None;
        c.deadline = None;
        Ok(DeviceTracker { conn: c })
    }
}

impl DeviceTracker {
    /// Bound each wait for the next list (None: wait forever, the steady state).
    pub fn set_timeout(&mut self, t: Option<Duration>) -> Result<(), Error> {
        self.conn.cap = t;
        Ok(())
    }

    /// Block until the next list arrives.
    pub fn next_list(&mut self) -> Result<Vec<u8>, Error> {
        let mut d = LenDecoder::new();
        self.conn.wait(|b| d.feed(b))
    }
}

impl Server {
    /// `host:devices` once: `serial\tstate\n` lines (the track-devices cache's fallback).
    pub fn devices_timeout(&self, timeout: Duration) -> Result<Vec<u8>, Error> {
        self.check_version()?;
        let mut c = Conn::connect(self.addr, self.deadline)?;
        c.cap = Some(timeout);
        c.send_request("host:devices")?;
        c.expect_okay()?;
        let mut d = LenDecoder::new();
        c.wait(|b| d.feed(b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A send timeout must not drop the data: with the peer not reading for longer than
    /// [`WRITE_SLICE`] a plain `write_all` fails with `WouldBlock`, `write_counting_progress`
    /// retries until the peer drains and every byte, the CLOSE_STDIN packet included, arrives.
    #[test]
    fn a_send_timeout_is_retried_not_dropped() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut w = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (mut peer, _) = l.accept().unwrap();
        // fill both kernel buffers while the peer does not read
        w.set_nonblocking(true).unwrap();
        let chunk = vec![0u8; 65536];
        let mut filled = 0usize;
        loop {
            let mut moved = 0;
            while let Ok(n) = w.write(&chunk) {
                moved += n;
            }
            while let Ok(n) = w.write(&chunk[..1]) {
                moved += n;
            }
            filled += moved;
            std::thread::sleep(Duration::from_millis(100));
            if moved == 0 {
                break;
            }
        }
        w.set_nonblocking(false).unwrap();
        w.set_write_timeout(Some(WRITE_SLICE)).unwrap();
        // the plain call loses the packet's bytes to the timeout
        assert!(w.write_all(b"\x04\0\0\0\0").is_err());
        let mut close = Vec::new();
        shell::encode_packet(shell::ID_CLOSE_STDIN, &[], &mut close);
        // after four slices of silence the peer drains everything until EOF
        let reader = std::thread::spawn(move || {
            std::thread::sleep(WRITE_SLICE * 4);
            let mut all = Vec::new();
            peer.read_to_end(&mut all).unwrap();
            all
        });
        let stamps = std::cell::Cell::new(0);
        write_counting_progress(&mut w, &close, true, || stamps.set(stamps.get() + 1)).unwrap();
        drop(w);
        let all = reader.join().unwrap();
        assert!(stamps.get() >= 1);
        assert_eq!(&all[all.len() - close.len()..], &close[..]);
        assert!(all.len() >= filled);
    }

    /// Fill both kernel buffers of a connected pair while the peer does not read; returns the
    /// writer (with the pump's send timeout), the peer and the bytes queued.
    fn full_pair() -> (TcpStream, TcpStream, usize) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut w = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (peer, _) = l.accept().unwrap();
        w.set_nonblocking(true).unwrap();
        let chunk = vec![0u8; 65536];
        let mut filled = 0usize;
        loop {
            let mut moved = 0;
            while let Ok(n) = w.write(&chunk) {
                moved += n;
            }
            while let Ok(n) = w.write(&chunk[..1]) {
                moved += n;
            }
            filled += moved;
            std::thread::sleep(Duration::from_millis(100));
            if moved == 0 {
                break;
            }
        }
        w.set_nonblocking(false).unwrap();
        w.set_write_timeout(Some(WRITE_SLICE)).unwrap();
        (w, peer, filled)
    }

    /// The end of input must reach the device even when the first thing the pump writes meets a
    /// full socket: with an empty stdin CLOSE_STDIN is that first write, and a plain `write_all`
    /// at the call site would lose it to the send timeout.
    #[test]
    fn close_stdin_survives_a_full_socket() {
        let (w, mut peer, filled) = full_pair();
        let reader = std::thread::spawn(move || {
            std::thread::sleep(WRITE_SLICE * 4);
            let mut all = Vec::new();
            peer.read_to_end(&mut all).unwrap();
            all
        });
        pump(std::io::empty(), w, true, || {});
        let all = reader.join().unwrap();
        assert!(all.len() >= filled + 5);
        assert_eq!(&all[all.len() - 5..], b"\x04\0\0\0\0");
    }
}
