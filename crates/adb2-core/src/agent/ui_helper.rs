//! Host side of the resident UI helper (`android/ui-helper`, ticket #73): a Java `app_process`
//! that connects UiAutomation lazily, on its first `dump` (op 0x20), keeps that one connection and serves
//! `dump` / `release` on an abstract socket,
//! reached through adbd's `localabstract:` service, over the resident agent's authenticated
//! session (`adb2_proto::auth`). Requests: `adb2_proto::ui`.
//!
//! State is separate from the agent's: its own device directory (`adb2-ui-<secret hash>`, 0700,
//! holding a copy of the host secret and the jar), and no host record. The socket name is derived
//! from the secret alone (`socket_name`), so any host that has the secret finds the helper and a
//! helper of an older jar is reachable too: a client that proved the secret may `release` it and
//! start the new one. Nothing here ever kills a process: the helper connects UiAutomation lazily,
//! on its first request, and a foreign owner of the slot is answered as the typed error
//! `already_registered` ([`UiError`]) and left alone.

use super::*;
use adb2_proto::auth::{AuthError, Channel, Client, hmac_sha256};
use adb2_proto::ui::{
    BUSY, OP_UI_DUMP, OP_UI_DUMP_FILE, OP_UI_RELEASE, UiError, dump_file_payload, dump_payload,
    dump_payload_ttl, parse_error, split_ok,
};

/// How long the handshake may take on a helper that is up and idle.
const HANDSHAKE_BUDGET: Duration = Duration::from_millis(300);
/// After a start the helper may still be finishing its own setup when the first client arrives.
pub(super) const FRESH_HANDSHAKE: Duration = Duration::from_secs(3);
/// Longest the device-side start script waits for the helper's first line (the JVM coming up: ~0.3 s; UiAutomation connects later, on the first request).
const START_WAIT: Duration = Duration::from_secs(10);

/// `adb2-ui-<16 hex of HMAC(secret, "adb2-ui-name")>`.
pub fn socket_name(secret: &[u8; 32]) -> String {
    format!(
        "adb2-ui-{}",
        &hex(&hmac_sha256(secret, &[b"adb2-ui-name"]))[..16]
    )
}

/// The device directory for this host secret: 0700, secret + jar + transient dump file.
pub fn device_dir(secret: &[u8; 32]) -> String {
    format!("{REMOTE_DIR}/adb2-ui-{}", &hex(&sha256(secret))[..8])
}

/// The helper jar with its SHA-256. The digest is made when adb2 is built, not on each call:
/// hashing an earlier 878 KB jar, which had the capture libraries inside, took 0.6 ms of every
/// warm `ui dump` on an M-series Mac [M] (#169).
pub struct Jar {
    pub bytes: &'static [u8],
    pub sha256: [u8; 32],
}

/// Where this jar lives on the device (content-addressed, like the agent binary).
pub fn jar_path(secret: &[u8; 32], jar: &Jar) -> String {
    format!(
        "{}/adb2-ui-{}.jar",
        device_dir(secret),
        &hex(&jar.sha256)[..12]
    )
}

/// Why the helper could not be reached. Nothing was sent that could run anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Miss {
    /// adbd answered the `localabstract:` open with FAIL `closed`: nothing listens on the name.
    NoSocket(String),
    /// The adb transport itself failed: says nothing about the helper.
    Transport(String),
    /// The peer on the name could not prove the secret (a squatter, or another host's helper).
    /// Only positive evidence counts: an EOF never lands here.
    BadProof,
    /// Our own helper closed the connection before the handshake finished: it is exiting
    /// (`release`, TTL), not squatted. The caller may start a new one.
    Gone(String),
    /// Our own helper is at its connection limit and said so ([`BUSY`]) before any handshake. It
    /// proves nothing about the peer and nothing was sent: routes that do not need the helper may
    /// run, but a release did not happen.
    Busy,
    Version(String),
    Other(String),
}

