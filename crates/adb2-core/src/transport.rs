//! `Transport::Server`: talk to Google's adb server over its smart socket.

use adb2_proto::shell::{self, Decoder};
use adb2_proto::smart::{
    self, LenDecoder, Reply, ReplyDecoder, ReplyError, Selector, TportDecoder, TportReply,
};
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// Bound on connecting and on each setup reply. Streaming a command's output has no bound.
const SETUP_TIMEOUT: Duration = Duration::from_secs(5);
/// Exit code when the stream ends without an exit packet (`read_and_dump_protocol`,
/// `client/commandline.cpp:298`: "OpenSSH returns 255 on unexpected disconnection").
const NO_EXIT_PACKET: i32 = 255;
/// SIGPIPE + 128 (`client/commandline.cpp:308,313`).
const EXIT_WRITE_ERROR: i32 = 141;
const FEATURE_SHELL_V2: &str = "shell_v2";

/// An absolute point in time by which a whole request must be finished.
#[derive(Debug, Clone, Copy)]
pub struct Deadline(Instant);

impl Deadline {
    pub fn after(d: Duration) -> Self {
        Deadline(Instant::now() + d)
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
    /// The server answered FAIL with this message.
    Fail(String),
    Protocol(String),
    /// A required feature is missing on the selected device.
    Unsupported(String),
    /// The failure happened at or after writing the service request. adbd starts the command
    /// before it answers (`create_local_service_socket`, adb.cpp:529, then READY at :543; the host
    /// relays OKAY only after READY, sockets.cpp:620-624), so the command may be running: callers
    /// must not retry it by other means.
    ServiceRequested(Box<Error>),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Connect(e) => write!(f, "cannot connect to server: {e}"),
            Error::Io(e) => write!(f, "i/o error: {e}"),
            Error::Fail(m) => write!(f, "{m}"),
            Error::Protocol(m) => write!(f, "protocol error: {m}"),
            Error::Unsupported(feat) => write!(f, "device lacks feature {feat}"),
            Error::ServiceRequested(e) => write!(f, "{e}"),
        }
    }
}

impl Error {
    /// True if the service request was (or may have been) delivered. Only failures for which
    /// this is false are safe to hand to another client: nothing has run on the device.
    pub fn command_may_have_started(&self) -> bool {
        matches!(self, Error::ServiceRequested(_))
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
        Error::Protocol(format!("{e:?}"))
    }
}

/// An adb server reachable over TCP.
#[derive(Debug, Clone)]
pub struct Server {
    addr: SocketAddr,
}

/// One connection plus bytes already read past the last decoded reply.
struct Conn {
    stream: TcpStream,
    pending: Vec<u8>,
}

impl Conn {
    fn connect(addr: SocketAddr) -> Result<Conn, Error> {
        let stream = TcpStream::connect_timeout(&addr, SETUP_TIMEOUT).map_err(Error::Connect)?;
        // The server and stock adb both do this (`socket_spec_connect`, socket_spec.cpp:262-267).
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(SETUP_TIMEOUT))?;
        stream.set_write_timeout(Some(SETUP_TIMEOUT))?;
        Ok(Conn {
            stream,
            pending: Vec::new(),
        })
    }

    fn send_request(&mut self, payload: &str) -> Result<(), Error> {
        let mut buf = Vec::new();
        smart::encode_request(payload.as_bytes(), &mut buf)
            .map_err(|e| Error::Protocol(format!("request too long ({} bytes)", e.0)))?;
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
                let n = self.stream.read(&mut buf)?;
                if n == 0 {
                    return Err(Error::Protocol("server closed the connection".into()));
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
        match self.wait(|b| d.feed(b))? {
            Reply::Okay => Ok(()),
            Reply::Fail(m) => Err(Error::Fail(String::from_utf8_lossy(&m).into_owned())),
        }
    }
}

impl Server {
    /// Connect and switch the connection to the selected device (`host:tport:..`).
    fn switch(&self, sel: &Selector) -> Result<(Conn, Option<u64>), Error> {
        let mut c = Conn::connect(self.addr)?;
        let (service, reads_id) = smart::switch_service(sel);
        c.send_request(&service)?;
        let mut d = TportDecoder::new(reads_id);
        let transport_id = match c.wait(|b| d.feed(b))? {
            TportReply::Okay(id) => id,
            TportReply::Fail(m) => {
                return Err(Error::Fail(String::from_utf8_lossy(&m).into_owned()));
            }
        };
        Ok((c, transport_id))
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
        let (mut c, _) = self.switch(sel)?;
        c.stream.set_read_timeout(Some(io_timeout))?;
        c.stream.set_write_timeout(Some(io_timeout))?;
        let started = |e: Error| Error::ServiceRequested(Box::new(e));
        c.send_request(service).map_err(started)?;
        c.expect_okay().map_err(started)?;
        Ok(RawSession {
            stream: c.stream,
            pending: c.pending,
            pos: 0,
            io_timeout,
            deadline: None,
        })
    }

    pub fn new(addr: SocketAddr) -> Self {
        Self { addr }
    }

