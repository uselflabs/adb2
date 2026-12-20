//! Client side of the resident `adb2-agent` (`docs/agent-protocol.md`): deploy the binary once
//! (content-addressed), start it over `exec:`, and talk to it over one long-lived stream.

use crate::transport::{Error, RawSession, Server};
use adb2_proto::agent::*;
use adb2_proto::smart::Selector;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::time::Duration;

const REMOTE_DIR: &str = "/data/local/tmp";

#[derive(Debug)]
pub enum AgentError {
    Transport(Error),
    Io(std::io::Error),
    Protocol(String),
    /// The agent answered ERR or BAD_REQUEST.
    Remote(String),
    /// No agent binary for this device ABI.
    NoBinary(String),
}

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AgentError::Transport(e) => write!(f, "{e}"),
            AgentError::Io(e) => write!(f, "agent i/o: {e}"),
            AgentError::Protocol(m) => write!(f, "agent protocol: {m}"),
            AgentError::Remote(m) => write!(f, "{m}"),
            AgentError::NoBinary(a) => write!(f, "no adb2-agent binary for ABI {a}"),
        }
    }
}

impl std::error::Error for AgentError {}

impl From<Error> for AgentError {
    fn from(e: Error) -> Self {
        AgentError::Transport(e)
    }
}
impl From<std::io::Error> for AgentError {
    fn from(e: std::io::Error) -> Self {
        AgentError::Io(e)
    }
}
impl From<FrameError> for AgentError {
    fn from(e: FrameError) -> Self {
        AgentError::Protocol(format!("{e:?}"))
    }
}

/// Run `cmd` through `exec:` (adbd: `sh -c`, no PTY), optionally feeding `stdin`, and return all
/// stdout until the command ends.
pub fn exec_capture(
    server: &Server,
    sel: &Selector,
    cmd: &str,
    stdin: Option<&[u8]>,
    timeout: Duration,
) -> Result<Vec<u8>, Error> {
    let mut s = server.open_raw(sel, &format!("exec:{cmd}"), timeout)?;
    if let Some(b) = stdin {
        s.write_all(b)?;
    }
    Ok(s.read_to_end_vec()?)
}

fn sha256_hex(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

/// Device path for a binary: `/data/local/tmp/adb2-agent-<first 12 hex of sha256>`.
pub fn remote_path(bin: &[u8]) -> String {
    format!("{REMOTE_DIR}/adb2-agent-{}", &sha256_hex(bin)[..12])
}

/// Push `bin` unless the file is already there with the same sha256; returns its path and
/// whether a push happened. Pushes via `head -c N` so the stream needs no half-close.
pub fn deploy(
    server: &Server,
    sel: &Selector,
    bin: &[u8],
    timeout: Duration,
) -> Result<(String, bool), AgentError> {
    let hash = sha256_hex(bin);
    let path = remote_path(bin);
    let check = || -> Result<bool, AgentError> {
        let out = exec_capture(
            server,
            sel,
            &format!("sha256sum {path} 2>/dev/null"),
            None,
            timeout,
        )?;
        Ok(String::from_utf8_lossy(&out).starts_with(&hash))
    };
    if check()? {
        return Ok((path, false));
    }
    let part = format!("{path}.part");
    let cmd = format!(
        "head -c {} > {part} && chmod 755 {part} && mv {part} {path}",
        bin.len()
    );
    exec_capture(
        server,
        sel,
        &cmd,
        Some(bin),
        timeout.max(Duration::from_secs(30)),
    )?;
    if !check()? {
        return Err(AgentError::Protocol(
            "pushed agent failed its hash check".into(),
        ));
    }
    Ok((path, true))
}

/// Pick the binary for the device ABI (`ro.product.cpu.abi`).
pub fn device_abi(server: &Server, sel: &Selector, timeout: Duration) -> Result<String, Error> {
    let out = exec_capture(server, sel, "getprop ro.product.cpu.abi", None, timeout)?;
    Ok(String::from_utf8_lossy(&out).trim().to_string())
}

pub fn rust_triple_for_abi(abi: &str) -> Option<&'static str> {
    match abi {
        "arm64-v8a" => Some("aarch64-linux-android"),
        "x86_64" => Some("x86_64-linux-android"),
        _ => None,
    }
}

/// One open agent process.
pub struct AgentSession {
    io: RawSession,
    dec: FrameDecoder,
    ready: std::collections::VecDeque<Frame>,
    next_id: u32,
    pub path: String,
    pub abi: String,
    pub pushed: bool,
}

