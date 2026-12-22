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
    /// The whole-run budget of a one-shot (`agent getprop`), setup included.
    budget: Option<crate::budget::Budget>,
    /// The first device list's own cap (never longer than what is left of the budget).
    first_list: Duration,
    resident: crate::resident::Resident,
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
    /// One authenticated UI-helper connection per device key (`ui.dump`, #73).
    ui_sessions: HashMap<String, adb2_core::agent::ui_helper::UiSession>,
    /// The transport id a `ui.tap` / `ui.type` is held to while it runs.
    pinned: Option<u64>,
    book: AgentBook,
    devices: Arc<Mutex<DevState>>,
    resident: crate::resident::Resident,
    /// A one-shot that already missed the resident agent: why. Its agent calls fail at once with
    /// this reason, so the request goes straight to shell v2 (the native route).
    preset_miss: Option<String>,
    /// Device keys whose cached session is a resident daemon's. EXEC never runs there until a
    /// differential run against stock proves the daemon's commands match (signals, disconnect).
    resident_keys: std::collections::HashSet<String>,
}

/// Where the agent files are: `$ADB2_AGENT_DIR`, else the folder of the real adb2 binary. The path
/// is resolved through symlinks (macOS `current_exe()` returns the link, so a `~/.local/bin/adb2`
/// symlink would otherwise look beside the link and never find the agents).
pub(crate) fn agent_dir() -> Option<std::path::PathBuf> {
    if let Some(d) = std::env::var_os("ADB2_AGENT_DIR") {
        return Some(d.into());
    }
    let exe = std::env::current_exe().ok()?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    exe.parent().map(Into::into)
}

fn bin_for(triple: &str) -> Option<Vec<u8>> {
    std::fs::read(agent_dir()?.join(format!("adb2-agent-{triple}"))).ok()
}

/// Say where the missing agent file was looked for, so the fix is visible in `fallback_reason`.
fn explain(e: &AgentError) -> String {
    match e {
        AgentError::NoBinary(_) => {
            let dir = agent_dir().map_or("?".into(), |d| d.display().to_string());
            format!(
                "{e}; looked for adb2-agent-<triple> in {dir} (set ADB2_AGENT_DIR, or keep the release folder together)"
            )
        }
        _ => e.to_string(),
    }
}

fn op_err(e: &AgentError, may_have_run: bool) -> OpErr {
    OpErr {
        msg: explain(e),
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
        let setup = Deadline::after(s.first_list);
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
            ui_sessions: HashMap::new(),
            pinned: None,
            book: AgentBook::default(),
            devices,
            resident: s.resident,
            preset_miss: None,
            resident_keys: Default::default(),
        }
    }

    fn selector(&self, serial: Option<&str>) -> (String, Selector) {
        if let Some(s) = serial {
            return (s.to_string(), Selector::Serial(s.to_string()));
        }
        // its own session key: a warm helper connection to whatever this selector picked before
        // must not answer for the pinned device
        if let Some(id) = self.pinned {
            return (format!("-t {id}"), Selector::TransportId(id));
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

    /// A session (`serve`) first looks for the resident daemon recorded for the device: one
    /// `localabstract:` open instead of an `exec:` start. A miss is not an error: the exec agent
    /// is opened as before (and the daemon started first when `ADB2_RESIDENT=auto`).
    fn resident_session(
        &mut self,
        sel: &Selector,
        dl: Deadline,
    ) -> Result<Option<AgentSession>, OpErr> {
        use adb2_core::agent::resident::ConnectError;
        let crate::resident::Resident::Session { start_inline } = self.resident else {
            return Ok(None);
        };
        let (Selector::Serial(serial), Some(state)) = (sel, crate::resident::state_dir()) else {
            return Ok(None);
        };
        let connect = |me: &Self| {
            AgentSession::connect_resident(
                &me.server,
                sel,
                serial,
                &state,
                &crate::resident::bin_stat,
                dl,
            )
        };
        match connect(self) {
            Ok(s) => return Ok(Some(s)),
            Err(ConnectError::Fatal(e)) => return Err(op_err(&e, false)),
            Err(ConnectError::Miss(_)) => {}
        }
        if !start_inline {
            return Ok(None);
        }
        let ttl = std::env::var("ADB2_AGENT_TTL_SECS")
            .ok()
            .and_then(|t| t.parse().ok());
        // another process is starting it: wait a moment, then go on without the daemon
        match adb2_core::agent::resident::start_bounded(
            &self.server,
            sel,
            serial,
            &state,
            &bin_for,
            &crate::resident::bin_stat,
            dl,
            ttl,
            Some(Duration::from_millis(300)),
        )
        .map(|(rec, _)| rec)
        {
            Ok(_) => Ok(connect(self).ok()),
            Err(AgentError::Timeout) => Err(op_err(&AgentError::Timeout, false)),
            Err(_) => Ok(None),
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
        if let Some(why) = &self.preset_miss {
            return Err(OpErr {
                msg: why.clone(),
                may_have_run: false,
                timeout: false,
                stale: false,
            });
        }
        if !idempotent && self.resident_keys.remove(&key) {
            // a command (EXEC) does not ride the daemon: open the exec agent instead
            self.sessions.remove(&key);
        }
        if idempotent
            && !self.sessions.contains_key(&key)
            && let Some(s) = self.resident_session(&sel, dl)?
        {
            self.sessions.insert(key.clone(), s);
            self.resident_keys.insert(key.clone());
        }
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
                self.resident_keys.remove(&key);
                self.book.session_failed(&key, &e);
                Err(op_err(&e, !idempotent))
            }
        }
    }
}

