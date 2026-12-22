//! Client side of the resident `adb2-agent` (`docs/agent-protocol.md`): deploy the binary once
//! (content-addressed), start it over `exec:`, and talk to it over one long-lived stream.

use crate::transport::{Deadline, Error, RawSession, Server, is_timeout};
use adb2_proto::agent::*;
use adb2_proto::smart::Selector;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub mod resident;
pub mod shot;
pub mod ui_helper;

const REMOTE_DIR: &str = "/data/local/tmp";
/// Requests per write in a pipelined batch: small enough that the whole write fits the socket
/// buffers, so a writer never blocks behind responses it is not reading yet.
const PIPELINE_BATCH: usize = 1024;
/// Setup timeout for the connection to the server (the per-request deadline takes over after).
const SETUP_IO: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub enum AgentError {
    Transport(Error),
    Io(std::io::Error),
    /// The request's deadline passed. The agent stream is out of step now: drop the session.
    Timeout,
    /// The stream ended (EOF) before or between frames: the agent process is gone.
    Closed,
    Protocol(String),
    /// The agent answered ERR or BAD_REQUEST.
    Remote(String),
    /// No agent binary for this device ABI.
    NoBinary(String),
    /// This device must not use the agent: adbd runs as root (a file planted by the shell user
    /// would be executed as root) or it lacks the tools the file check needs. Permanent for the
    /// device: callers fall back to shell v2 and do not retry.
    Unsupported(String),
}

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AgentError::Transport(e) => write!(f, "{e}"),
            AgentError::Io(e) => write!(f, "agent i/o: {e}"),
            AgentError::Timeout => write!(f, "timed out"),
            AgentError::Closed => write!(f, "agent protocol: agent closed the stream"),
            AgentError::Protocol(m) => write!(f, "agent protocol: {m}"),
            AgentError::Remote(m) => write!(f, "{m}"),
            AgentError::NoBinary(a) => write!(f, "no adb2-agent binary for ABI {a}"),
            AgentError::Unsupported(m) => write!(f, "agent not used: {m}"),
        }
    }
}

impl std::error::Error for AgentError {}

impl From<Error> for AgentError {
    fn from(e: Error) -> Self {
        match e {
            e if e.is_timeout() => AgentError::Timeout,
            e => AgentError::Transport(e),
        }
    }
}
impl From<std::io::Error> for AgentError {
    fn from(e: std::io::Error) -> Self {
        if is_timeout(&e) {
            AgentError::Timeout
        } else {
            AgentError::Io(e)
        }
    }
}
impl From<FrameError> for AgentError {
    fn from(e: FrameError) -> Self {
        match e {
            FrameError::BadMagic(got) if got.starts_with(b"ROOT") => {
                AgentError::Unsupported("adbd runs as root".into())
            }
            FrameError::BadMagic(got) => AgentError::Protocol(format!(
                "not an adb2-agent: stream began with {:?}",
                String::from_utf8_lossy(&got).trim()
            )),
            e => AgentError::Protocol(format!("{e:?}")),
        }
    }
}

/// Run `cmd` through `exec:` (adbd: `sh -c` on a raw-mode PTY, `daemon/services.cpp:398-400`: slow
/// for bulk bytes, see [`PushRoute`]), optionally feeding `stdin`, and return all
/// stdout until the command ends or `deadline` passes.
pub fn exec_capture(
    server: &Server,
    sel: &Selector,
    cmd: &str,
    stdin: Option<&[u8]>,
    deadline: Deadline,
) -> Result<Vec<u8>, AgentError> {
    let mut s = server
        .with_deadline(deadline)
        .open_raw(sel, &format!("exec:{cmd}"), SETUP_IO)?;
    s.set_deadline(Some(deadline));
    if let Some(b) = stdin {
        s.write_all(b)?;
    }
    Ok(s.read_to_end_vec()?)
}