impl AgentSession {
    /// Deploy (if needed) and start. `bin_for(triple)` supplies the binary bytes.
    pub fn open(
        server: &Server,
        sel: &Selector,
        bin_for: &dyn Fn(&str) -> Option<Vec<u8>>,
        timeout: Duration,
    ) -> Result<Self, AgentError> {
        let abi = device_abi(server, sel, timeout)?;
        let triple = rust_triple_for_abi(&abi).ok_or_else(|| AgentError::NoBinary(abi.clone()))?;
        let bin = bin_for(triple).ok_or_else(|| AgentError::NoBinary(abi.clone()))?;
        let (path, pushed) = deploy(server, sel, &bin, timeout)?;
        let mut s = Self::start(server, sel, &path, timeout)?;
        s.pushed = pushed;
        Ok(s)
    }

    /// Start an already deployed agent and check its HELLO.
    pub fn start(
        server: &Server,
        sel: &Selector,
        path: &str,
        timeout: Duration,
    ) -> Result<Self, AgentError> {
        let io = server.open_raw(sel, &format!("exec:{path}"), timeout)?;
        let mut s = AgentSession {
            io,
            dec: FrameDecoder::new(),
            ready: Default::default(),
            next_id: 1,
            path: path.to_string(),
            abi: String::new(),
            pushed: false,
        };
        let hello = s.recv()?;
        if hello.kind != KIND_HELLO {
            return Err(AgentError::Protocol("first frame is not HELLO".into()));
        }
        let (version, abi) = parse_hello(&hello.payload)?;
        if version != PROTOCOL_VERSION {
            return Err(AgentError::Protocol(format!(
                "agent speaks v{version}, client v{PROTOCOL_VERSION}"
            )));
        }
        s.abi = abi;
        Ok(s)
    }

    /// Queue nothing: write one request now and return its id.
    pub fn send(&mut self, op: u8, payload: &[u8]) -> Result<u32, AgentError> {
        let mut buf = Vec::with_capacity(9 + payload.len());
        let id = self.push(op, payload, &mut buf);
        self.io.write_all(&buf)?;
        Ok(id)
    }

    fn push(&mut self, op: u8, payload: &[u8], out: &mut Vec<u8>) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        encode_frame(op, id, payload, out);
        id
    }

    /// Next response frame, in request order.
    pub fn recv(&mut self) -> Result<Frame, AgentError> {
        let mut buf = [0u8; 16 * 1024];
        loop {
            if let Some(f) = self.ready.pop_front() {
                return Ok(f);
            }
            let n = self.io.read(&mut buf)?;
            if n == 0 {
                return Err(AgentError::Protocol("agent closed the stream".into()));
            }
            let ready = &mut self.ready;
            self.dec.feed(&buf[..n], |f| ready.push_back(f))?;
        }
    }

    fn check(f: Frame, id: u32) -> Result<Vec<u8>, AgentError> {
        if f.id != id {
            return Err(AgentError::Protocol(format!(
                "response id {} for request {id}",
                f.id
            )));
        }
        match f.kind {
            STATUS_OK => Ok(f.payload),
            _ => Err(AgentError::Remote(
                String::from_utf8_lossy(&f.payload).into_owned(),
            )),
        }
    }

    pub fn call(&mut self, op: u8, payload: &[u8]) -> Result<Vec<u8>, AgentError> {
        let id = self.send(op, payload)?;
        let f = self.recv()?;
        Self::check(f, id)
    }

    pub fn echo(&mut self, data: &[u8]) -> Result<Vec<u8>, AgentError> {
        self.call(OP_ECHO, data)
    }

    pub fn getprop(&mut self, name: &str) -> Result<Vec<u8>, AgentError> {
        self.call(OP_GETPROP, name.as_bytes())
    }

    pub fn getprop_many(&mut self, names: &[&str]) -> Result<Vec<Vec<u8>>, AgentError> {
        let mut p = Vec::new();
        encode_names(names, &mut p);
        Ok(decode_names(&self.call(OP_GETPROP_MANY, &p)?)?)
    }

    /// N GETPROP requests in one write, then N reads.
    pub fn getprop_pipelined(&mut self, names: &[&str]) -> Result<Vec<Vec<u8>>, AgentError> {
        let mut buf = Vec::new();
        let ids: Vec<u32> = names
            .iter()
            .map(|n| self.push(OP_GETPROP, n.as_bytes(), &mut buf))
            .collect();
        self.io.write_all(&buf)?;
        ids.into_iter()
            .map(|id| {
                let f = self.recv()?;
                Self::check(f, id)
            })
            .collect()
    }

    pub fn exec(&mut self, argv: &[&str]) -> Result<ExecOutput, AgentError> {
        let mut p = Vec::new();
        encode_argv(argv, &mut p);
        Ok(parse_exec(&self.call(OP_EXEC, &p)?)?)
    }

    pub fn stat(&mut self, path: &str) -> Result<(u32, u64, i64), AgentError> {
        Ok(parse_stat(&self.call(OP_STAT, path.as_bytes())?)?)
    }

    pub fn read_file(&mut self, path: &str) -> Result<Vec<u8>, AgentError> {
        self.call(OP_READ_FILE, path.as_bytes())
    }
}