impl Ops for Live {
    fn pin_device(&mut self, serial: Option<&str>, dl: Deadline) -> Result<(), OpErr> {
        let (_, sel) = self.selector(serial);
        if crate::uiact::names_no_device(&sel) {
            let id = self
                .server
                .with_deadline(dl)
                .transport_id(&sel)
                .map_err(|e| transport_err(&e, false))?;
            self.pinned = Some(id);
        }
        Ok(())
    }

    fn unpin_device(&mut self) {
        self.pinned = None;
    }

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

    fn ui_dump(
        &mut self,
        serial: Option<&str>,
        req: &crate::ui::DumpReq,
        dl: Deadline,
    ) -> Result<crate::ui::DumpReply, crate::ui::OpFail> {
        use crate::route::Via;
        use crate::ui::{DEFAULT_IDLE_MS, DumpReply, Fail, HelperFail, OpFail};
        let (key, sel) = self.selector(serial);
        // the name `ui release` will use, whatever the request is pinned to
        let noted = serial.map_or_else(
            || self.default_selector.clone(),
            |s| Selector::Serial(s.to_owned()),
        );
        let why = if req.via == Via::Stock {
            "--via stock".to_owned()
        } else {
            let mut cache = self.ui_sessions.remove(&key);
            let r = crate::ui::helper_dump(
                &self.server,
                &sel,
                &noted,
                &mut cache,
                req.idle_ms,
                true,
                req.ttl,
                dl,
            );
            if let Some(s) = cache {
                self.ui_sessions.insert(key, s);
            }
            let r = match r {
                Err(HelperFail::Busy(w)) if req.via == Via::Agent => {
                    return Err(OpFail::Typed(Fail::new(
                        "ui_busy",
                        format!("via agent: {w}"),
                    )));
                }
                Err(HelperFail::Busy(w)) => Err(HelperFail::Unavailable(w)),
                r => r,
            };
            match r {
                Ok((xml, origin)) => {
                    return Ok(DumpReply {
                        xml,
                        via: "agent",
                        helper: Some(origin),
                        fallback_reason: None,
                    });
                }
                Err(HelperFail::Ui(e)) => return Err(OpFail::Typed(Fail::from_ui(&e))),
                Err(HelperFail::Timeout) => return Err(OpFail::Typed(Fail::timeout())),
                Err(HelperFail::Device(f)) => return Err(OpFail::Typed(f)),
                Err(HelperFail::Busy(_)) => unreachable!("mapped above"),
                Err(HelperFail::Unavailable(why)) if req.via == Via::Agent => {
                    return Err(OpFail::Typed(Fail::new(
                        "ui_unavailable",
                        format!("via agent: {why}"),
                    )));
                }
                Err(HelperFail::Unavailable(why)) if req.idle_ms != DEFAULT_IDLE_MS => {
                    return Err(OpFail::Typed(Fail::new(
                        "ui_unavailable",
                        format!(
                            "the helper cannot be used ({why}) and the stock recipe cannot honour idle_ms {}",
                            req.idle_ms
                        ),
                    )));
                }
                Err(HelperFail::Unavailable(why)) => format!("{why}; ran the stock recipe"),
            }
        };
        let sentinel = crate::helpers::sentinel();
        let r = self
            .shell_v2(
                serial,
                &adb2_core::uidump::recipe_script(&sentinel),
                crate::rpc::DEFAULT_MAX_OUTPUT,
                dl,
            )
            .map_err(OpFail::Dev)?;
        if r.stopped || r.truncated {
            return Err(OpFail::Typed(Fail::new(
                "output_limit",
                "the dump is larger than the output cap",
            )));
        }
        let sections = adb2_core::helper::parse_sections(
            &sentinel,
            &r.stdout,
            &adb2_core::uidump::SECTION_NAMES,
        )
        .map_err(|m| OpFail::Typed(Fail::new("ui_unavailable", m)))?;
        let xml = adb2_core::uidump::parse_recipe(&sections)
            .map_err(|e| OpFail::Typed(Fail::from_recipe(&e)))?;
        Ok(DumpReply {
            xml,
            via: "shell-v2",
            helper: None,
            fallback_reason: Some(why),
        })
    }