impl std::fmt::Display for Miss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Miss::NoSocket(m) => write!(f, "no UI helper is running ({m})"),
            Miss::Transport(m) => write!(f, "adb transport: {m}"),
            Miss::BadProof => write!(
                f,
                "UI helper socket squatted or not ours (the proof did not verify)"
            ),
            Miss::Gone(m) => write!(f, "the UI helper went away: {m}"),
            Miss::Busy => write!(f, "the UI helper has too many open connections"),
            Miss::Version(m) => write!(f, "UI helper version: {m}"),
            Miss::Other(m) => write!(f, "UI helper: {m}"),
        }
    }
}

#[derive(Debug)]
pub enum ConnectError {
    Miss(Miss),
    /// The caller's deadline passed: no time is left for another route.
    Fatal(AgentError),
}

#[derive(Debug)]
pub enum CallError {
    /// The helper answered with a typed error.
    Ui(UiError),
    Agent(AgentError),
    /// The helper answered OK with a dump file cut short. The helper still holds the slot (it
    /// does after any OK dump reply), and stock would read the same storage, so no route can do better.
    Cut,
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallError::Ui(e) => write!(f, "{}: {}", e.code, e.message),
            CallError::Agent(e) => write!(f, "{e}"),
            CallError::Cut => f.write_str("the dump is a cut file (no closing </hierarchy>)"),
        }
    }
}

impl From<AgentError> for CallError {
    fn from(e: AgentError) -> Self {
        CallError::Agent(e)
    }
}

/// An authenticated connection to the helper.
pub struct UiSession {
    pub(super) io: RawSession,
    pub(super) chan: Channel,
    ready: std::collections::VecDeque<Frame>,
    pub(super) next_id: u32,
    jar_sha: [u8; 32],
    slot_ttl_ms: Option<u32>,
}

fn is_gone(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(
        e.kind(),
        ConnectionReset | ConnectionAborted | BrokenPipe | UnexpectedEof
    )
}

fn random16() -> std::io::Result<[u8; 16]> {
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b)
}

impl UiSession {
    /// Reach the helper: one `localabstract:` open and the handshake, nothing else on the device.
    pub fn connect(
        server: &Server,
        sel: &Selector,
        secret: &[u8; 32],
        deadline: Deadline,
    ) -> Result<Self, ConnectError> {
        Self::connect_within(server, sel, secret, deadline, HANDSHAKE_BUDGET)
    }

