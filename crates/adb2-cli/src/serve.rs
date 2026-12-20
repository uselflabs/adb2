//! `adb2 serve --stdio` (JSON-RPC over stdin/stdout, one warm process) and `adb2 agent getprop`.
//!
//! Warm state: a `host:track-devices` cache (so `devices` never touches a socket) and one open
//! adb2-agent session per device. The agent binary comes from `$ADB2_AGENT_DIR` (default: the
//! directory of this executable), file `adb2-agent-<rust-triple>`.

use crate::rpc::{self, ExecResult, OpErr, Ops};
use adb2_core::agent::{AgentError, AgentSession};
use adb2_core::transport::{Deadline, Error, Server};
use adb2_proto::smart::Selector;
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// An agent that failed is not retried for this long.
const AGENT_RETRY: Duration = Duration::from_secs(3);
const FIRST_LIST_TIMEOUT: Duration = Duration::from_secs(2);
const DEVICES_FALLBACK_TIMEOUT: Duration = Duration::from_secs(2);

struct Settings {
    server: SocketAddr,
    /// The device the global options chose (`-s`, `-t`, `-d`, `-e`, `ANDROID_SERIAL`): the default
    /// for a request that names none.
    selector: Selector,
    /// `--timeout`: the default per-request deadline (a request's `timeout_ms` overrides it).
    timeout_ms: Option<u64>,
}

/// `devices` JSON from `serial\tstate\n` lines.
fn devices_to_json(list: &[u8]) -> Arc<str> {
    let v: Vec<serde_json::Value> = String::from_utf8_lossy(list)
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(s, st)| {
            serde_json::json!({"serial": s, "state": st.split_whitespace().next().unwrap_or(st)})
        })
        .collect();
    Arc::from(serde_json::Value::Array(v).to_string())
}

/// What the track-devices thread knows. `Down` means the tracker connection broke: the cache is
/// not trusted until it reconnects.
enum DevState {
    Fresh(Arc<str>),
    Down(String),
}

/// Per-device memory of how the agent has behaved, so one bad device or file neither burns every
/// request's time nor is retried in a tight loop.
#[derive(Default)]
struct AgentBook {
    /// Devices whose agent failed, and when: retried after [`AGENT_RETRY`].
    broken: HashMap<String, Instant>,
    /// Devices where the fast start failed: go straight to the checked deploy until one succeeds.
    no_fast: std::collections::HashSet<String>,
    /// Devices that must never use the agent in this process (adbd is root, or no sha256sum/stat),
    /// with the reason; their requests go to shell v2.
    unsupported: HashMap<String, String>,
}

impl AgentBook {
    /// May the agent be tried for `key` now? `Ok(fast)`: whether to try the fast start first.
    fn gate(&mut self, key: &str) -> Result<bool, String> {
        if let Some(why) = self.unsupported.get(key) {
            return Err(why.clone());
        }
        if let Some(at) = self.broken.get(key) {
            if at.elapsed() < AGENT_RETRY {
                return Err("agent unavailable for this device (recent failure)".into());
            }
            self.broken.remove(key);
        }
        Ok(!self.no_fast.contains(key))
    }

    fn opened(&mut self, key: &str) {
        self.no_fast.remove(key);
    }

    fn open_failed(&mut self, key: &str, tried_fast: bool, e: &AgentError) {
        if let AgentError::Unsupported(_) = e {
            self.unsupported.insert(key.to_string(), e.to_string());
            return;
        }
        // any failure of the fast start, a timeout waiting for a silent file included, sends the
        // next request straight to the checked deploy
        if tried_fast {
            self.no_fast.insert(key.to_string());
        }
        // A timeout is not the agent's fault: the next request may reopen at once.
        if !matches!(e, AgentError::Timeout) {
            self.broken.insert(key.to_string(), Instant::now());
        }
    }

    /// An open session broke (out of step, closed, timed out).
    fn session_failed(&mut self, key: &str, e: &AgentError) {
        if !matches!(e, AgentError::Timeout) {
            self.broken.insert(key.to_string(), Instant::now());
        }
    }
}

struct Live {
    server: Server,
    default_selector: Selector,
    default_timeout_ms: Option<u64>,
    sessions: HashMap<String, AgentSession>,
    book: AgentBook,
    devices: Arc<Mutex<DevState>>,
}