    fn ui_release(
        &mut self,
        serial: Option<&str>,
        dl: Deadline,
    ) -> Result<bool, crate::ui::OpFail> {
        let (key, sel) = self.selector(serial);
        let mut cache = self.ui_sessions.remove(&key);
        crate::ui::helper_release(&self.server, &sel, &mut cache, dl)
            .map_err(crate::ui::OpFail::Typed)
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

    fn shell_v2_watch(
        &mut self,
        serial: Option<&str>,
        command: &str,
        dl: Deadline,
        sink: &mut dyn Write,
    ) -> Result<Option<i32>, OpErr> {
        self.watch(serial, command, dl, sink)
    }
}

impl Live {
    /// The streaming form of [`Ops::shell_v2`]: stdout goes to `sink`, which may end the session
    /// by failing a write.
    fn watch(
        &mut self,
        serial: Option<&str>,
        command: &str,
        dl: Deadline,
        sink: &mut dyn Write,
    ) -> Result<Option<i32>, OpErr> {
        let (_, sel) = self.selector(serial);
        let session = self
            .server
            .with_deadline(dl)
            .open_shell(&sel, None, command)
            .map_err(|e| transport_err(&e, e.command_may_have_started()))?;
        let mut err = Capped {
            buf: Vec::new(),
            max: 64 * 1024,
            over: false,
        };
        let mut out = sink;
        let o = session
            .with_deadline(dl)
            .run_outcome(std::io::empty(), &mut out, &mut err, true)
            .map_err(|e| OpErr {
                msg: e.to_string(),
                may_have_run: true,
                timeout: adb2_core::transport::is_timeout(&e),
                stale: false,
            })?;
        Ok(o.exit_seen.then_some(o.code))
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

/// What `agent getprop` got from the agent (or from shell v2 when the agent could not serve).
pub struct GetpropOk {
    pub names: Vec<String>,
    /// One per name; `None` where the value is not UTF-8 (then `b64` has it).
    pub values: Vec<Option<String>>,
    pub b64: Vec<Option<String>>,
    /// `agent` or `shell-v2`.
    pub via: String,
    pub fallback_reason: Option<String>,
}

pub struct GetpropErr {
    pub kind: crate::json::Kind,
    pub message: String,
}

enum Direct {
    Miss(String),
    Timeout,
}

fn getprop_ok(names: &[String], r: &serde_json::Value) -> GetpropOk {
    let txt = |v: &serde_json::Value| v.as_str().map(str::to_owned);
    let list = |k: &str| -> Vec<Option<String>> {
        r[k].as_array()
            .map(|a| a.iter().map(txt).collect())
            .unwrap_or_default()
    };
    GetpropOk {
        names: names.to_vec(),
        values: list("values"),
        b64: list("values_b64"),
        via: r["via"].as_str().unwrap_or("?").to_owned(),
        fallback_reason: r["fallback_reason"].as_str().map(str::to_owned),
    }
}

/// The resident daemon for the one-shot's device: connect, one pipelined request. Any failure is
/// a `Miss` with its reason (nothing that changes the device was sent: getprop only reads).
fn direct_resident(s: &Settings, names: &[String]) -> Result<Vec<Vec<u8>>, Direct> {
    use adb2_core::agent::resident::ConnectError;
    let Selector::Serial(serial) = &s.selector else {
        return Err(Direct::Miss(
            "resident agent needs a device chosen with -s SERIAL".into(),
        ));
    };
    let Some(state) = crate::resident::state_dir() else {
        return Err(Direct::Miss(
            "no adb2 state directory (set ADB2_STATE_DIR)".into(),
        ));
    };
    let dl = match s.budget {
        Some(b) => Deadline::at(b.end()),
        None => Deadline::after(Duration::from_secs(10)),
    };
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    AgentSession::connect_resident_getprop(
        &Server::new(s.server),
        &s.selector,
        serial,
        &state,
        &crate::resident::bin_stat,
        dl,
        &refs,
    )
    .map(|(_, vals)| vals)
    .map_err(|e| match e {
        ConnectError::Miss(m) => Direct::Miss(m.to_string()),
        // the caller's budget ran out: stock would get no time either. With no `--timeout` the
        // internal 10 s bound is not the user's: that is a miss and stock runs
        ConnectError::Fatal(_) if s.budget.is_some() => Direct::Timeout,
        ConnectError::Fatal(e) => Direct::Miss(e.to_string()),
    })
}

/// One `agent.getprop` batch through the same code as a `serve` request. `budget` bounds all of
/// it: the first device list, the agent open and the request itself.
fn agent_getprop_call(s: &Settings, names: &[String]) -> Result<GetpropOk, GetpropErr> {
    use crate::json::Kind;
    let timed_out = |s: &Settings| GetpropErr {
        kind: Kind::Timeout,
        message: s.budget.map_or_else(|| "timeout".into(), |b| b.message()),
    };
    // A one-shot with a device named goes straight to the resident daemon, before any setup of
    // its own (device tracker, first list): a hit is one `localabstract:` open and one frame.
    let mut preset = None;
    if let crate::resident::Resident::OneShot { start_bg } = s.resident {
        match direct_resident(s, names) {
            Ok(vals) => return Ok(getprop_ok(names, &rpc::values_json(&vals, "agent"))),
            Err(Direct::Timeout) => return Err(timed_out(s)),
            Err(Direct::Miss(why)) => {
                if start_bg && matches!(s.selector, Selector::Serial(_)) {
                    crate::resident::want_start();
                }
                preset = Some(why);
            }
        }
    }
    // setup first: it spends part of the budget, and the request gets what is left
    let mut live = Live::new(s);
    live.preset_miss = preset;
    let mut params = serde_json::json!({ "names": names });
    if let Some(b) = s.budget {
        let left = b.end().saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(timed_out(s));
        }
        params["timeout_ms"] = (left.as_millis().max(1) as u64).into();
    }
    let req = serde_json::json!({"jsonrpc":"2.0","id":1,"method":"agent.getprop","params":params});
    let resp: serde_json::Value = rpc::handle_line(&req.to_string(), &mut live)
        .and_then(|r| serde_json::from_str(&r).ok())
        .unwrap_or_default();
    if let Some(r) = resp.get("result") {
        return Ok(getprop_ok(names, r));
    }
    let msg = resp["error"]["message"].as_str().unwrap_or("failed");
    Err(match resp["error"]["code"].as_i64() {
        Some(rpc::ERR_TIMEOUT) => timed_out(s),
        Some(rpc::ERR_INVALID_PARAMS) => GetpropErr {
            kind: Kind::Usage,
            message: msg.to_owned(),
        },
        // a device-selection failure keeps its typed kind; the rest is a host-side error
        _ => GetpropErr {
            kind: crate::json::classify_fail(msg.as_bytes()),
            message: msg.to_owned(),
        },
    })
}

/// `agent getprop` in `--via auto`: a connect to the resident daemon recorded for `-s SERIAL`, and
/// nothing else. `Ok(Err(why))` is a miss with nothing sent that could run anything (no serial, no
/// record, the daemon gone or not the recorded one, any transport trouble): the caller runs the
/// stock recipe. A hit prints what stock prints (each value's raw bytes, nothing on stderr), or the JSON envelope.
/// Only an exhausted `--timeout` ends the call here, as a timeout, because stock would get no time
/// either. No daemon is started: a one-shot never pays for a session (ADR-0004 §4).
pub fn resident_hit(
    sp: &crate::opts::Split,
    started: Instant,
) -> Result<Result<ExitCode, String>, Usage> {
    let word = sp.word().unwrap_or("agent");
    let owned = utf8_args(sp, word)?;
    let strs: Vec<&str> = owned.iter().map(String::as_str).collect();
    let p = parse(&strs, word)?;
    let names = getprop_names(&p.positional)?;
    let Ok(server) = p.g.server else {
        return Ok(Err("this server option has no resident route".into()));
    };
    if crate::resident::Resident::for_oneshot() == crate::resident::Resident::Off {
        return Ok(Err("ADB2_RESIDENT=off".into()));
    }
    let s = Settings {
        server,
        selector: p.selector.clone(),
        timeout_ms: None,
        budget: sp
            .timeout_ms
            .map(|ms| crate::budget::Budget::new(ms, started)),
        first_list: FIRST_LIST_TIMEOUT,
        resident: crate::resident::Resident::OneShot { start_bg: false },
    };
    let r = match direct_resident(&s, &names) {
        Ok(vals) => {
            if !sp.json {
                // stock prints each value's bytes and a newline, and nothing on stderr
                let mut out = std::io::stdout().lock();
                for v in &vals {
                    let _ = out.write_all(v);
                    let _ = out.write_all(b"\n");
                }
                let _ = out.flush();
                return Ok(Ok(ExitCode::SUCCESS));
            }
            Ok(getprop_ok(&names, &rpc::values_json(&vals, "agent")))
        }
        Err(Direct::Miss(why)) => return Ok(Err(why)),
        Err(Direct::Timeout) => Err(GetpropErr {
            kind: crate::json::Kind::Timeout,
            message: s.budget.map_or_else(|| "timeout".into(), |b| b.message()),
        }),
    };
    Ok(Ok(if sp.json {
        crate::json_run::agent_getprop(&p.selector, started, r)
    } else {
        print_getprop(&s, r)
    }))
}

/// Plain `agent getprop`: values one per line on stdout, route on stderr; a timeout is exit 124.
fn agent_getprop(s: &Settings, names: &[String]) -> ExitCode {
    print_getprop(s, agent_getprop_call(s, names))
}

fn print_getprop(s: &Settings, r: Result<GetpropOk, GetpropErr>) -> ExitCode {
    match r {
        Ok(r) => {
            // the value's own bytes, as stock prints them (a non-UTF-8 value is in `b64`)
            let mut out = std::io::stdout().lock();
            for (i, v) in r.values.iter().enumerate() {
                match v {
                    Some(t) => {
                        let _ = out.write_all(t.as_bytes());
                    }
                    None => {
                        let raw = r
                            .b64
                            .get(i)
                            .and_then(|b| b.as_deref())
                            .and_then(rpc::unbase64);
                        let _ = out.write_all(&raw.unwrap_or_default());
                    }
                }
                let _ = out.write_all(b"\n");
            }
            let _ = out.flush();
            let _ = writeln!(std::io::stderr(), "via: {}", r.via);
            ExitCode::SUCCESS
        }
        Err(e) if e.kind == crate::json::Kind::Timeout && s.budget.is_some() => {
            let _ = writeln!(std::io::stderr(), "adb2: {}", e.message);
            ExitCode::from(crate::budget::EXIT_TIMEOUT)
        }
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "error: {}", e.message);
            ExitCode::from(1)
        }
    }
}