    pub(super) fn connect_within(
        server: &Server,
        sel: &Selector,
        secret: &[u8; 32],
        deadline: Deadline,
        handshake: Duration,
    ) -> Result<Self, ConnectError> {
        let miss = ConnectError::Miss;
        let nonce = random16().map_err(|e| miss(Miss::Other(format!("no randomness: {e}"))))?;
        let mut io = server
            .with_deadline(deadline)
            .open_raw_unchecked(
                sel,
                &format!("localabstract:{}", socket_name(secret)),
                SETUP_IO,
            )
            .map_err(|e| {
                if e.is_timeout() {
                    return if deadline.remaining().is_err() {
                        ConnectError::Fatal(AgentError::Timeout)
                    } else {
                        miss(Miss::Transport(format!("opening the socket: {e}")))
                    };
                }
                match e {
                    // adbd: "closed" when nothing listens on the name (sockets.cpp:635, android-17.0.0_r2)
                    Error::ServiceRequested(inner)
                        if matches!(&*inner, Error::Fail(m) if m.as_slice() == b"closed") =>
                    {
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
        io.set_deadline(Some(Deadline::after(handshake.min(left))));
        let mut client = Client::new(*secret, nonce);
        let (mut buf, mut sent) = ([0u8; 1024], false);
        // The first bytes are held back while they could still be the busy marker: a stream may
        // split it, and the greeting must not see "A2" alone.
        let mut head: Vec<u8> = Vec::new();
        let mut head_settled = false;
        let (hello, est) = loop {
            let n = match io.read(&mut buf) {
                // An exiting helper closes its listener and drops what is queued, so an EOF here is
                // "gone", never evidence of a squatter (that needs a failed proof). adb2 is uid
                // 2000, which the helper always answers.
                Ok(0) => {
                    return Err(miss(Miss::Gone(
                        if sent {
                            "closed during the handshake"
                        } else {
                            "closed before its greeting"
                        }
                        .into(),
                    )));
                }
                Ok(n) => n,
                Err(e) if is_timeout(&e) => {
                    return Err(if deadline.remaining().is_err() {
                        ConnectError::Fatal(AgentError::Timeout)
                    } else {
                        miss(Miss::Other(format!("handshake: {e}")))
                    });
                }
                Err(e) if is_gone(&e) => return Err(miss(Miss::Gone(e.to_string()))),
                Err(e) => return Err(miss(Miss::Other(e.to_string()))),
            };
            crate::phase::mark("hs_read");
            let mut chunk = buf[..n].to_vec();
            if !sent && !head_settled {
                head.extend_from_slice(&chunk);
                if head.starts_with(BUSY) {
                    return Err(miss(Miss::Busy));
                }
                if head.len() < BUSY.len() && BUSY.starts_with(&head) {
                    continue;
                }
                head_settled = true;
                chunk = std::mem::take(&mut head);
            }
            let mut out = Vec::new();
            let r = client.feed(&chunk, &mut out).map_err(|e| match e {
                AuthError::BadProof => miss(Miss::BadProof),
                AuthError::BadVersion(v) => miss(Miss::Version(format!("auth v{v}"))),
                e => miss(Miss::Other(format!("not a UI helper socket ({e:?})"))),
            })?;
            if !out.is_empty() {
                io.write_all(&out).map_err(|e| {
                    if is_gone(&e) {
                        miss(Miss::Gone(e.to_string()))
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
        if !est.leftover.is_empty() {
            return Err(miss(Miss::Other(
                "unexpected data after the handshake".into(),
            )));
        }
        io.set_deadline(None);
        Ok(UiSession {
            io,
            chan: est.channel,
            ready: Default::default(),
            next_id: 1,
            jar_sha: hello.sha256,
            slot_ttl_ms: None,
        })
    }

    /// Whether the helper runs exactly `jar` (an older adb2's helper may reply in an older format).
    pub fn runs_jar(&self, jar: &Jar) -> bool {
        self.jar_sha == jar.sha256
    }

    /// SHA-256 of the jar the helper runs from (authenticated by its proof).
    pub fn jar_sha(&self) -> &[u8; 32] {
        &self.jar_sha
    }

    pub(super) fn recv(&mut self) -> Result<Frame, AgentError> {
        let mut buf = [0u8; 64 * 1024];
        loop {
            if let Some(f) = self.ready.pop_front() {
                return Ok(f);
            }
            let n = self.io.read(&mut buf)?;
            if n == 0 {
                return Err(AgentError::Closed);
            }
            let ready = &mut self.ready;
            self.chan
                .feed(&buf[..n], |f| ready.push_back(f))
                .map_err(|e| AgentError::Protocol(format!("UI helper: {e:?}")))?;
        }
    }

    fn call(&mut self, op: u8, payload: &[u8], deadline: Deadline) -> Result<Vec<u8>, CallError> {
        self.io.set_deadline(Some(deadline));
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        let mut buf = Vec::with_capacity(48 + payload.len());
        self.chan
            .seal(op, id, payload, &mut buf)
            .map_err(AgentError::from)?;
        self.io.write_all(&buf).map_err(AgentError::from)?;
        crate::phase::mark("req_sent");
        let f = self.recv()?;
        crate::phase::mark("reply");
        if f.id != id {
            return Err(
                AgentError::Protocol(format!("response id {} for request {id}", f.id)).into(),
            );
        }
        match f.kind {
            STATUS_OK => Ok(f.payload),
            STATUS_ERR => Err(CallError::Ui(parse_error(&f.payload))),
            k => Err(AgentError::Protocol(format!(
                "UI helper answered kind {k:#04x}: {}",
                String::from_utf8_lossy(&f.payload)
            ))
            .into()),
        }
    }

    /// How long, in ms, the helper said it keeps the UiAutomation slot after its last dump reply
    /// (its ui idle TTL), from the latest reply of this session; `None` before the first.
    pub fn slot_ttl_ms(&self) -> Option<u32> {
        self.slot_ttl_ms
    }

    fn dump_call(&mut self, op: u8, payload: &[u8], dl: Deadline) -> Result<Vec<u8>, CallError> {
        // "latest reply" means a reply that carried one: an error answer leaves none
        self.slot_ttl_ms = None;
        let p = self.call(op, payload, dl)?;
        let (ttl, body) = split_ok(&p).ok_or_else(|| {
            AgentError::Protocol(
                "UI helper: a dump reply without its TTL (an older helper?)".into(),
            )
        })?;
        // An older helper's reply is the bare XML: its first four bytes read as a TTL and the
        // rest would be served minus them. A dump body is an XML document, so it starts with `<`.
        if op == OP_UI_DUMP && body.first() != Some(&b'<') {
            return Err(AgentError::Protocol(
                "UI helper: a dump reply that is not XML after its TTL (a helper of another jar?)"
                    .into(),
            )
            .into());
        }
        self.slot_ttl_ms = Some(ttl);
        // the reply is length-framed but the file is not: a write the dumper swallowed arrives
        // looking whole. The slot is held either way, so the TTL above stays recorded.
        if op == OP_UI_DUMP && !crate::uidump::is_whole(body) {
            return Err(CallError::Cut);
        }
        Ok(body.to_vec())
    }

    /// The dump's XML bytes, exactly as `uiautomator dump` writes its file. `ttl_secs` sets the
    /// helper's ui idle TTL from this request on (`None`: leave it as it is).
    pub fn dump(
        &mut self,
        idle_ms: u32,
        ttl_secs: Option<u32>,
        deadline: Deadline,
    ) -> Result<Vec<u8>, CallError> {
        match ttl_secs {
            Some(t) => self.dump_call(OP_UI_DUMP, &dump_payload_ttl(idle_ms, t), deadline),
            None => self.dump_call(OP_UI_DUMP, &dump_payload(idle_ms), deadline),
        }
    }

    /// The helper writes the dump to `path` (absolute) with the platform's own dumper, as
    /// `uiautomator dump <path>` does, and answers empty. `None` when `path` is not a valid
    /// request path (nothing was sent).
    pub fn dump_file(
        &mut self,
        idle_ms: u32,
        path: &str,
        deadline: Deadline,
    ) -> Option<Result<(), CallError>> {
        let payload = dump_file_payload(idle_ms, path)?;
        Some(
            self.dump_call(OP_UI_DUMP_FILE, &payload, deadline)
                .map(|_| ()),
        )
    }

    /// The helper disconnects UiAutomation and answers: the slot is free when this returns `Ok`.
    /// It then exits, unless a screen capture is in flight (op 0x30), when the process stays. A close in place of the answer is an error, not a release: it proves only that this
    /// connection's helper is going away or that the transport died (a cached session can outlive
    /// its helper while another one runs). [`release`] checks again on a fresh connection.
    pub fn release(&mut self, deadline: Deadline) -> Result<(), CallError> {
        self.call(OP_UI_RELEASE, &[], deadline).map(|_| ())
    }

    fn closed_on_release(e: &CallError) -> bool {
        match e {
            CallError::Agent(AgentError::Closed) => true,
            CallError::Agent(AgentError::Io(e)) => is_gone(e),
            _ => false,
        }
    }
}

/// What the device-side start script printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartOutput {
    Listening,
    /// adbd runs as root: nothing was started.
    Root,
    /// API below 30 or no `/system/framework/uiautomator.jar`.
    Unsupported(String),
    /// The jar is not on the device (or its hash differs): push it and run the script again.
    JarMissing,
    /// Another helper already holds the socket name.
    InUse,
    Failed(String),
}

pub fn parse_start_output(text: &str) -> StartOutput {
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.starts_with("adb2-ui listening ") {
            return StartOutput::Listening;
        }
        if let Some(rest) = line.strip_prefix("adb2-ui error ") {
            let (code, msg) = rest.split_once(' ').unwrap_or((rest, ""));
            return match code {
                "in_use" => StartOutput::InUse,
                _ => StartOutput::Failed(format!("{code}: {msg}")),
            };
        }
        if line == "ROOT" {
            return StartOutput::Root;
        }
        if let Some(why) = line.strip_prefix("UNSUPPORTED ") {
            return StartOutput::Unsupported(why.to_owned());
        }
        if line == "JARMISSING" {
            return StartOutput::JarMissing;
        }
    }
    StartOutput::Failed(format!("the helper printed no start line: {}", text.trim()))
}

#[derive(Debug)]
pub enum StartError {
    /// This device must not use the helper (root adbd, API < 30, no uiautomator.jar). Permanent.
    Unsupported(String),
    Failed(String),
    Agent(AgentError),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartError::Unsupported(m) => write!(f, "UI helper not used: {m}"),
            StartError::Failed(m) => write!(f, "the UI helper did not start: {m}"),
            StartError::Agent(e) => write!(f, "{e}"),
        }
    }
}

impl From<AgentError> for StartError {
    fn from(e: AgentError) -> Self {
        StartError::Agent(e)
    }
}

/// The device script: checks (root, API 30+, uiautomator.jar), leaves the secret in our 0700
/// directory, and if the jar is there starts the helper in its own session and waits for its first
/// output line. The 077 umask covers only the secret and the state directory: the helper itself
/// runs with the umask the shell had, because it creates the files of `uiautomator dump <path>` and
/// stock creates those with that umask (mode 666 under /data/local/tmp). Reads the 32-byte secret from stdin, so it never rides in an argv.
///
/// `setsid` makes the helper leave adbd's session before this shell exits, and the shell does not
/// exit before the helper has printed (after the JVM is up, long after `setsid` ran), so adbd's
/// hangup of the starting shell can never reach it (the race of
/// `docs/research/agent-cold-start.md`, "Daemonization"). Measured: 10/10 starts over `exec:` and
/// `shell,v2` survived the stream closing and `adb kill-server`.
pub fn start_script(secret: &[u8; 32], jar: &Jar, ttl_secs: Option<u64>) -> String {
    let d = device_dir(secret);
    let jp = jar_path(secret, jar);
    let name = socket_name(secret);
    let hash = hex(&jar.sha256);
    let ttl = ttl_secs.map_or(String::new(), |t| format!(" --ttl {t}"));
    let spins = START_WAIT.as_millis() / 50;
    format!(
        "u=$(umask); umask 077; \
         if [ \"$(id -u 2>/dev/null || echo 0)\" = 0 ]; then echo ROOT; exit 0; fi; \
         s=$(getprop ro.build.version.sdk); \
         [ \"${{s:-0}}\" -ge 30 ] 2>/dev/null || {{ echo \"UNSUPPORTED sdk=$s\"; exit 0; }}; \
         [ -f /system/framework/uiautomator.jar ] || {{ echo 'UNSUPPORTED no-uiautomator-jar'; exit 0; }}; \
         mkdir -p {d} && chmod 700 {d} || {{ echo 'adb2-ui error setup mkdir'; exit 0; }}; \
         t={d}/secret.part.$$; \
         {{ head -c 32 > $t && chmod 600 $t && mv $t {d}/secret; }} || {{ rm -f $t; echo 'adb2-ui error setup secret'; exit 0; }}; \
         [ \"$(sha256sum < {jp} 2>/dev/null | cut -d' ' -f1)\" = {hash} ] || {{ echo JARMISSING; exit 0; }}; \
         rm -f {d}/start.out; \
         umask $u; \
         CLASSPATH={jp}:/system/framework/uiautomator.jar setsid app_process /system/bin dev.adb2.ui.UiHelper \
         --listen {d}/secret --name {name}{ttl} > {d}/start.out 2>&1 < /dev/null & \
         for i in $(seq 1 {spins}); do grep -q '^adb2-ui ' {d}/start.out 2>/dev/null && break; sleep 0.05; done; \
         cat {d}/start.out"
    )
}

/// Put the jar on the device (mode 444, atomic rename), under the directory the start script made.
fn push_jar(
    server: &Server,
    sel: &Selector,
    secret: &[u8; 32],
    jar: &Jar,
    deadline: Deadline,
) -> Result<(), AgentError> {
    let path = jar_path(secret, jar);
    let part = format!("{path}.part.{}", unique_suffix());
    let cmd = format!(
        "umask 077; head -c {} > {part} && chmod 444 {part} && mv {part} {path} || {{ rm -f {part}; exit 1; }}",
        jar.bytes.len()
    );
    let via = PushRoute::pick(server, sel, deadline)?;
    let r = capture(server, sel, &cmd, Some(jar.bytes), deadline, via)?;
    if via == PushRoute::ShellV2 && r.exit != Some(0) {
        return Err(AgentError::Protocol(format!(
            "pushing the UI helper jar failed (exit {:?}): {}",
            r.exit,
            String::from_utf8_lossy(&r.stderr).trim()
        )));
    }
    Ok(())
}

fn run_script(
    server: &Server,
    sel: &Selector,
    secret: &[u8; 32],
    script: &str,
    deadline: Deadline,
) -> Result<StartOutput, AgentError> {
    let via = PushRoute::pick(server, sel, deadline)?;
    let r = capture(server, sel, script, Some(secret), deadline, via)?;
    Ok(parse_start_output(&String::from_utf8_lossy(&r.stdout)))
}

/// Start the helper (pushing the jar first when the device lacks it). `Ok(())`: it printed its
/// listening line. A helper that is already there (`in_use`) is also `Ok`: the caller connects.
pub fn start(
    server: &Server,
    sel: &Selector,
    secret: &[u8; 32],
    jar: &Jar,
    ttl_secs: Option<u64>,
    deadline: Deadline,
) -> Result<(), StartError> {
    let script = start_script(secret, jar, ttl_secs);
    let mut pushed = false;
    loop {
        match run_script(server, sel, secret, &script, deadline)? {
            StartOutput::Listening | StartOutput::InUse => return Ok(()),
            StartOutput::Root => return Err(StartError::Unsupported("adbd runs as root".into())),
            StartOutput::Unsupported(w) => return Err(StartError::Unsupported(w)),
            StartOutput::Failed(m) => return Err(StartError::Failed(m)),
            StartOutput::JarMissing if pushed => {
                return Err(StartError::Failed(
                    "the pushed jar failed its hash check".into(),
                ));
            }
            StartOutput::JarMissing => {
                push_jar(server, sel, secret, jar, deadline)?;
                pushed = true;
            }
        }
    }
}

/// Tries after a close in place of the release answer.
const RELEASE_TRIES: usize = 3;

/// Free the UiAutomation slot: ask the helper (if there is one for this secret) to disconnect and
/// exit. `Ok(true)`: it was running and has freed the slot; it is gone too, except that a helper
/// with a screen capture in flight keeps running. `Ok(false)`: none of this secret's was found
/// running at first contact (the slot may still be held by another owner).
///
/// A close after the handshake does not answer the question. A helper that is already releasing for
/// another client closes the connections it had accepted (our `0x21` is never handled), and so does
/// a dead transport; the next fresh connect tells them apart: no socket, or a close before the
/// greeting or during the handshake, means the helper is gone; a greeting means one is alive and
/// gets its own release.
pub fn release(
    server: &Server,
    sel: &Selector,
    secret: &[u8; 32],
    deadline: Deadline,
) -> Result<bool, ConnectError> {
    let mut closed = false;
    for _ in 0..RELEASE_TRIES {
        match UiSession::connect(server, sel, secret, deadline) {
            Ok(mut s) => match s.release(deadline) {
                Ok(()) => return Ok(true),
                Err(e) if UiSession::closed_on_release(&e) => closed = true,
                Err(CallError::Agent(AgentError::Timeout)) => {
                    return Err(ConnectError::Fatal(AgentError::Timeout));
                }
                Err(e) => {
                    return Err(ConnectError::Miss(Miss::Other(format!(
                        "release failed: {e}"
                    ))));
                }
            },
            // gone: after an earlier close, that helper went away (released); on first contact
            // nothing was running
            Err(ConnectError::Miss(Miss::NoSocket(_) | Miss::Gone(_))) => return Ok(closed),
            Err(e) => return Err(e),
        }
    }
    Err(ConnectError::Miss(Miss::Other(
        "release failed: the helper closed the connection every time".into(),
    )))
}

/// How [`open`] got its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// A helper was already running (the fast path).
    Warm,
    /// This call started it.
    Started,
}

#[derive(Debug)]
pub enum OpenError {
    /// No helper is running and `start` was not allowed.
    NoHelper,
    /// A peer holds the name but does not prove our secret: left alone.
    Squatted,
    Miss(Miss),
    Start(StartError),
    Fatal(AgentError),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::NoHelper => write!(f, "no UI helper is running"),
            OpenError::Squatted => write!(f, "{}", Miss::BadProof),
            OpenError::Miss(m) => write!(f, "{m}"),
            OpenError::Start(e) => write!(f, "{e}"),
            OpenError::Fatal(e) => write!(f, "{e}"),
        }
    }
}

/// A session with a helper that runs *this* jar: connect to the live one, or (when `start_ok`)
/// start one. A live helper of another jar (an older adb2) is released and replaced: it proved the
/// secret, so it is ours. Never kills a process.
pub fn open(
    server: &Server,
    sel: &Selector,
    secret: &[u8; 32],
    jar: &Jar,
    start_ok: bool,
    ttl_secs: Option<u64>,
    deadline: Deadline,
) -> Result<(UiSession, Origin), OpenError> {
    let want = jar.sha256;
    match UiSession::connect(server, sel, secret, deadline) {
        Ok(s) if *s.jar_sha() == want => return Ok((s, Origin::Warm)),
        Ok(mut stale) => {
            if !start_ok {
                return Err(OpenError::Miss(Miss::Version(
                    "the running helper is from another adb2 version".into(),
                )));
            }
            stale.release(deadline).map_err(|e| {
                OpenError::Miss(Miss::Other(format!("releasing the old helper: {e}")))
            })?;
        }
        Err(ConnectError::Miss(Miss::NoSocket(_) | Miss::Gone(_))) if start_ok => {}
        Err(ConnectError::Miss(Miss::NoSocket(_) | Miss::Gone(_))) => {
            return Err(OpenError::NoHelper);
        }
        Err(ConnectError::Miss(Miss::BadProof)) => return Err(OpenError::Squatted),
        Err(ConnectError::Miss(m)) => return Err(OpenError::Miss(m)),
        Err(ConnectError::Fatal(e)) => return Err(OpenError::Fatal(e)),
    }
    start(server, sel, secret, jar, ttl_secs, deadline).map_err(|e| match e {
        StartError::Agent(AgentError::Timeout) => OpenError::Fatal(AgentError::Timeout),
        e => OpenError::Start(e),
    })?;
    // the helper printed its line, so it accepts; a concurrent starter's helper (`in_use`) may
    // still be finishing, hence the longer handshake and a few tries
    let (s, origin) = connect_started(Duration::from_millis(50), || {
        UiSession::connect_within(server, sel, secret, deadline, FRESH_HANDSHAKE)
    })?;
    // a concurrent starter of another adb2 version under the same secret may have won the name
    if *s.jar_sha() != want {
        return Err(OpenError::Miss(Miss::Version(
            "the helper that answered runs another adb2 version".into(),
        )));
    }
    Ok((s, origin))
}

/// The retries after a start. Only repetition is evidence of a squatter here: a silent close of a
/// failed proof looks the same as an exit, so a helper we just started that keeps closing on us is
/// not ours (another host's secret, or a squatter on the name).
pub(super) fn connect_started(
    pause: Duration,
    mut attempt: impl FnMut() -> Result<UiSession, ConnectError>,
) -> Result<(UiSession, Origin), OpenError> {
    let mut last = Miss::Other("no attempt".into());
    for _ in 0..40 {
        match attempt() {
            Ok(s) => return Ok((s, Origin::Started)),
            Err(ConnectError::Fatal(e)) => return Err(OpenError::Fatal(e)),
            Err(ConnectError::Miss(Miss::BadProof)) => return Err(OpenError::Squatted),
            Err(ConnectError::Miss(m @ (Miss::NoSocket(_) | Miss::Gone(_)))) => {
                last = m;
                std::thread::sleep(pause);
            }
            Err(ConnectError::Miss(m)) => return Err(OpenError::Miss(m)),
        }
    }
    match last {
        Miss::Gone(_) => Err(OpenError::Squatted),
        m => Err(OpenError::Miss(m)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_secret_umask_does_not_reach_the_helper_process() {
        // the helper creates `uiautomator dump <path>` files: they must get the shell's own umask
        // (stock: mode 666 under /data/local/tmp), not the 077 of the secret and the state dir
        let jar = Jar {
            bytes: b"jar",
            sha256: sha256(b"jar"),
        };
        let sc = start_script(&[7u8; 32], &jar, None);
        let at = |n: &str| sc.find(n).unwrap_or_else(|| panic!("{n} missing in {sc}"));
        assert!(at("u=$(umask)") < at("umask 077"));
        assert!(at("umask 077") < at("mv $t"));
        assert!(at("mv $t") < at("umask $u"));
        assert!(at("umask $u") < at("app_process"));
        // the device compares the pushed jar with the digest given, before it runs it
        assert!(at(&format!("= {} ]", hex(&jar.sha256))) < at("app_process"));
    }

    fn gone() -> Result<UiSession, ConnectError> {
        Err(ConnectError::Miss(Miss::Gone("closed".into())))
    }

    #[test]
    fn a_started_helper_that_keeps_closing_on_us_is_a_squatter() {
        let mut tries = 0;
        let r = connect_started(Duration::ZERO, || {
            tries += 1;
            gone()
        });
        assert!(matches!(r, Err(OpenError::Squatted)));
        assert_eq!(
            tries, 40,
            "the whole retry window is used before the verdict"
        );
    }

    #[test]
    fn a_helper_still_coming_up_is_waited_for_not_called_a_squatter() {
        let mut tries = 0;
        let r = connect_started(Duration::ZERO, || {
            tries += 1;
            Err(ConnectError::Miss(Miss::NoSocket("closed".into())))
        });
        assert!(matches!(r, Err(OpenError::Miss(Miss::NoSocket(_)))));
        assert_eq!(tries, 40);
    }

    #[test]
    fn busy_and_other_misses_end_the_retries_at_once() {
        for m in [Miss::Busy, Miss::Other("x".into()), Miss::BadProof] {
            let mut tries = 0;
            let want_squat = matches!(m, Miss::BadProof);
            let r = connect_started(Duration::ZERO, || {
                tries += 1;
                Err(ConnectError::Miss(m.clone()))
            });
            assert_eq!(tries, 1);
            assert_eq!(matches!(r, Err(OpenError::Squatted)), want_squat);
        }
    }
}