fn bin_for(triple: &str) -> Option<Vec<u8>> {
    let dir = std::env::var_os("ADB2_AGENT_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_exe().ok()?.parent().map(Into::into))?;
    std::fs::read(dir.join(format!("adb2-agent-{triple}"))).ok()
}

fn op_err(e: &AgentError, may_have_run: bool) -> OpErr {
    OpErr {
        msg: e.to_string(),
        may_have_run,
        timeout: matches!(e, AgentError::Timeout),
        stale: matches!(e, AgentError::Transport(Error::StaleServer(_))),
    }
}

/// A transport failure from the host side. Out of time is a timeout, a version mismatch is stale.
fn transport_err(e: &Error, may_have_run: bool) -> OpErr {
    OpErr {
        msg: e.to_string(),
        may_have_run,
        timeout: e.is_timeout(),
        stale: matches!(e, Error::StaleServer(_)),
    }
}

/// Collects up to `max` bytes. The first byte over the cap is refused with an error, which ends
/// the shell session (`stop_on_write_error`) and closes the stream.
struct Capped {
    buf: Vec<u8>,
    max: usize,
    over: bool,
}

impl Write for Capped {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let room = self.max - self.buf.len();
        self.buf.extend_from_slice(&data[..data.len().min(room)]);
        if data.len() > room {
            self.over = true;
            return Err(std::io::Error::other("output cap reached"));
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Live {
    fn new(s: &Settings) -> Live {
        let server = Server::new(s.server);
        // First list synchronously (bounded), so the very first `devices` is already right; then
        // a thread keeps it current and flips the state to Down the moment the tracker breaks.
        // The whole of it (version check, connect, request, first list) shares one deadline.
        let setup = Deadline::after(FIRST_LIST_TIMEOUT);
        let first = server
            .with_deadline(setup)
            .track_devices()
            .and_then(|mut t| {
                t.set_timeout(Some(setup.remaining()?))?;
                let l = t.next_list()?;
                t.set_timeout(None)?;
                Ok((t, l))
            });
        let (state, mut tracker) = match first {
            Ok((t, l)) => (DevState::Fresh(devices_to_json(&l)), Some(t)),
            Err(e) => (DevState::Down(e.to_string()), None),
        };
        let devices = Arc::new(Mutex::new(state));
        let (cache, srv) = (devices.clone(), server.clone());
        std::thread::spawn(move || {
            loop {
                let mut t = match tracker.take() {
                    Some(t) => t,
                    None => match srv.track_devices() {
                        Ok(t) => t,
                        Err(e) => {
                            *cache.lock().unwrap() = DevState::Down(e.to_string());
                            std::thread::sleep(Duration::from_secs(1));
                            continue;
                        }
                    },
                };
                loop {
                    match t.next_list() {
                        Ok(l) => *cache.lock().unwrap() = DevState::Fresh(devices_to_json(&l)),
                        Err(e) => {
                            *cache.lock().unwrap() = DevState::Down(e.to_string());
                            break;
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        });
        Live {
            server,
            default_selector: s.selector.clone(),
            default_timeout_ms: s.timeout_ms,
            sessions: HashMap::new(),
            book: AgentBook::default(),
            devices,
        }
    }

    fn selector(&self, serial: Option<&str>) -> (String, Selector) {
        if let Some(s) = serial {
            return (s.to_string(), Selector::Serial(s.to_string()));
        }
        // the key names the session: serials are their own key, the others cannot collide with one
        let key = match &self.default_selector {
            Selector::Serial(s) => s.clone(),
            Selector::TransportId(id) => format!("-t {id}"),
            Selector::Usb => "-d".into(),
            Selector::Local => "-e".into(),
            Selector::Any => String::new(),
        };
        (key, self.default_selector.clone())
    }

    /// Run `f` on the device's agent session, opening it if needed. `idempotent` says whether a
    /// failure after the request was sent is safe to hand to shell v2.
    fn with_agent<T>(
        &mut self,
        serial: Option<&str>,
        dl: Deadline,
        idempotent: bool,
        f: impl FnOnce(&mut AgentSession) -> Result<T, AgentError>,
    ) -> Result<T, OpErr> {
        let (key, sel) = self.selector(serial);
        let fast = self.book.gate(&key).map_err(|msg| OpErr {
            msg,
            may_have_run: false,
            timeout: false,
            stale: false,
        })?;
        if !self.sessions.contains_key(&key) {
            match AgentSession::open_with(&self.server, &sel, &bin_for, dl, fast) {
                Ok(s) => {
                    self.book.opened(&key);
                    self.sessions.insert(key.clone(), s);
                }
                Err(e) => {
                    self.book.open_failed(&key, fast, &e);
                    return Err(op_err(&e, false));
                }
            }
        }
        let s = self.sessions.get_mut(&key).expect("inserted above");
        s.set_deadline(Some(dl));
        match f(s) {
            Ok(v) => Ok(v),
            // The agent answered with an error and is still in step. For EXEC this means the
            // program could not be started, so nothing ran.
            Err(AgentError::Remote(msg)) => Err(OpErr {
                msg,
                may_have_run: false,
                timeout: false,
                stale: false,
            }),
            Err(e) => {
                // Out of step (timeout, closed stream, bad frame): drop it. A timeout is not the
                // agent's fault, so the next request may reopen at once; other failures back off.
                self.sessions.remove(&key);
                self.book.session_failed(&key, &e);
                Err(op_err(&e, !idempotent))
            }
        }
    }
}

impl Ops for Live {
    fn default_timeout_ms(&self) -> Option<u64> {
        self.default_timeout_ms
    }

    fn devices_json(&mut self, dl: Deadline) -> Result<Arc<str>, OpErr> {
        let why = match &*self.devices.lock().unwrap() {
            DevState::Fresh(j) => return Ok(j.clone()),
            DevState::Down(why) => why.clone(),
        };
        // The tracker is down: ask the server directly rather than answer from a stale cache.
        match self
            .server
            .with_deadline(dl)
            .devices_timeout(DEVICES_FALLBACK_TIMEOUT)
        {
            Ok(l) => Ok(devices_to_json(&l)),
            Err(e) => {
                let mut o = transport_err(&e, false);
                if !o.stale && !o.timeout {
                    o.msg = format!("adb server unreachable: {e} (tracker: {why})");
                }
                Err(o)
            }
        }
    }

    fn agent_getprop(
        &mut self,
        serial: Option<&str>,
        name: &str,
        dl: Deadline,
    ) -> Result<Vec<u8>, OpErr> {
        self.with_agent(serial, dl, true, |s| s.getprop(name))
    }

    fn agent_getprop_many(
        &mut self,
        serial: Option<&str>,
        names: &[String],
        dl: Deadline,
    ) -> Result<Vec<Vec<u8>>, OpErr> {
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        self.with_agent(serial, dl, true, |s| s.getprop_pipelined(&refs))
    }

    fn agent_exec(
        &mut self,
        serial: Option<&str>,
        argv: &[String],
        max_output: usize,
        dl: Deadline,
    ) -> Result<ExecResult, OpErr> {
        let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
        self.with_agent(serial, dl, false, |s| s.exec(&refs, max_output))
            .map(|o| ExecResult {
                code: o.code,
                stdout: o.stdout,
                stderr: o.stderr,
                truncated: o.truncated,
                // the agent drains the stream past the cap: the exit code is the command's own
                stopped: false,
            })
    }

    fn agent_stat(
        &mut self,
        serial: Option<&str>,
        path: &str,
        dl: Deadline,
    ) -> Result<(u32, u64, i64), OpErr> {
        self.with_agent(serial, dl, true, |s| s.stat(path))
    }

    fn agent_read_file(
        &mut self,
        serial: Option<&str>,
        path: &str,
        dl: Deadline,
    ) -> Result<Vec<u8>, OpErr> {
        self.with_agent(serial, dl, true, |s| s.read_file(path))
    }

    fn shell_v2(
        &mut self,
        serial: Option<&str>,
        command: &str,
        max_output: usize,
        dl: Deadline,
    ) -> Result<ExecResult, OpErr> {
        let (_, sel) = self.selector(serial);
        let session = self
            .server
            .with_deadline(dl)
            .open_shell(&sel, None, command)
            .map_err(|e| transport_err(&e, e.command_may_have_started()))?;
        let mut out = Capped {
            buf: Vec::new(),
            max: max_output,
            over: false,
        };
        let mut err = Capped {
            buf: Vec::new(),
            max: max_output,
            over: false,
        };
        // stop_on_write_error: past the cap the stream is closed (which may kill the remote
        // command) instead of buffering without bound.
        let code = session
            .with_deadline(dl)
            .run(std::io::empty(), &mut out, &mut err, true)
            .map_err(|e| OpErr {
                msg: e.to_string(),
                may_have_run: true,
                timeout: adb2_core::transport::is_timeout(&e),
                stale: false,
            })?;
        let stopped = out.over || err.over;
        Ok(ExecResult {
            code,
            stdout: out.buf,
            stderr: err.buf,
            truncated: stopped,
            stopped,
        })
    }
}

fn serve_stdio(s: &Settings) -> ExitCode {
    let mut live = Live::new(s);
    let mut out = std::io::stdout().lock();
    let mut input = std::io::stdin().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        // Bytes, not a String: a line that is not UTF-8 is a parse error for that line only.
        match input.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return ExitCode::SUCCESS,
            Ok(_) => {}
        }
        let reply = match std::str::from_utf8(&line) {
            Ok(t) if t.trim().is_empty() => continue,
            Ok(t) => rpc::handle_line(t, &mut live),
            Err(_) => Some(rpc::parse_error()),
        };
        let Some(mut resp) = reply else { continue };
        resp.push('\n');
        if out
            .write_all(resp.as_bytes())
            .and_then(|()| out.flush())
            .is_err()
        {
            return ExitCode::SUCCESS;
        }
    }
}

/// `adb2 agent getprop <name>...`: values one per line on stdout, route on stderr.
fn agent_getprop(s: &Settings, names: &[String]) -> ExitCode {
    let mut live = Live::new(s);
    let req = serde_json::json!({"jsonrpc":"2.0","id":1,"method":"agent.getprop","params":{"names":names}});
    let resp: serde_json::Value = rpc::handle_line(&req.to_string(), &mut live)
        .and_then(|r| serde_json::from_str(&r).ok())
        .unwrap_or_default();
    if let Some(r) = resp.get("result") {
        for v in r["values"].as_array().into_iter().flatten() {
            let _ = writeln!(std::io::stdout(), "{}", v.as_str().unwrap_or_default());
        }
        let _ = writeln!(
            std::io::stderr(),
            "via: {}",
            r["via"].as_str().unwrap_or("?")
        );
        return ExitCode::SUCCESS;
    }
    let _ = writeln!(
        std::io::stderr(),
        "error: {}",
        resp["error"]["message"].as_str().unwrap_or("failed")
    );
    ExitCode::from(1)
}

/// `Some` when `args` is one of our own commands (not stock's).
/// Why an adb2-only command could not start: a usage error (exit 2), never a hand-over to stock.
pub struct Usage(pub String);

/// Which adb2-only subcommand the command line names, if any, with its arguments after the word.
/// The decision is made on the argv after the global options are split off, so `adb2 -s X serve
/// --stdio` and `adb2 --json -P 5146 serve --stdio` reach here the same as `adb2 serve --stdio`.
pub fn is_adb2_only(word: &str) -> bool {
    matches!(word, "serve" | "agent")
}

/// The property names after `agent getprop`, and the serial of the older `-s X` spelling.
fn getprop_args(args: &[&str]) -> (Vec<String>, Option<String>) {
    let (mut names, mut serial) = (Vec::new(), None);
    let mut it = args.iter();
    while let Some(x) = it.next() {
        if *x == "-s" {
            serial = it.next().map(|v| (*v).to_string());
        } else if !x.starts_with('-') {
            names.push((*x).to_string());
        }
    }
    (names, serial)
}

/// `--via stock agent getprop A B`: rewrite the command line into its written stock recipe,
/// `adb <globals> shell 'getprop A; getprop B'` (the route table's `stock` text), which then runs
/// through the ordinary stock path. A name a remote shell could read as anything but a name is
/// refused, so the recipe cannot run something else.
pub fn stock_recipe(sp: &mut crate::opts::Split) -> Result<(), Usage> {
    let i = sp
        .command
        .ok_or_else(|| Usage("agent: usage `agent getprop <name>...`".into()))?;
    let rest: Vec<&str> = sp.args[i + 1..].iter().filter_map(|a| a.to_str()).collect();
    let ["getprop", args @ ..] = rest.as_slice() else {
        return Err(Usage("agent: usage `agent getprop <name>...`".into()));
    };
    let (names, serial) = getprop_args(args);
    if names.is_empty() {
        return Err(Usage("agent: usage `agent getprop <name>...`".into()));
    }
    let ok = |n: &str| {
        !n.is_empty()
            && n.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    if let Some(bad) = names.iter().find(|n| !ok(n)) {
        return Err(Usage(format!("agent getprop: bad property name '{bad}'")));
    }
    let script = names
        .iter()
        .map(|n| format!("getprop {n}"))
        .collect::<Vec<_>>()
        .join("; ");
    sp.args.truncate(i);
    if let Some(s) = serial {
        sp.args.push("-s".into());
        sp.args.push(s.into());
    }
    sp.args.push("shell".into());
    sp.args.push(script.into());
    Ok(())
}

/// Run `serve` or `agent` for a split command line. `None` when the word is not one of ours.
pub fn try_run(sp: &crate::opts::Split) -> Option<Result<ExitCode, Usage>> {
    let i = sp.command?;
    let word = sp.args[i].to_str()?;
    if !is_adb2_only(word) {
        return None;
    }
    Some(run_adb2_only(sp, word))
}

fn run_adb2_only(sp: &crate::opts::Split, word: &str) -> Result<ExitCode, Usage> {
    let strs: Vec<&str> = sp
        .args
        .iter()
        .map(|a| a.to_str())
        .collect::<Option<_>>()
        .ok_or_else(|| Usage(format!("{word}: arguments must be valid UTF-8")))?;
    let g = crate::opts::parse_globals(&strs, &|k| std::env::var_os(k)).map_err(|why| {
        Usage(format!(
            "{word}: cannot use these global options here ({why})"
        ))
    })?;
    let settings = Settings {
        server: g.server,
        selector: g.selector,
        timeout_ms: sp.timeout_ms,
    };
    match (word, g.rest) {
        ("serve", rest) if rest.contains(&"--stdio") => Ok(serve_stdio(&settings)),
        ("serve", _) => Err(Usage(
            "serve: only `serve --stdio` exists (JSON-RPC over stdin/stdout); see docs/agents/USING-ADB2.md"
                .into(),
        )),
        ("agent", ["getprop", args @ ..]) if !args.is_empty() => {
            let (names, serial) = getprop_args(args);
            let selector = serial.map_or(settings.selector.clone(), Selector::Serial);
            let settings = Settings {
                selector,
                ..settings
            };
            Ok(agent_getprop(&settings, &names))
        }
        _ => Err(Usage(
            "agent: usage `agent getprop <name>...`; see docs/agents/USING-ADB2.md".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timeout() -> AgentError {
        AgentError::Timeout
    }
    fn proto() -> AgentError {
        AgentError::Protocol("x".into())
    }

    #[test]
    fn a_failed_fast_start_is_not_repeated_until_a_checked_deploy_succeeds() {
        let mut b = AgentBook::default();
        assert_eq!(b.gate("d"), Ok(true));
        b.open_failed("d", true, &timeout());
        assert_eq!(
            b.gate("d"),
            Ok(false),
            "a timeout waiting for a silent file counts"
        );
        b.open_failed("d", false, &timeout());
        assert_eq!(b.gate("d"), Ok(false));
        b.opened("d");
        assert_eq!(b.gate("d"), Ok(true), "a success re-enables the fast start");
        // other devices are unaffected
        b.open_failed("d", true, &timeout());
        assert_eq!(b.gate("other"), Ok(true));
    }

    #[test]
    fn a_non_timeout_failure_backs_off_a_timeout_does_not() {
        let mut b = AgentBook::default();
        b.open_failed("d", true, &timeout());
        assert!(b.gate("d").is_ok(), "a timeout is retried at once");
        b.open_failed("d", false, &proto());
        assert!(b.gate("d").unwrap_err().contains("recent failure"));
        b.session_failed("e", &timeout());
        assert!(b.gate("e").is_ok());
        b.session_failed("e", &proto());
        assert!(b.gate("e").is_err());
    }

    #[test]
    fn an_unsupported_device_stays_unsupported_for_the_process() {
        let mut b = AgentBook::default();
        b.open_failed(
            "d",
            true,
            &AgentError::Unsupported("adbd runs as root".into()),
        );
        for _ in 0..3 {
            assert!(b.gate("d").unwrap_err().contains("root"));
        }
        b.opened("d");
        assert!(b.gate("d").is_err(), "not lifted by anything");
        assert!(b.gate("other").is_ok());
    }

    #[test]
    fn capped_keeps_exactly_the_cap_then_refuses_so_the_stream_is_closed() {
        let mut c = Capped {
            buf: Vec::new(),
            max: 4,
            over: false,
        };
        assert_eq!(c.write(b"ab").unwrap(), 2);
        assert_eq!(c.write(b"cd").unwrap(), 2);
        assert!(!c.over, "exactly at the cap is not over it");
        assert!(c.write(b"e").is_err());
        assert!(c.over);
        assert_eq!(c.buf, b"abcd");
        let mut c = Capped {
            buf: Vec::new(),
            max: 3,
            over: false,
        };
        assert!(c.write(b"abcdef").is_err());
        assert_eq!(c.buf, b"abc");
    }
}