/// Why an adb2-only command could not start: a usage error (exit 2), never a hand-over to stock.
pub struct Usage(pub String);

/// `serve` and `agent` are ours: the decision is made on the argv after the global options are
/// split off, so `adb2 -s X serve --stdio` and `adb2 --json -P 5146 serve --stdio` reach here the
/// same as `adb2 serve --stdio`.
pub fn is_adb2_only(word: &str) -> bool {
    matches!(word, "serve" | "agent")
}

/// A property name a device shell passes through untouched: init's `IsLegalPropertyName`
/// (`init/util.cpp:381-405` at android-17.0.0_r2: alphanumerics and `._-@:`, no leading or
/// trailing `.`, no `..`), and no leading `-`, which `getprop` would read as an option.
fn valid_prop_name(n: &str) -> bool {
    !n.is_empty()
        && !n.starts_with(['-', '.'])
        && !n.ends_with('.')
        && !n.contains("..")
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-@:".contains(&b))
}

pub(crate) fn selector_tokens(sel: &Selector) -> Vec<String> {
    match sel {
        Selector::Serial(s) => vec!["-s".into(), s.clone()],
        Selector::TransportId(id) => vec!["-t".into(), id.to_string()],
        Selector::Usb => vec!["-d".into()],
        Selector::Local => vec!["-e".into()],
        Selector::Any => vec![],
    }
}

