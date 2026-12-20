//! `Transport::Server`: talk to Google's adb server over its smart socket.

use adb2_proto::shell::{self, Decoder};
use adb2_proto::smart::{
    self, LenDecoder, Reply, ReplyDecoder, ReplyError, Selector, TportDecoder, TportReply,
};
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::time::Duration;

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
            Error::ServiceRequested(e) => write!(f, "{e}"),
        }
    }
}

fn is_timeout_kind(k: std::io::ErrorKind) -> bool {
    matches!(
        k,
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    )
}

impl Error {
    /// A connect or setup read hit the 5 s bound (`SETUP_TIMEOUT`).
    pub fn is_timeout(&self) -> bool {
        match self {
            Error::Connect(e) | Error::Io(e) => is_timeout_kind(e.kind()),
            Error::ServiceRequested(e) => e.is_timeout(),
            _ => false,
        }
    }

    /// True if the service request was (or may have been) delivered. Only failures for which
    /// this is false are safe to hand to another client: nothing has run on the device.
    pub fn command_may_have_started(&self) -> bool {
        matches!(self, Error::ServiceRequested(_))
    }

    /// The message as bytes, for printing after `error: `: a server FAIL message is written raw,
    /// as stock does, whatever its encoding.
    pub fn message_bytes(&self) -> Vec<u8> {
        match self {
            Error::Fail(m) => m.clone(),
            Error::ServiceRequested(e) => e.message_bytes(),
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
}

/// One connection plus bytes already read past the last decoded reply.
#[derive(Debug)]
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
    pub fn new(addr: SocketAddr) -> Self {
        Self { addr }
    }

    /// `host:version` on its own connection, as stock does before any other request
    /// (`__adb_check_server_version`, `client/adb_client.cpp:251-338`, called from `adb_connect` :358). Only
    /// the exact reply [`SERVER_VERSION_REPLY`] passes; every other outcome (older or newer
    /// version, FAIL, junk, EOF, a timeout) is [`Error::StaleServer`] and means: let stock decide
    /// (it kills and restarts the server, or starts one).
    pub fn check_version(&self) -> Result<(), Error> {
        let stale = |e: &dyn std::fmt::Display| Error::StaleServer(format!("host:version: {e}"));
        let mut c = Conn::connect(self.addr)?;
        c.send_request("host:version")?;
        let mut got = Vec::with_capacity(SERVER_VERSION_REPLY.len());
        let mut buf = [0u8; 64];
        while got.len() < SERVER_VERSION_REPLY.len() {
            match c.stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => got.extend_from_slice(&buf[..n]),
                // A silent server is a timeout, not a stale one: JSON mode reports it (exit 30)
                // instead of handing the command to a stock client that would block as long.
                Err(e) if is_timeout_kind(e.kind()) => return Err(Error::Io(e)),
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
            Err(stale(&String::from_utf8_lossy(&got)))
        }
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
        self.check_version()?;
        if gate_on_features && !smart::has_feature(&self.features(sel)?, FEATURE_SHELL_V2) {
            return Err(Error::Unsupported(FEATURE_SHELL_V2.into()));
        }
        let (c, transport_id) = self.open_service(sel, &shell::shell_service(term, command))?;
        Ok(ShellSession {
            conn: c,
            transport_id,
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
        Ok(ExecSession { conn })
    }

    /// `host:devices` / `host:devices-l` on its own connection (`adb_query_command`,
    /// `client/commandline.cpp:1491-1499`). Returns the reply text exactly as the server sent it.
    /// The query is read-only, so any failure is safe to retry elsewhere.
    pub fn devices(&self, long: bool) -> Result<Vec<u8>, Error> {
        self.check_version()?;
        let mut c = Conn::connect(self.addr)?;
        c.send_request(smart::devices_service(long))?;
        c.expect_okay()?;
        let mut d = LenDecoder::new();
        c.wait(|b| d.feed(b))
    }

    /// `host:tport:` (or `host:transport-id:`), then `service`. Everything up to the service
    /// request is a failure that ran nothing; from the request on adbd may already have forked
    /// the command (see [`Error::ServiceRequested`]).
    fn open_service(&self, sel: &Selector, service: &str) -> Result<(Conn, Option<u64>), Error> {
        let mut c = Conn::connect(self.addr)?;
        let (switch, reads_id) = smart::switch_service(sel);
        c.send_request(&switch)?;
        let mut d = TportDecoder::new(reads_id);
        let transport_id = match c.wait(|b| d.feed(b))? {
            TportReply::Okay(id) => id,
            TportReply::Fail(m) => {
                return Err(Error::Fail(m));
            }
        };
        // Boundary: up to here a failure (including the 5 s setup timeout) means nothing ran, so the
        // caller may fall back to stock. From the request on, wait without a timeout, like stock's
        // blocking `adb_status` (adb_client.cpp:134-153), and report failures as ServiceRequested.
        c.stream.set_read_timeout(None)?;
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
    pub fn copy(self, out: &mut impl Write, stop_on_write_error: bool) -> std::io::Result<CopyEnd> {
        let Conn {
            mut stream,
            pending,
        } = self.conn;
        stream.set_read_timeout(None)?;
        let mut end = CopyEnd::default();
        if !pending.is_empty() && out.write_all(&pending).and_then(|()| out.flush()).is_err() {
            end.write_failed = true;
            if stop_on_write_error {
                return Ok(end);
            }
        }
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if out.write_all(&buf[..n]).and_then(|()| out.flush()).is_err() {
                        end.write_failed = true;
                        if stop_on_write_error {
                            break;
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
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
}

impl ShellSession {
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
        mut stdin: impl Read + Send + 'static,
        out: &mut impl Write,
        err: &mut impl Write,
        stop_on_write_error: bool,
    ) -> std::io::Result<ShellOutcome> {
        let ShellSession { conn, .. } = self;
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
        let mut exit_seen = false;
        let mut read_failed = false;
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
        loop {
            let n = match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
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