/// Which service carries adb2's own bytes. adbd runs `exec:` on a raw-mode PTY (26 MB/s measured
/// on the emulator, `docs/research/bulk-and-framework.md`); `shell,v2,raw:` has no PTY (175 MB/s)
/// and gives an exit code, stderr and CLOSE_STDIN. Only for adb2's internal streams: the
/// user-visible `exec-out` keeps stock's `exec:` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushRoute {
    Exec,
    ShellV2,
}

impl PushRoute {
    /// `ShellV2` when the device advertises `shell_v2`, else `Exec`. One `host:features` query.
    pub fn pick(
        server: &Server,
        sel: &Selector,
        deadline: Deadline,
    ) -> Result<PushRoute, AgentError> {
        Ok(if server.with_deadline(deadline).supports_shell_v2(sel)? {
            PushRoute::ShellV2
        } else {
            PushRoute::Exec
        })
    }
}

/// What [`capture`] collected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Captured {
    pub stdout: Vec<u8>,
    /// Capped; empty over `PushRoute::Exec` (a PTY merges stderr into stdout).
    pub stderr: Vec<u8>,
    /// The command's exit code. Always `None` over `PushRoute::Exec`.
    pub exit: Option<u8>,
}

/// Run `cmd`, write `stdin` (if any, then close stdin), and collect stdout until the command
/// ends or `deadline` passes. Stdin is written whole before output is read: for large stdin keep
/// the command's output small.
pub fn capture(
    server: &Server,
    sel: &Selector,
    cmd: &str,
    stdin: Option<&[u8]>,
    deadline: Deadline,
    via: PushRoute,
) -> Result<Captured, AgentError> {
    if via == PushRoute::Exec {
        let stdout = exec_capture(server, sel, cmd, stdin, deadline)?;
        return Ok(Captured {
            stdout,
            stderr: Vec::new(),
            exit: None,
        });
    }
    let mut s = server
        .with_deadline(deadline)
        .open_shell_v2_raw(sel, cmd, SETUP_IO)?;
    s.set_deadline(Some(deadline));
    let wrote = (|| {
        if let Some(b) = stdin {
            s.write_all(b)?;
        }
        s.close_stdin()
    })();
    let stdout = match (wrote, s.read_stdout_to_end()) {
        (Ok(()), Ok(o)) => o,
        // the device ended early: its exit status and stderr explain it better than a broken pipe
        (Err(e), Ok(_)) if !is_timeout(&e) => Vec::new(),
        (Err(e), _) | (Ok(()), Err(e)) => return Err(e.into()),
    };
    Ok(Captured {
        stdout,
        stderr: s.stderr().to_vec(),
        exit: s.exit_code(),
    })
}