/// The arguments after `serve` / `agent getprop` / `ui`: the old spelling put the device options
/// there (`serve --stdio -s X`), so `-s X`, `-t N`, `-d`, `-e` are accepted among them; every other
/// token is a positional (`--stdio`, property names, `ui`'s own words) for the caller to judge. In
/// `ui type` they end at `--`.
fn after_word(rest: &[&str]) -> Result<(Vec<String>, Option<Selector>), String> {
    let (mut positional, mut sel): (Vec<String>, Option<Selector>) = (Vec::new(), None);
    let set = |s: Selector, sel: &mut Option<Selector>| -> Result<(), String> {
        match sel {
            Some(_) => Err("a device option is given twice".into()),
            None => {
                *sel = Some(s);
                Ok(())
            }
        }
    };
    let mut it = rest.iter();
    while let Some(x) = it.next() {
        match *x {
            "-s" => {
                let v = it.next().ok_or("-s needs a serial")?;
                set(Selector::Serial((*v).into()), &mut sel)?;
            }
            "-t" => {
                let v = it.next().ok_or("-t needs a transport id")?;
                let id = v.parse().map_err(|_| "-t needs a transport id")?;
                set(Selector::TransportId(id), &mut sel)?;
            }
            "-d" => set(Selector::Usb, &mut sel)?,
            "-e" => set(Selector::Local, &mut sel)?,
            // `ui type -- -d`: what follows is the text, not a device option. Only there: in
            // `ui find --text -- -d` the `--` is a value and `-d` still selects
            "--" if positional.first().is_some_and(|w| w == "type") => {
                positional.push("--".to_owned());
                positional.extend(it.by_ref().map(|a| (*a).to_owned()));
            }
            other => positional.push(other.to_owned()),
        }
    }
    Ok((positional, sel))
}

