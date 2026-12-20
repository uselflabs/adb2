//! `adb2 serve --stdio` (JSON-RPC over stdin/stdout, one warm process) and `adb2 agent getprop`.
//!
//! Warm state: a `host:track-devices` cache (so `devices` never touches a socket) and one open
//! adb2-agent session per device. The agent binary comes from `$ADB2_AGENT_DIR` (default: the
//! directory of this executable), file `adb2-agent-<rust-triple>`.

use crate::rpc::{self, ExecResult, OpErr, Ops};
use adb2_core::agent::{AgentError, AgentSession};
use adb2_core::transport::Server;
use adb2_proto::smart::Selector;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::{BufRead, Write};
use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const AGENT_TIMEOUT: Duration = Duration::from_secs(10);
const SHELL_TIMEOUT: Duration = Duration::from_secs(30);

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

struct Live {
    server: Server,
    default_serial: Option<String>,
    sessions: HashMap<String, AgentSession>,
    broken: HashSet<String>,
    devices: Arc<Mutex<Arc<str>>>,
}

fn bin_for(triple: &str) -> Option<Vec<u8>> {
    let dir = std::env::var_os("ADB2_AGENT_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_exe().ok()?.parent().map(Into::into))?;
    std::fs::read(dir.join(format!("adb2-agent-{triple}"))).ok()
}

impl Live {
    fn new(s: &Settings) -> Live {
        let server = Server::new(s.server);
        let devices = Arc::new(Mutex::new(Arc::<str>::from("[]")));
        // First list synchronously, so the very first `devices` is already right; then a thread
        // keeps it current. A dead server leaves "[]" and the thread retries.
        let first = server.track_devices().ok().and_then(|mut t| {
            let l = t.next_list().ok()?;
            Some((t, l))
        });
        let mut tracker = None;
        if let Some((t, l)) = first {
            *devices.lock().unwrap() = devices_to_json(&l);
            tracker = Some(t);
        }
        let (cache, srv) = (devices.clone(), server.clone());
        std::thread::spawn(move || {
            loop {
                let mut t = match tracker.take() {
                    Some(t) => t,
                    None => match srv.track_devices() {
                        Ok(t) => t,
                        Err(_) => {
                            std::thread::sleep(Duration::from_secs(1));
                            continue;
                        }
                    },
                };
                while let Ok(l) = t.next_list() {
                    *cache.lock().unwrap() = devices_to_json(&l);
                }
            }
        });
        Live {
            server,
            default_serial: s.serial.clone(),
            sessions: HashMap::new(),
            broken: HashSet::new(),
            devices,
        }
    }

    fn selector(&self, serial: Option<&str>) -> (String, Selector) {
        match serial.or(self.default_serial.as_deref()) {
            Some(s) => (s.to_string(), Selector::Serial(s.to_string())),
            None => (String::new(), Selector::Any),
        }
    }

    fn session(&mut self, serial: Option<&str>) -> Result<&mut AgentSession, String> {
        let (key, sel) = self.selector(serial);
        if self.broken.contains(&key) {
            return Err("agent unavailable for this device (earlier failure)".into());
        }
        if !self.sessions.contains_key(&key) {
            match AgentSession::open(&self.server, &sel, &bin_for, AGENT_TIMEOUT) {
                Ok(s) => {
                    self.sessions.insert(key.clone(), s);
                }
                Err(e) => {
                    self.broken.insert(key);
                    return Err(e.to_string());
                }
            }
        }
        Ok(self.sessions.get_mut(&key).expect("inserted above"))
    }

    fn drop_session(&mut self, serial: Option<&str>) {
        let (key, _) = self.selector(serial);
        self.sessions.remove(&key);
        self.broken.insert(key);
    }
}

fn not_run(msg: String) -> OpErr {
    OpErr {
        msg,
        may_have_run: false,
    }
}

impl Ops for Live {
    fn devices_json(&mut self) -> Arc<str> {
        self.devices.lock().unwrap().clone()
    }

    fn agent_getprop(&mut self, serial: Option<&str>, name: &str) -> Result<Vec<u8>, OpErr> {
        let s = self.session(serial).map_err(not_run)?;
        match s.getprop(name) {
            Ok(v) => Ok(v),
            Err(e) => {
                // getprop is a pure read: safe to hand to shell v2.
                let msg = e.to_string();
                if !matches!(e, AgentError::Remote(_)) {
                    self.drop_session(serial);
                }
                Err(not_run(msg))
            }
        }
    }

    fn agent_exec(&mut self, serial: Option<&str>, argv: &[String]) -> Result<ExecResult, OpErr> {
        let s = self.session(serial).map_err(not_run)?;
        let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
        match s.exec(&argv) {
            Ok(o) => Ok(ExecResult {
                code: o.code,
                stdout: o.stdout,
                stderr: o.stderr,
            }),
            // The agent could not start the program: nothing ran.
            Err(AgentError::Remote(msg)) => Err(not_run(msg)),
            Err(e) => {
                self.drop_session(serial);
                Err(OpErr {
                    msg: e.to_string(),
                    may_have_run: true,
                })
            }
        }
    }

    fn shell_v2(&mut self, serial: Option<&str>, command: &str) -> Result<ExecResult, OpErr> {
        let (_, sel) = self.selector(serial);
        let session = self
            .server
            .open_shell(&sel, None, command)
            .map_err(|e| OpErr {
                msg: e.to_string(),
                may_have_run: e.command_may_have_started(),
            })?;
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = session
            .with_read_timeout(SHELL_TIMEOUT)
            .run(std::io::empty(), &mut out, &mut err, false)
            .map_err(|e| OpErr {
                msg: e.to_string(),
                may_have_run: true,
            })?;
        Ok(ExecResult {
            code,
            stdout: out,
            stderr: err,
        })
    }
}

fn serve_stdio(s: &Settings) -> ExitCode {
    let mut live = Live::new(s);
    let mut out = std::io::stdout().lock();
    let mut input = std::io::stdin().lock();
    let mut line = String::new();
    loop {
        line.clear();
        match input.read_line(&mut line) {
            Ok(0) | Err(_) => return ExitCode::SUCCESS,
            Ok(_) => {}
        }
        if line.trim().is_empty() {
            continue;
        }
        let mut resp = rpc::handle_line(&line, &mut live);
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
    let resp: serde_json::Value =
        serde_json::from_str(&rpc::handle_line(&req.to_string(), &mut live)).unwrap_or_default();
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
