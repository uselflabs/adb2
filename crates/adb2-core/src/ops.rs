//! The `Op` registry (PLAN §3): every operation adb2 serves natively is one type with a typed
//! request and response. The CLI renders the same `Op::run` result as stock-identical plain output
//! or as a JSON envelope (ADR-0003), so both modes share one code path. Later helpers add a module
//! here; `batch` and the MCP tools are meant to be generated from [`NAMES`].
//!
//! `run` streams device output into the writers of [`Io`] while the command runs (plain mode hands
//! it stdout and stderr, JSON mode hands it buffers) and returns the transport [`Error`] untouched:
//! whether a failure may be retried by stock adb is the renderer's decision
//! ([`Error::command_may_have_started`]), not the op's.

use crate::transport::{Error, Server, is_timeout};
use adb2_proto::smart::Selector;
use std::io::{Read, Write};

/// Names of the registered ops, as they appear in the JSON envelope's `op` field.
pub const NAMES: [&str; 3] = [Shell::NAME, ExecOut::NAME, Devices::NAME];

/// Where an op reads and writes. `stdin: None` means no input (immediate EOF).
pub struct Io<'a> {
    pub stdin: Option<Box<dyn Read + Send>>,
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
}

pub trait Op {
    const NAME: &'static str;
    type Request;
    type Response;
    fn run(server: &Server, req: &Self::Request, io: Io<'_>) -> Result<Self::Response, Error>;
}

/// `shell,v2` with a command (the interactive form is not an op yet).
pub struct Shell;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellRequest {
    pub selector: Selector,
    pub term: Option<String>,
    /// argv joined with single spaces, unescaped (`client/commandline.cpp:797`).
    pub command: String,
    /// `--exit-on-write-error` (`client/commandline.cpp:1644-1645`).
    pub stop_on_write_error: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellResponse {
    /// The device exit code (255 when the stream ended without one, 141 on a write error).
    pub exit_code: i32,
    /// An exit packet arrived: `exit_code` is the command's own status. False when the stream was
    /// cut (device gone, connection reset) and `exit_code` is stock's fallback 255 (or 1 on an
    /// I/O error); JSON mode reports that as a protocol error, plain mode keeps stock's code.
    pub exit_seen: bool,
    /// The run stopped because a write failed (`stop_on_write_error`).
    pub write_stopped: bool,
    pub transport_id: Option<u64>,
}

impl Op for Shell {
    const NAME: &'static str = "shell";
    type Request = ShellRequest;
    type Response = ShellResponse;
    fn run(server: &Server, req: &ShellRequest, io: Io<'_>) -> Result<ShellResponse, Error> {
        let session = server.open_shell(&req.selector, req.term.as_deref(), &req.command)?;
        let transport_id = session.transport_id();
        let Io { stdin, out, err } = io;
        let stdin: Box<dyn Read + Send> = stdin.unwrap_or_else(|| Box::new(std::io::empty()));
        // An I/O error while pumping ends the session like stock's loop does: exit 1.
        let o = session.run_outcome(stdin, &mut { out }, &mut { err }, req.stop_on_write_error);
        Ok(match o {
            Ok(o) => ShellResponse {
                exit_code: o.code,
                exit_seen: o.exit_seen,
                write_stopped: o.write_stopped,
                transport_id,
            },
            // a deadline ran out: a timeout, not a command result (`Error::is_timeout`)
            Err(e) if is_timeout(&e) => {
                return Err(Error::ServiceRequested(Box::new(Error::Io(e))));
            }
            Err(_) => ShellResponse {
                exit_code: 1,
                exit_seen: false,
                write_stopped: false,
                transport_id,
            },
        })
    }
}

/// `exec:` (what `adb exec-out` runs): raw device stdout, no exit code.
pub struct ExecOut;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecOutRequest {
    pub selector: Selector,
    /// The whole `exec:<cmd>` service string.
    pub service: String,
    /// Stop at the first failed write instead of draining the stream (stock drains).
    pub stop_on_write_error: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExecOutResponse {
    /// The stream ended with a read error (connection reset) instead of a clean EOF; the output
    /// is then truncated. Stock exits 0 regardless; JSON mode reports it.
    pub read_error: Option<String>,
    pub write_failed: bool,
}

impl Op for ExecOut {
    const NAME: &'static str = "exec-out";
    type Request = ExecOutRequest;
    type Response = ExecOutResponse;
    fn run(server: &Server, req: &ExecOutRequest, io: Io<'_>) -> Result<ExecOutResponse, Error> {
        let session = server.open_exec(&req.selector, &req.service)?;
        let end = match session.copy(&mut { io.out }, req.stop_on_write_error) {
            // a deadline ran out: a timeout, not a clean end (`Error::is_timeout`)
            Err(e) if is_timeout(&e) => {
                return Err(Error::ServiceRequested(Box::new(Error::Io(e))));
            }
            Ok(end) => end,
            // anything else is a failure of the copy, never a clean end (silent truncation)
            Err(e) => return Err(Error::ServiceRequested(Box::new(Error::Io(e)))),
        };
        Ok(ExecOutResponse {
            read_error: end.read_error.map(|e| e.to_string()),
            write_failed: end.write_failed,
        })
    }
}

/// `host:devices` / `host:devices-l`.
pub struct Devices;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevicesRequest {
    pub long: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevicesResponse {
    /// The reply text exactly as the server sent it (no trailing newline).
    pub raw: Vec<u8>,
}

impl Op for Devices {
    const NAME: &'static str = "devices";
    type Request = DevicesRequest;
    type Response = DevicesResponse;
    fn run(server: &Server, req: &DevicesRequest, _io: Io<'_>) -> Result<DevicesResponse, Error> {
        Ok(DevicesResponse {
            raw: server.devices(req.long)?,
        })
    }
}