/// The device: a device option after the command word may repeat one in front of it, but not
/// contradict it; with none in front, it replaces `ANDROID_SERIAL`.
fn device(
    leading: &Selector,
    leading_explicit: bool,
    trailing: Option<Selector>,
) -> Result<Selector, String> {
    match trailing {
        None => Ok(leading.clone()),
        Some(t) if !leading_explicit || &t == leading => Ok(t),
        Some(_) => {
            Err("the device is given twice and differently (before and after the command)".into())
        }
    }
}

/// Whether the global options in `strs[..command_at]` chose a device themselves.
pub(crate) fn names_a_device(prefix: &[&str]) -> bool {
    prefix.iter().any(|t| {
        matches!(*t, "-s" | "-t" | "-d" | "-e")
            || ((t.starts_with("-s") || t.starts_with("-t"))
                && t.as_bytes().get(2).is_some_and(u8::is_ascii_digit))
    })
}

struct Parsed<'a> {
    g: crate::opts::Globals<'a>,
    selector: Selector,
    /// Positional arguments after the word (`--stdio`, or property names).
    positional: Vec<String>,
}

fn parse<'a>(strs: &'a [&'a str], word: &str) -> Result<Parsed<'a>, Usage> {
    let usage = |m: String| Usage(format!("{word}: {m}"));
    let g = crate::opts::parse_globals(strs, &|k| std::env::var_os(k))
        .map_err(|why| usage(format!("cannot use these global options here ({why})")))?;
    // the two walkers (this one and `split_json`) must name the same command; a prefix that
    // stock itself refuses (`server`, `--one-device`...) would otherwise run on defaults
    if g.command != Some(word) {
        return Err(usage(format!(
            "unexpected '{}' among the global options",
            g.command.unwrap_or("")
        )));
    }
    let at = strs.len() - g.rest.len() - 1;
    let (positional, trailing) = after_word(g.rest).map_err(&usage)?;
    let selector = device(&g.selector, names_a_device(&strs[..at]), trailing).map_err(&usage)?;
    Ok(Parsed {
        g,
        selector,
        positional,
    })
}

/// `agent getprop` names, validated the same way for the agent and for the stock recipe.
fn getprop_names(positional: &[String]) -> Result<Vec<String>, Usage> {
    let [first, names @ ..] = positional else {
        return Err(Usage("agent: usage `agent getprop <name>...`".into()));
    };
    if first != "getprop" || names.is_empty() {
        return Err(Usage("agent: usage `agent getprop <name>...`".into()));
    }
    if let Some(bad) = names.iter().find(|n| !valid_prop_name(n)) {
        return Err(Usage(format!("agent getprop: bad property name '{bad}'")));
    }
    Ok(names.to_vec())
}

fn utf8_args(sp: &crate::opts::Split, word: &str) -> Result<Vec<String>, Usage> {
    sp.args
        .iter()
        .map(|a| a.to_str().map(str::to_owned))
        .collect::<Option<_>>()
        .ok_or_else(|| Usage(format!("{word}: arguments must be valid UTF-8")))
}

/// What `agent getprop` asked for, kept when the command line is rewritten into its stock recipe,
/// so the JSON envelope can still be `agent getprop`'s (one shape for every route).
#[derive(Clone)]
pub struct Recipe {
    pub names: Vec<String>,
    /// The device the globals and the trailing options chose together.
    pub selector: Selector,
    /// `Some` in JSON mode: the line that ends each value in the recipe's output.
    pub sentinel: Option<String>,
}

/// `--via stock agent getprop A B`, and `agent getprop A B` by default: rewrite the command line
/// into its written stock recipe, `adb <globals> shell 'getprop A; getprop B'` (the route
/// table's `stock` text), which then runs through the ordinary stock path. In JSON mode each
/// value is followed by a sentinel line (`getprop A; echo S; getprop B; echo S`), so multi-line
/// and empty values split exactly and the output becomes the same `values` object the agent gives.
pub fn stock_recipe(sp: &mut crate::opts::Split) -> Result<Recipe, Usage> {
    let owned = utf8_args(sp, "agent")?;
    let strs: Vec<&str> = owned.iter().map(String::as_str).collect();
    let i = sp
        .command
        .ok_or_else(|| Usage("agent: usage `agent getprop <name>...`".into()))?;
    let p = parse(&strs, "agent")?;
    let names = getprop_names(&p.positional)?;
    let (_, trailing) = after_word(&strs[i + 1..]).map_err(|m| Usage(format!("agent: {m}")))?;
    let sentinel = sp.json.then(|| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        format!("@@adb2-{}-{nanos}@@", std::process::id())
    });
    let script = names
        .iter()
        .map(|n| match &sentinel {
            Some(s) => format!("getprop {n}; echo {s}"),
            None => format!("getprop {n}"),
        })
        .collect::<Vec<_>>()
        .join("; ");
    sp.args.truncate(i);
    if let Some(t) = trailing {
        sp.args
            .extend(selector_tokens(&t).into_iter().map(Into::into));
    }
    sp.command = Some(sp.args.len());
    sp.args.push("shell".into());
    sp.args.push(script.into());
    Ok(Recipe {
        names,
        selector: p.selector,
        sentinel,
    })
}