fn sha256(b: &[u8]) -> [u8; 32] {
    Sha256::digest(b).into()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Device path for a binary: `/data/local/tmp/adb2-agent-<first 12 hex of sha256>`.
pub fn remote_path(bin: &[u8]) -> String {
    format!("{REMOTE_DIR}/adb2-agent-{}", &hex(&sha256(bin))[..12])
}

/// The shell command that starts the agent: refuses to run anything when adbd is root (it prints
/// `ROOT` instead, which the client reads as [`AgentError::Unsupported`]), because a file at this
/// path is writable by the shell user and would then run with more rights than its writer has.
/// `id -u` failing counts as root (fail closed). (`$UID` is not set in Android's sh, so the uid is
/// asked for; that fork costs about 3 ms on an emulator.)
pub fn agent_cmd(path: &str) -> String {
    guarded(&format!("exec {path}"))
}

/// `cmd` behind the uid-0 guard: a root adbd prints `ROOT` and runs nothing.
fn guarded(cmd: &str) -> String {
    format!("if [ \"$(id -u 2>/dev/null || echo 0)\" = 0 ]; then echo ROOT; else {cmd}; fi")
}

/// The post-mortem asks for little: a wedged device must not eat the request's deadline.
const POSTMORTEM_BUDGET: Duration = Duration::from_secs(1);

/// Run `path` once more, stdin at EOF, and say how it ended when that was a crash or an exec
/// failure: `exited with signal N` (shell status 128+N) or `could not be executed (status N)`.
/// `None` when it ran fine or the question could not be asked (a timeout included: the caller then
/// keeps its own error). Behind the uid-0 guard like the start itself, and on its own short budget.
fn crash_status(server: &Server, sel: &Selector, path: &str, deadline: Deadline) -> Option<String> {
    let budget = POSTMORTEM_BUDGET.min(deadline.remaining().ok()?);
    let out = exec_capture(
        server,
        sel,
        &guarded(&format!(
            "{path} --help </dev/null >/dev/null 2>&1; echo rc=$?"
        )),
        None,
        Deadline::after(budget),
    )
    .ok()?;
    let rc: u32 = String::from_utf8_lossy(&out)
        .lines()
        .find_map(|l| l.trim().strip_prefix("rc=")?.parse().ok())?;
    match rc {
        128..=255 => Some(format!("exited with signal {}", rc - 128)),
        126 | 127 => Some(format!("could not be executed (status {rc})")),
        _ => None,
    }
}

/// Is `path` on the device exactly `bin`, mode 755, owned by the user adbd runs `exec:` as? One
/// round trip: `id -un`, `id -u`, a tools probe, then `sha256sum` and `stat`.
///
/// This guards against stale, truncated, corrupt or accidental files and against other users
/// writing in the directory. It does NOT bind the process that is later started to the file that
/// was hashed (the path can be swapped in between), so it does not defend against code that
/// already runs as the shell user on the device: that code could also ptrace the agent.
///
/// `Err(Unsupported)`: adbd is root (see [`agent_cmd`]) or `sha256sum`/`stat` are missing, so the
/// check could never pass and pushing again would only repeat forever.
fn verified(
    server: &Server,
    sel: &Selector,
    path: &str,
    hash_hex: &str,
    deadline: Deadline,
) -> Result<bool, AgentError> {
    let out = exec_capture(
        server,
        sel,
        &format!(
            "id -un; id -u; if command -v sha256sum >/dev/null 2>&1 && command -v stat >/dev/null 2>&1; \
             then echo tools; sha256sum {path} 2>/dev/null; stat -c '%a %U' {path} 2>/dev/null; fi"
        ),
        None,
        deadline,
    )?;
    let text = String::from_utf8_lossy(&out);
    parse_check(&text, hash_hex)
}

/// `text`: user, uid, then (if the tools exist) `tools`, the `sha256sum` line, the `stat` line.
fn parse_check(text: &str, hash_hex: &str) -> Result<bool, AgentError> {
    let lines: Vec<&str> = text.lines().collect();
    let [user, uid, rest @ ..] = lines.as_slice() else {
        return Ok(false);
    };
    if *uid == "0" {
        return Err(AgentError::Unsupported("adbd runs as root".into()));
    }
    if rest.first() != Some(&"tools") {
        return Err(AgentError::Unsupported(
            "the device lacks sha256sum or stat".into(),
        ));
    }
    // present: [tools, hash line, "755 owner"]; absent: [tools]
    let [_, h, st] = rest else {
        return Ok(false);
    };
    Ok(h.split_whitespace().next() == Some(hash_hex) && *st == format!("755 {user}"))
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// A temp name no concurrent deploy (this process or another) shares.
fn unique_suffix() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    format!(
        "{}.{}.{nanos:x}",
        std::process::id(),
        TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
    )
}

/// Make sure `/data/local/tmp/adb2-agent-<hash>` is `bin` (mode 755, right owner); returns its
/// path and whether a push happened. The push goes to a unique temp name via `head -c N` (the
/// stream needs no half-close), then an atomic `mv`; the result is verified after the rename.
pub fn deploy(
    server: &Server,
    sel: &Selector,
    bin: &[u8],
    deadline: Deadline,
) -> Result<(String, bool), AgentError> {
    deploy_via(server, sel, bin, deadline, None)
}

/// [`deploy`] with the push service forced (`Some`), for measuring one against the other.
/// `None` picks by the device's features.
pub fn deploy_via(
    server: &Server,
    sel: &Selector,
    bin: &[u8],
    deadline: Deadline,
    force: Option<PushRoute>,
) -> Result<(String, bool), AgentError> {
    deploy_tracked(
        server,
        sel,
        bin,
        deadline,
        force,
        &std::sync::atomic::AtomicBool::new(false),
    )
}

/// [`deploy_via`], and `push_started` is set just before the push command is sent: from then on a
/// temporary file may exist on the device, so a caller whose deploy did not finish knows whether
/// it has anything to remove.
pub fn deploy_tracked(
    server: &Server,
    sel: &Selector,
    bin: &[u8],
    deadline: Deadline,
    force: Option<PushRoute>,
    push_started: &std::sync::atomic::AtomicBool,
) -> Result<(String, bool), AgentError> {
    let hash = hex(&sha256(bin));
    let path = remote_path(bin);
    if verified(server, sel, &path, &hash, deadline)? {
        return Ok((path, false));
    }
    // A deploy cut off by its deadline can leave a temp file behind (SIGHUP stops the shell before
    // its `|| rm -f`). Sweep old ones, never a young one: a concurrent deploy is still writing it.
    exec_capture(
        server,
        sel,
        &format!(
            "find {REMOTE_DIR} -maxdepth 1 -name 'adb2-agent-*.part.*' -mmin +10 -exec rm -f {{}} + 2>/dev/null; true"
        ),
        None,
        deadline,
    )?;
    let part = format!("{path}.part.{}", unique_suffix());
    // `exit 1` after the cleanup: the shell v2 exit code then says whether the push worked.
    let cmd = format!(
        "head -c {} > {part} && chmod 755 {part} && mv {part} {path} || {{ rm -f {part}; exit 1; }}",
        bin.len()
    );
    let via = match force {
        Some(v) => v,
        None => PushRoute::pick(server, sel, deadline)?,
    };
    push_started.store(true, std::sync::atomic::Ordering::SeqCst);
    let r = capture(server, sel, &cmd, Some(bin), deadline, via)?;
    if via == PushRoute::ShellV2 && r.exit != Some(0) {
        let code = r.exit.map_or("none".to_string(), |c| c.to_string());
        return Err(AgentError::Protocol(format!(
            "pushing the agent failed (exit {code}): {}",
            String::from_utf8_lossy(&r.stderr).trim()
        )));
    }
    if !verified(server, sel, &path, &hash, deadline)? {
        return Err(AgentError::Protocol(
            "pushed agent failed its hash/mode check".into(),
        ));
    }
    Ok((path, true))
}

/// Pick the binary for the device ABI (`ro.product.cpu.abi`).
pub fn device_abi(
    server: &Server,
    sel: &Selector,
    deadline: Deadline,
) -> Result<String, AgentError> {
    let out = exec_capture(server, sel, "getprop ro.product.cpu.abi", None, deadline)?;
    Ok(String::from_utf8_lossy(&out).trim().to_string())
}

/// Tried first by [`AgentSession::open`]: nearly every phone and Apple-silicon emulator is arm64.
/// Longest the fast path waits for the agent's first bytes.
const HELLO_BUDGET: Duration = Duration::from_millis(1500);

const LIKELY_TRIPLE: &str = "aarch64-linux-android";

/// Device ABIs the agent is built for, with the Rust target triple of each: the one table behind
/// [`rust_triple_for_abi`] and the `agents` list of `--json version`.
const ABI_TRIPLES: [(&str, &str); 2] = [
    ("arm64-v8a", "aarch64-linux-android"),
    ("x86_64", "x86_64-linux-android"),
];

/// `ro.product.cpu.abi` values [`rust_triple_for_abi`] maps.
pub const SUPPORTED_ABIS: [&str; ABI_TRIPLES.len()] = {
    let mut out = [""; ABI_TRIPLES.len()];
    let mut i = 0;
    while i < out.len() {
        out[i] = ABI_TRIPLES[i].0;
        i += 1;
    }
    out
};

pub fn rust_triple_for_abi(abi: &str) -> Option<&'static str> {
    ABI_TRIPLES.iter().find(|(a, _)| *a == abi).map(|(_, t)| *t)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecOutput {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// Output beyond the caller's cap was read and dropped.
    pub truncated: bool,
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
    /// Resident agent: every frame is MAC'd (`adb2_proto::auth`).
    chan: Option<adb2_proto::auth::Channel>,
}

impl AgentSession {
    /// Deploy (if needed) and start. `bin_for(triple)` supplies the binary bytes.
    pub fn open(
        server: &Server,
        sel: &Selector,
        bin_for: &dyn Fn(&str) -> Option<Vec<u8>>,
        deadline: Deadline,
    ) -> Result<Self, AgentError> {
        Self::open_with(server, sel, bin_for, deadline, true)
    }

    /// [`open`](Self::open), with the fast path optional: a caller that saw it fail for this device
    /// passes `try_fast = false` to go straight to the checked deploy.
    ///
    /// Fast path: run the content-addressed file of the likeliest ABI and, on a second connection
    /// at the same time, check it (`sha256sum` + `stat` + `id`: content, mode 755, owner). The
    /// session is handed out only after BOTH agree, so latency is max(start, check), not their sum,
    /// and skips the `getprop ro.product.cpu.abi` process start. HELLO alone is not trusted: its
    /// hash is whatever the running binary says. Anything else at the path (absent, hangs, junk, an
    /// impostor, wrong content or mode) falls to the checked flow below, which replaces the file.
    ///
    /// Threat model: the file check and HELLO guard against stale, truncated, corrupt or accidental
    /// files and against other users writing in the directory. They do not bind the process that
    /// runs to the file that was hashed (the path can be swapped between check and start), so they
    /// do not defend against code already running as the shell uid, which could also ptrace the
    /// agent; a foreign file may run briefly as the shell uid before it is rejected. When adbd runs
    /// as root nothing is executed at all ([`agent_cmd`]) and the device is
    /// [`AgentError::Unsupported`], because then a shell-planted file would gain root.
    pub fn open_with(
        server: &Server,
        sel: &Selector,
        bin_for: &dyn Fn(&str) -> Option<Vec<u8>>,
        deadline: Deadline,
        try_fast: bool,
    ) -> Result<Self, AgentError> {
        if let Some(bin) = bin_for(LIKELY_TRIPLE).filter(|_| try_fast) {
            let path = remote_path(&bin);
            let want = sha256(&bin);
            let check = {
                let (srv, sel, path, hash) = (
                    server.with_deadline(deadline),
                    sel.clone(),
                    path.clone(),
                    hex(&want),
                );
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(verified(&srv, &sel, &path, &hash, deadline));
                });
                rx
            };
            match Self::start_inner(server, sel, &path, Some(want), deadline, Some(HELLO_BUDGET)) {
                Ok(s) => match check.recv() {
                    Ok(Ok(true)) => return Ok(s),
                    // file is not what we deployed (or the check failed): do not use this process
                    Ok(Ok(false))
                    | Ok(Err(AgentError::Protocol(_) | AgentError::Closed | AgentError::Io(_))) => {
                    }
                    Ok(Err(e)) => return Err(e),
                    Err(_) => {}
                },
                // not deployed, another ABI, hangs, junk, wrong content: take the checked path,
                // unless the check already says this device must not use the agent at all
                Err(AgentError::Protocol(_) | AgentError::Closed | AgentError::Io(_)) => {
                    if let Ok(Err(e @ AgentError::Unsupported(_))) = check.recv() {
                        return Err(e);
                    }
                }
                Err(e) => return Err(e),
            }
        }
        let abi = device_abi(server, sel, deadline)?;
        let triple = rust_triple_for_abi(&abi).ok_or_else(|| AgentError::NoBinary(abi.clone()))?;
        let bin = bin_for(triple).ok_or_else(|| AgentError::NoBinary(abi.clone()))?;
        let (path, pushed) = deploy(server, sel, &bin, deadline)?;
        let mut s = Self::start(server, sel, &path, Some(sha256(&bin)), deadline)?;
        s.pushed = pushed;
        Ok(s)
    }

    /// Start an already deployed agent and check its HELLO: protocol version and, when
    /// `expect_sha` is given, that the process claims to run the binary we verified. (HELLO is
    /// self-reported; [`open_with`](Self::open_with) pairs it with an independent file check.)
    pub fn start(
        server: &Server,
        sel: &Selector,
        path: &str,
        expect_sha: Option<[u8; 32]>,
        deadline: Deadline,
    ) -> Result<Self, AgentError> {
        Self::start_inner(server, sel, path, expect_sha, deadline, None)
    }

    /// `hello_budget`: the longest to wait for the first bytes. A silent file then is a protocol
    /// error (go and deploy), not a spent request deadline, as long as the deadline has time left.
    fn start_inner(
        server: &Server,
        sel: &Selector,
        path: &str,
        expect_sha: Option<[u8; 32]>,
        deadline: Deadline,
        hello_budget: Option<Duration>,
    ) -> Result<Self, AgentError> {
        let mut io = server.with_deadline(deadline).open_raw(
            sel,
            &format!("exec:{}", agent_cmd(path)),
            SETUP_IO,
        )?;
        let hello_by = match hello_budget {
            // at most half of what is left, so a silent file still leaves time to deploy over it
            Some(b) => {
                Deadline::after(b.min(deadline.remaining().map_err(|_| AgentError::Timeout)? / 2))
            }
            None => deadline,
        };
        io.set_deadline(Some(hello_by));
        let mut s = AgentSession {
            io,
            dec: FrameDecoder::expecting_magic(),
            ready: Default::default(),
            next_id: 1,
            path: path.to_string(),
            abi: String::new(),
            pushed: false,
            chan: None,
        };
        let hello = match s.recv() {
            Err(AgentError::Timeout) if hello_budget.is_some() && deadline.remaining().is_ok() => {
                return Err(AgentError::Protocol("no HELLO from the agent file".into()));
            }
            // The stream ended before HELLO: the process died. In the final (checked) start, ask
            // the shell how, so "agent closed the stream" becomes e.g. "exited with signal 11"
            // (a 4 KB-aligned agent on a 16 KB page-size kernel). The fast path skips this.
            Err(AgentError::Closed) if hello_budget.is_none() => {
                return Err(match crash_status(server, sel, path, deadline) {
                    Some(why) => AgentError::Protocol(format!("agent {why} at start")),
                    None => AgentError::Closed,
                });
            }
            r => r?,
        };
        if hello.kind == STATUS_ERR {
            return Err(AgentError::Protocol(format!(
                "agent failed to start: {}",
                String::from_utf8_lossy(&hello.payload)
            )));
        }
        if hello.kind != KIND_HELLO {
            return Err(AgentError::Protocol("first frame is not HELLO".into()));
        }
        let h = parse_hello(&hello.payload)?;
        if h.version != PROTOCOL_VERSION {
            return Err(AgentError::Protocol(format!(
                "agent speaks v{}, client v{PROTOCOL_VERSION}",
                h.version
            )));
        }
        if expect_sha.is_some_and(|want| want != h.sha256) {
            return Err(AgentError::Protocol(
                "agent is not the binary that was deployed (sha256 mismatch)".into(),
            ));
        }
        s.abi = h.abi;
        s.io.set_deadline(None);
        Ok(s)
    }

    /// Bound the following requests by `d` (None: back to the 5 s per-call setup timeout).
    pub fn set_deadline(&mut self, d: Option<Deadline>) {
        self.io.set_deadline(d);
    }

    /// Write one request now and return its id.
    pub fn send(&mut self, op: u8, payload: &[u8]) -> Result<u32, AgentError> {
        let mut buf = Vec::with_capacity(9 + payload.len());
        let id = self.push(op, payload, &mut buf)?;
        self.io.write_all(&buf)?;
        Ok(id)
    }

    fn push(&mut self, op: u8, payload: &[u8], out: &mut Vec<u8>) -> Result<u32, AgentError> {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        match &mut self.chan {
            Some(c) => c.seal(op, id, payload, out)?,
            None => encode_frame(op, id, payload, out)?,
        }
        Ok(id)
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
                return Err(AgentError::Closed);
            }
            let ready = &mut self.ready;
            match &mut self.chan {
                Some(c) => c
                    .feed(&buf[..n], |f| ready.push_back(f))
                    .map_err(|e| AgentError::Protocol(format!("resident agent: {e:?}")))?,
                None => self.dec.feed(&buf[..n], |f| ready.push_back(f))?,
            }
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
            STATUS_ERR | STATUS_BAD_REQUEST => Err(AgentError::Remote(
                String::from_utf8_lossy(&f.payload).into_owned(),
            )),
            k => Err(AgentError::Protocol(format!(
                "unexpected frame kind {k:#04x}"
            ))),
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

    /// N GETPROP requests, written in batches of [`PIPELINE_BATCH`] (one write per batch), then
    /// read back in order.
    pub fn getprop_pipelined(&mut self, names: &[&str]) -> Result<Vec<Vec<u8>>, AgentError> {
        let mut values = Vec::with_capacity(names.len());
        for batch in names.chunks(PIPELINE_BATCH) {
            let mut buf = Vec::new();
            let mut ids = Vec::with_capacity(batch.len());
            for n in batch {
                ids.push(self.push(OP_GETPROP, n.as_bytes(), &mut buf)?);
            }
            self.io.write_all(&buf)?;
            for id in ids {
                let f = self.recv()?;
                values.push(Self::check(f, id)?);
            }
        }
        Ok(values)
    }

    /// Run `argv` on the device, handing output to `on_chunk(is_stderr, bytes)` as it arrives
    /// (chunks are at most 64 KiB; nothing is accumulated here). Returns the exit code.
    /// `Remote` means the program could not be started.
    pub fn exec_stream(
        &mut self,
        argv: &[&str],
        mut on_chunk: impl FnMut(bool, &[u8]),
    ) -> Result<i32, AgentError> {
        let mut p = Vec::new();
        encode_argv(argv, &mut p);
        let id = self.send(OP_EXEC, &p)?;
        loop {
            let f = self.recv()?;
            if f.id != id {
                return Err(AgentError::Protocol(format!(
                    "response id {} for request {id}",
                    f.id
                )));
            }
            match f.kind {
                KIND_STDOUT => on_chunk(false, &f.payload),
                KIND_STDERR => on_chunk(true, &f.payload),
                _ => return Ok(parse_exit(&Self::check(f, id)?)?),
            }
        }
    }

    /// As [`exec_stream`](Self::exec_stream), collecting at most `max_output` bytes per stream;
    /// the rest is read and dropped (`truncated`), so memory stays bounded and the session in step.
    pub fn exec(&mut self, argv: &[&str], max_output: usize) -> Result<ExecOutput, AgentError> {
        let (mut stdout, mut stderr, mut truncated) = (Vec::new(), Vec::new(), false);
        let code = self.exec_stream(argv, |is_err, c| {
            let v = if is_err { &mut stderr } else { &mut stdout };
            let room = max_output.saturating_sub(v.len());
            if c.len() > room {
                truncated = true;
            }
            v.extend_from_slice(&c[..c.len().min(room)]);
        })?;
        Ok(ExecOutput {
            code,
            stdout,
            stderr,
            truncated,
        })
    }

    pub fn stat(&mut self, path: &str) -> Result<(u32, u64, i64), AgentError> {
        Ok(parse_stat(&self.call(OP_STAT, path.as_bytes())?)?)
    }

    pub fn read_file(&mut self, path: &str) -> Result<Vec<u8>, AgentError> {
        self.call(OP_READ_FILE, path.as_bytes())
    }
}