    /// `host[-serial:..]:features` on its own connection (it cannot share the shell connection:
    /// a host service ends with the reply).
    pub fn features(&self, sel: &Selector) -> Result<Vec<u8>, Error> {
        let mut c = Conn::connect(self.addr)?;
        c.send_request(&smart::host_query(sel, "features"))?;
        c.expect_okay()?;
        let mut d = LenDecoder::new();
        c.wait(|b| d.feed(b))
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
        if gate_on_features && !smart::has_feature(&self.features(sel)?, FEATURE_SHELL_V2) {
            return Err(Error::Unsupported(FEATURE_SHELL_V2.into()));
        }
        let (mut c, transport_id) = self.switch(sel)?;
        // Boundary: up to here a failure (including the 5 s setup timeout) means nothing ran, so the
        // caller may fall back to stock. From the request on, wait without a timeout, like stock's
        // blocking `adb_status` (adb_client.cpp:134-153), and report failures as ServiceRequested.
        c.stream.set_read_timeout(None)?;
        let started = |e: Error| Error::ServiceRequested(Box::new(e));
        c.send_request(&shell::shell_service(term, command))
            .map_err(started)?;
        c.expect_okay().map_err(started)?;
        Ok(ShellSession {
            conn: c,
            transport_id,
            deadline: None,
        })
    }
}

/// An open `shell,v2` service.
pub struct ShellSession {
    conn: Conn,
    transport_id: Option<u64>,
    deadline: Option<Deadline>,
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
        mut stdin: impl Read + Send + 'static,
        out: &mut impl Write,
        err: &mut impl Write,
        stop_on_write_error: bool,
    ) -> std::io::Result<i32> {
        let ShellSession { conn, deadline, .. } = self;
        let Conn {
            mut stream,
            pending,
        } = conn;
        stream.set_read_timeout(None)?;
        stream.set_write_timeout(None)?;

        let mut writer = stream.try_clone()?;
        // Detached on purpose: it may sit in a blocking stdin read until the process exits
        // (stock does the same, `commandline.cpp:692`).
        std::thread::spawn(move || {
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
                    let _ = writer.write_all(&p);
                    return;
                }
                buf[0] = shell::ID_STDIN;
                buf[1..5].copy_from_slice(&(n as u32).to_le_bytes());
                if writer.write_all(&buf[..5 + n]).is_err() {
                    return;
                }
            }
        });

        let mut dec = Decoder::new();
        let mut code = NO_EXIT_PACKET;
        let mut stopped = false;
        let mut handle = |chunk: &[u8]| {
            dec.feed(chunk, |id, data| match id {
                shell::ID_STDOUT | shell::ID_STDERR => {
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
                    }
                }
                _ => {}
            });
            stopped
        };
        if !pending.is_empty() && handle(&pending) {
            let _ = stream.shutdown(Shutdown::Both);
            return Ok(EXIT_WRITE_ERROR);
        }
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            if let Some(d) = deadline {
                match d.remaining() {
                    Ok(t) => stream.set_read_timeout(Some(t))?,
                    Err(e) => {
                        let _ = stream.shutdown(Shutdown::Both);
                        return Err(e);
                    }
                }
            }
            let n = match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) if deadline.is_some() && is_timeout(&e) => {
                    let _ = stream.shutdown(Shutdown::Both);
                    return Err(std::io::ErrorKind::TimedOut.into());
                }
                // stock: `Read()` false on error ends the loop (shell_service_protocol.cpp:33-36)
                Err(_) => break,
            };
            if handle(&buf[..n]) {
                let _ = stream.shutdown(Shutdown::Both);
                return Ok(EXIT_WRITE_ERROR);
            }
        }
        let _ = stream.shutdown(Shutdown::Both);
        Ok(code)
    }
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
        if read {
            self.stream.set_read_timeout(Some(t))
        } else {
            self.stream.set_write_timeout(Some(t))
        }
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

/// `host:track-devices`: the server pushes the full device list (`serial\tstate\n` lines) once on
/// connect and again on every change.
pub struct DeviceTracker {
    conn: Conn,
}

impl Server {
    pub fn track_devices(&self) -> Result<DeviceTracker, Error> {
        let mut c = Conn::connect(self.addr)?;
        c.send_request("host:track-devices")?;
        c.expect_okay()?;
        c.stream.set_read_timeout(None)?;
        Ok(DeviceTracker { conn: c })
    }
}

impl DeviceTracker {
    /// Bound each wait for the next list (None: wait forever, the steady state).
    pub fn set_timeout(&mut self, t: Option<Duration>) -> Result<(), Error> {
        self.conn.stream.set_read_timeout(t)?;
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
    pub fn devices(&self, timeout: Duration) -> Result<Vec<u8>, Error> {
        let mut c = Conn::connect(self.addr)?;
        c.stream.set_read_timeout(Some(timeout))?;
        c.send_request("host:devices")?;
        c.expect_okay()?;
        let mut d = LenDecoder::new();
        c.wait(|b| d.feed(b))
    }
}