/// Run `serve` or `agent` for a split command line. `None` when the word is not one of ours.
pub fn try_run(sp: &crate::opts::Split, started: Instant) -> Option<Result<ExitCode, Usage>> {
    let word = sp.word()?;
    if !is_adb2_only(word) {
        return None;
    }
    Some(run_adb2_only(sp, word, started))
}

fn run_adb2_only(sp: &crate::opts::Split, word: &str, started: Instant) -> Result<ExitCode, Usage> {
    let owned = utf8_args(sp, word)?;
    let strs: Vec<&str> = owned.iter().map(String::as_str).collect();
    let p = parse(&strs, word)?;
    let server = p.g.server.map_err(|why| {
        Usage(format!(
            "{word}: cannot use this server option here ({why})"
        ))
    })?;
    let settings = Settings {
        server,
        selector: p.selector.clone(),
        // only the explicit flag is a session's default deadline: `ADB2_TIMEOUT_MS` is for
        // bounded plans, and a session is not one
        timeout_ms: if sp.timeout_from_env {
            None
        } else {
            sp.timeout_ms
        },
        budget: sp
            .timeout_ms
            .map(|ms| crate::budget::Budget::new(ms, started)),
        first_list: FIRST_LIST_TIMEOUT,
        resident: if word == "serve" {
            crate::resident::Resident::for_session()
        } else {
            crate::resident::Resident::for_oneshot()
        },
    };
    match word {
        "serve" => {
            if p.positional != ["--stdio"] {
                return Err(Usage(
                    "serve: only `serve --stdio` exists (JSON-RPC over stdin/stdout); see docs/agents/USING-ADB2.md"
                        .into(),
                ));
            }
            Ok(serve_stdio(&settings))
        }
        _ => {
            if let Some(sub @ ("up" | "down" | "status")) = p.positional.first().map(String::as_str)
            {
                return agent_ctl(&settings, sub, &p, sp.json, started);
            }
            let names = getprop_names(&p.positional)?;
            let mut settings = settings;
            if let Some(b) = settings.budget {
                let left = b.end().saturating_duration_since(Instant::now());
                settings.first_list = settings.first_list.min(left);
            }
            let code = if sp.json {
                let r = agent_getprop_call(&settings, &names);
                crate::json_run::agent_getprop(&p.selector, started, r)
            } else {
                agent_getprop(&settings, &names)
            };
            // output is out: a one-shot that found no daemon starts one for the next call
            if crate::resident::start_wanted()
                && let (Selector::Serial(serial), Some(state), Some(at)) =
                    (&p.selector, crate::resident::state_dir(), sp.command)
                && state.lock_start(serial, crate::resident::LOCK_WINDOW)
            {
                crate::resident::spawn_background_start(
                    &sp.args[..at],
                    &selector_tokens(&p.selector),
                );
            }
            Ok(code)
        }
    }
}

/// `agent up|down|status`: the resident daemon's lifecycle.
fn agent_ctl(
    s: &Settings,
    sub: &str,
    p: &Parsed<'_>,
    json: bool,
    started: Instant,
) -> Result<ExitCode, Usage> {
    use crate::json::Kind;
    let op = format!("agent {sub}");
    let extra = &p.positional[1..];
    let background = sub == "up" && extra == ["--background"];
    if !extra.is_empty() && !background {
        return Err(Usage(format!("{op}: unexpected argument '{}'", extra[0])));
    }
    let Selector::Serial(serial) = &p.selector else {
        return Err(Usage(format!(
            "{op}: choose the device with -s SERIAL (the daemon is recorded per serial)"
        )));
    };
    let r = ctl_run(s, sub, serial, background);
    if json {
        return Ok(crate::json_run::agent_ctl(&op, &p.selector, started, r));
    }
    Ok(match r {
        Ok(f) => {
            let get = |k: &str| f.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str());
            let line = match (sub, get("running"), get("started"), get("stopped")) {
                ("status", Some("false"), ..) => {
                    format!(
                        "not running: {}",
                        get("reason").unwrap_or("").trim_matches('"')
                    )
                }
                ("status", ..) => "running".into(),
                ("up", _, Some("true"), _) => "started".into(),
                ("up", ..) => "running".into(),
                (_, _, _, Some("true")) => "stopped".into(),
                _ => "not running".into(),
            };
            let _ = writeln!(std::io::stdout(), "{line}");
            ExitCode::SUCCESS
        }
        Err((Kind::Timeout, m)) if s.budget.is_some() => {
            let _ = writeln!(std::io::stderr(), "adb2: {m}");
            ExitCode::from(crate::budget::EXIT_TIMEOUT)
        }
        Err((_, m)) => {
            let _ = writeln!(std::io::stderr(), "error: {m}");
            ExitCode::from(1)
        }
    })
}

