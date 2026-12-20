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
use std::ffi::OsString;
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
    serial: Option<String>,
}

fn settings(args: &[String]) -> Settings {
    let port = std::env::var("ANDROID_ADB_SERVER_PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(5037);
    let mut serial = std::env::var("ANDROID_SERIAL")
        .ok()
        .filter(|s| !s.is_empty());
    if let Some(i) = args.iter().position(|a| a == "-s") {
        serial = args.get(i + 1).cloned();
    }
    Settings {
        server: SocketAddr::from(([127, 0, 0, 1], port)),
        serial,
    }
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

struct Live {
    server: Server,
    default_serial: Option<String>,
    sessions: HashMap<String, AgentSession>,
    /// Devices whose agent failed, and when: retried after [`AGENT_RETRY`].
    broken: HashMap<String, Instant>,
    /// Devices where the fast start failed and the checked deploy did too: skip the fast start
    /// until a checked deploy succeeds for them.
    no_fast: std::collections::HashSet<String>,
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
            default_serial: s.serial.clone(),
            sessions: HashMap::new(),
            broken: HashMap::new(),
            no_fast: Default::default(),
            devices,
        }
    }

    fn selector(&self, serial: Option<&str>) -> (String, Selector) {
        match serial.or(self.default_serial.as_deref()) {
            Some(s) => (s.to_string(), Selector::Serial(s.to_string())),
            None => (String::new(), Selector::Any),
        }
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
        if let Some(at) = self.broken.get(&key) {
            if at.elapsed() < AGENT_RETRY {
                return Err(OpErr {
                    msg: "agent unavailable for this device (recent failure)".into(),
                    may_have_run: false,
                    timeout: false,
                    stale: false,
                });
            }
            self.broken.remove(&key);
        }
        if !self.sessions.contains_key(&key) {
            let fast = !self.no_fast.contains(&key);
            match AgentSession::open_with(&self.server, &sel, &bin_for, dl, fast) {
                Ok(s) => {
                    self.no_fast.remove(&key);
                    self.sessions.insert(key.clone(), s);
                }
                Err(e) => {
                    if fast && !matches!(e, AgentError::Timeout) {
                        self.no_fast.insert(key.clone());
                    }
                    if !matches!(e, AgentError::Timeout) {
                        self.broken.insert(key, Instant::now());
                    }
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
                if !matches!(e, AgentError::Timeout) {
                    self.broken.insert(key, Instant::now());
                }
                Err(op_err(&e, !idempotent))
            }
        }
    }
}

impl Ops for Live {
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
            println!("{}", v.as_str().unwrap_or_default());
        }
        eprintln!("via: {}", r["via"].as_str().unwrap_or("?"));
        return ExitCode::SUCCESS;
    }
    eprintln!(
        "error: {}",
        resp["error"]["message"].as_str().unwrap_or("failed")
    );
    ExitCode::from(1)
}

/// `Some` when `args` is one of our own commands (not stock's).
pub fn try_run(args: &[OsString]) -> Option<ExitCode> {
    let a: Vec<String> = args
        .iter()
        .map(|x| x.to_string_lossy().into_owned())
        .collect();
    match a.first().map(String::as_str) {
        Some("serve") if a.iter().any(|x| x == "--stdio") => Some(serve_stdio(&settings(&a))),
        Some("agent") if a.get(1).map(String::as_str) == Some("getprop") && a.len() > 2 => {
            let mut names = Vec::new();
            let mut it = a[2..].iter();
            while let Some(x) = it.next() {
                if x == "-s" {
                    it.next();
                } else if !x.starts_with('-') {
                    names.push(x.clone());
                }
            }
            Some(agent_getprop(&settings(&a), &names))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