type CtlResult = Result<Vec<(&'static str, String)>, (crate::json::Kind, String)>;

fn ctl_run(s: &Settings, sub: &str, serial: &str, background: bool) -> CtlResult {
    use crate::json::{self, Kind};
    use adb2_core::agent::resident::{ConnectError, StartOutcome, start_exclusive, stop};
    let state = crate::resident::state_dir().ok_or((
        Kind::Protocol,
        "no adb2 state directory (set ADB2_STATE_DIR)".to_string(),
    ))?;
    let dl = match s.budget {
        Some(b) => Deadline::at(b.end()),
        None => Deadline::after(Duration::from_secs(30)),
    };
    let server = Server::new(s.server);
    let sel = &s.selector;
    let agent_err = |e: AgentError| match e {
        AgentError::Timeout => (
            Kind::Timeout,
            s.budget.map_or_else(|| "timeout".into(), |b| b.message()),
        ),
        // a transport failure carries the server's reason: map it like `shell` does
        AgentError::Transport(ref t) => {
            let text = t.to_string();
            let bare = text
                .strip_prefix("adb: ")
                .or_else(|| text.strip_prefix("error: "))
                .unwrap_or(&text);
            match json::classify_fail(bare.as_bytes()) {
                Kind::Server => (Kind::Protocol, text),
                k => (k, text),
            }
        }
        e => (Kind::Protocol, e.to_string()),
    };
    let connect = || {
        AgentSession::connect_resident(&server, sel, serial, &state, &crate::resident::bin_stat, dl)
    };
    match sub {
        "status" => Ok(match connect() {
            Ok(sess) => vec![("running", "true".into()), ("abi", json::string(&sess.abi))],
            Err(ConnectError::Miss(m)) => {
                vec![
                    ("running", "false".into()),
                    ("reason", json::string(&m.to_string())),
                ]
            }
            Err(ConnectError::Fatal(e)) => return Err(agent_err(e)),
        }),
        "down" => stop(&server, sel, serial, &state, dl)
            .map(|was| vec![("stopped", was.to_string())])
            .map_err(agent_err),
        _ => {
            match connect() {
                Ok(_) => {
                    crate::screenshot::record_install(s.server, serial);
                    if background {
                        state.finish_start(serial, StartOutcome::Started);
                    }
                    return Ok(vec![
                        ("running", "true".into()),
                        ("started", "false".into()),
                    ]);
                }
                Err(ConnectError::Fatal(e)) => return Err(agent_err(e)),
                Err(ConnectError::Miss(_)) => {}
            }
            let ttl = std::env::var("ADB2_AGENT_TTL_SECS")
                .ok()
                .and_then(|t| t.parse().ok());
            match start_exclusive(
                &server,
                sel,
                serial,
                &state,
                &bin_for,
                &crate::resident::bin_stat,
                dl,
                ttl,
            ) {
                Ok((rec, started)) => {
                    state.finish_start(serial, StartOutcome::Started);
                    crate::screenshot::record_install(s.server, serial);
                    Ok(vec![
                        ("running", "true".into()),
                        ("started", started.to_string()),
                        ("boot_id", json::string(&rec.boot_id)),
                    ])
                }
                Err(e) => {
                    let unsupported = matches!(e, AgentError::Unsupported(_));
                    state.finish_start(
                        serial,
                        if unsupported {
                            StartOutcome::Unsupported
                        } else {
                            StartOutcome::Failed
                        },
                    );
                    Err(agent_err(e))
                }
            }
        }
    }
}

/// For the adb2-only one-shots that take a device and a few words (`ui`): the server address, the
/// device the global options chose, and the arguments after the word.
pub(crate) fn parse_for(
    sp: &crate::opts::Split,
    word: &str,
) -> Result<(SocketAddr, Selector, Vec<String>), Usage> {
    let owned = utf8_args(sp, word)?;
    let strs: Vec<&str> = owned.iter().map(String::as_str).collect();
    let p = parse(&strs, word)?;
    let server = p.g.server.map_err(|why| {
        Usage(format!(
            "{word}: this server option has no native route ({why})"
        ))
    })?;
    Ok((server, p.selector, p.positional))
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
