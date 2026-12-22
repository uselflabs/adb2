//! `adb2 serve --stdio` as a process, with no adb server behind it (a closed port): the framing,
//! error and liveness rules that do not need a device.

#[path = "support/envelope.rs"]
mod envelope;

#[path = "support/hermetic.rs"]
mod hermetic;
use hermetic::Hermetic;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

fn closed_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

struct Serve {
    child: Child,
    tx: ChildStdin,
    rx: BufReader<ChildStdout>,
}

impl Serve {
    fn start() -> Serve {
        Serve::start_on(closed_port(), &[])
    }

    fn start_on(port: u16, env: &[(&str, &std::ffi::OsStr)]) -> Serve {
        Serve::start_args(&["serve", "--stdio"], port, env)
    }

    /// `adb2 <args>` with `ANDROID_ADB_SERVER_PORT=<port>` (the tests then name another server
    /// with a global option or `ADB_SERVER_SOCKET`).
    fn start_args(args: &[&str], port: u16, env: &[(&str, &std::ffi::OsStr)]) -> Serve {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_adb2"));
        cmd.hermetic();
        cmd.env_remove("ANDROID_SERIAL");
        cmd.env_remove("ADB_SERVER_SOCKET");
        cmd.env_remove("ANDROID_ADB_SERVER_ADDRESS");
        for (k, v) in env {
            cmd.env(k, v);
        }
        let mut child = cmd
            .args(args)
            .env("ANDROID_ADB_SERVER_PORT", port.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let tx = child.stdin.take().unwrap();
        let rx = BufReader::new(child.stdout.take().unwrap());
        Serve { child, tx, rx }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.tx.write_all(bytes).unwrap();
        self.tx.flush().unwrap();
    }

    fn line(&mut self) -> serde_json::Value {
        let mut l = String::new();
        self.rx.read_line(&mut l).unwrap();
        serde_json::from_str(&l).unwrap_or_else(|e| panic!("bad reply {l:?}: {e}"))
    }
}

impl Drop for Serve {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_line_that_is_not_utf8_is_a_parse_error_and_the_session_continues() {
    let mut s = Serve::start();
    s.send(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n");
    assert_eq!(s.line()["result"], "pong");
    s.send(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"p\xff\xfe\"}\n");
    let e = s.line();
    assert_eq!(e["error"]["code"], -32700);
    assert!(e["id"].is_null());
    s.send(b"{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}\n");
    assert_eq!(s.line()["id"], 3, "the session must survive the bad line");
}

#[test]
fn devices_with_no_server_is_an_error_not_an_empty_list() {
    let mut s = Serve::start();
    s.send(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"devices\"}\n");
    let r = s.line();
    assert!(r.get("result").is_none(), "{r}");
    assert_eq!(r["error"]["code"], -32000);
    assert!(
        r["error"]["message"]
            .as_str()
            .unwrap()
            .contains("unreachable"),
        "{r}"
    );
}

#[test]
fn notifications_are_not_answered() {
    let mut s = Serve::start();
    s.send(b"{\"jsonrpc\":\"2.0\",\"method\":\"ping\"}\n{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}\n");
    assert_eq!(
        s.line()["id"],
        7,
        "first reply must be for the request, not the notification"
    );
}

#[test]
fn a_dead_server_means_timeout_or_error_within_the_deadline() {
    let mut s = Serve::start();
    s.send(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"shell\",\"params\":{\"command\":\"true\",\"timeout_ms\":500}}\n");
    let t = std::time::Instant::now();
    let r = s.line();
    assert!(r.get("error").is_some(), "{r}");
    assert!(t.elapsed() < std::time::Duration::from_secs(8));
}

// ---- fake adb servers ----------------------------------------------------------------------

use std::io::Read;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Accepts connections and never answers.
fn black_hole() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut keep = Vec::new();
        for c in l.incoming().flatten() {
            keep.push(c);
        }
    });
    port
}

fn rpc(id: u32, method: &str, params: serde_json::Value) -> Vec<u8> {
    let mut l = serde_json::json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
        .to_string()
        .into_bytes();
    l.push(b'\n');
    l
}

#[test]
fn every_route_honours_timeout_ms_against_a_server_that_never_answers() {
    let t0 = Instant::now();
    let mut s = Serve::start_on(black_hole(), &[]);
    s.send(&rpc(0, "ping", serde_json::json!({})));
    assert_eq!(s.line()["result"], "pong");
    assert!(
        t0.elapsed() < Duration::from_millis(3500),
        "startup (first device list) must be bounded by ~2 s, took {:?}",
        t0.elapsed()
    );
    let cases = [
        (
            "shell",
            serde_json::json!({"command":"true","timeout_ms":200}),
        ),
        (
            "agent.getprop",
            serde_json::json!({"name":"ro.x","timeout_ms":200}),
        ),
        (
            "agent.exec",
            serde_json::json!({"argv":["true"],"timeout_ms":200}),
        ),
        ("devices", serde_json::json!({"timeout_ms":200})),
    ];
    for (i, (m, p)) in cases.into_iter().enumerate() {
        let t = Instant::now();
        s.send(&rpc(i as u32 + 1, m, p));
        let r = s.line();
        let took = t.elapsed();
        assert_eq!(r["error"]["code"], -32001, "{m}: {r}");
        assert_eq!(r["error"]["data"]["exit_code"], 30, "{m}: {r}");
        assert!(
            took >= Duration::from_millis(150) && took < Duration::from_millis(400),
            "{m} took {took:?}"
        );
    }
}

/// A server speaking protocol version 40 (ours is 41).
fn stale_server() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut c in l.incoming().flatten() {
            let mut b = [0u8; 64];
            let _ = c.read(&mut b);
            let _ = c.write_all(b"OKAY00040028");
        }
    });
    port
}

#[test]
fn devices_against_a_stale_server_is_a_typed_error_naming_both_versions() {
    let mut s = Serve::start_on(stale_server(), &[]);
    s.send(&rpc(1, "devices", serde_json::json!({})));
    let r = s.line();
    assert_eq!(r["error"]["code"], -32002, "{r}");
    assert_eq!(
        r["error"]["message"],
        "adb server version 40 doesn't match this client (41)"
    );
}

/// A fake adb server plus a device whose agent is already deployed and then dies mid-EXEC.
struct Device {
    port: u16,
    log: Arc<Mutex<Vec<String>>>,
    dir: std::path::PathBuf,
}

fn read_request(s: &mut TcpStream) -> Option<String> {
    let mut len = [0u8; 4];
    s.read_exact(&mut len).ok()?;
    let n = usize::from_str_radix(std::str::from_utf8(&len).ok()?, 16).ok()?;
    let mut b = vec![0u8; n];
    s.read_exact(&mut b).ok()?;
    String::from_utf8(b).ok()
}

fn dying_agent_device(tag: &str, root: bool) -> Device {
    use adb2_proto::agent::{encode_hello, encode_magic};
    use sha2::{Digest, Sha256};
    let bin = b"pretend this is an ELF".to_vec();
    let dir = std::env::temp_dir().join(format!("adb2-serve-test-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("adb2-agent-aarch64-linux-android"), &bin).unwrap();
    let sha: [u8; 32] = Sha256::digest(&bin).into();
    let hex: String = sha.iter().map(|b| format!("{b:02x}")).collect();
    let path = adb2_core::agent::remote_path(&bin);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let log = Arc::new(Mutex::new(Vec::new()));
    let log2 = log.clone();
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let (log, path, hex) = (log2.clone(), path.clone(), hex.clone());
            std::thread::spawn(move || {
                let mut s = c;
                while let Some(req) = read_request(&mut s) {
                    log.lock().unwrap().push(req.clone());
                    if req == "host:version" {
                        let _ = s.write_all(b"OKAY00040029");
                        return;
                    } else if req == "host:track-devices" {
                        let _ = s.write_all(b"OKAY0010fake\tdevice\n\n");
                        let _ = s.write_all(b"");
                        let mut b = [0u8; 1];
                        let _ = s.read(&mut b); // hold open
                        return;
                    } else if req.starts_with("host:tport:") {
                        let _ = s.write_all(b"OKAY\x01\0\0\0\0\0\0\0");
                    } else if req == "exec:getprop ro.product.cpu.abi" {
                        let _ = s.write_all(b"OKAY");
                        let _ = s.write_all(b"arm64-v8a\n");
                        return;
                    } else if req.starts_with("exec:id -un; id -u;") {
                        let _ = s.write_all(b"OKAY");
                        let uid = if root { 0 } else { 2000 };
                        let _ = write!(s, "shell\n{uid}\ntools\n{hex}  {path}\n755 shell\n");
                        return;
                    } else if req.starts_with("exec:if [") && req.contains(&format!("exec {path};"))
                    {
                        let _ = s.write_all(b"OKAY");
                        if root {
                            let _ = s.write_all(b"ROOT\n");
                            return;
                        }
                        let mut w = Vec::new();
                        encode_magic(&mut w);
                        encode_hello("aarch64-linux-android", sha, &mut w).unwrap();
                        let _ = s.write_all(&w);
                        // read the first request, then die without answering
                        let mut b = [0u8; 4096];
                        let _ = s.read(&mut b);
                        return;
                    } else if req.starts_with("shell,v2") {
                        // stdout packet "Pixel\n", then the exit packet with code 0
                        let _ = s.write_all(b"OKAY\x01\x06\0\0\0Pixel\n\x03\x01\0\0\0\0");
                        return;
                    } else if req.ends_with("features") {
                        let _ = s.write_all(b"OKAY000cshell_v2,cmd");
                        return;
                    } else {
                        let _ = s.write_all(b"FAIL0004nope");
                        return;
                    }
                }
            });
        }
    });
    let _ = SocketAddr::from(([127, 0, 0, 1], port));
    Device { port, log, dir }
}

#[test]
fn an_agent_that_dies_mid_exec_is_an_error_and_the_command_is_never_rerun_through_shell() {
    let d = dying_agent_device("midexec", false);
    let mut s = Serve::start_on(d.port, &[("ADB2_AGENT_DIR", d.dir.as_os_str())]);
    s.send(&rpc(
        1,
        "agent.exec",
        serde_json::json!({"argv":["reboot"],"timeout_ms":5000}),
    ));
    let r = s.line();
    assert!(
        r.get("result").is_none(),
        "must not be answered via shell: {r}"
    );
    assert_eq!(r["error"]["code"], -32000, "{r}");
    let log = d.log.lock().unwrap().clone();
    assert!(
        !log.iter().any(|q| q.starts_with("shell")),
        "a command that may have run must not be sent again: {log:?}"
    );
    let _ = std::fs::remove_dir_all(&d.dir);
}

#[test]
fn on_a_root_adbd_the_agent_is_not_used_and_shell_v2_answers_with_the_reason() {
    let d = dying_agent_device("root", true);
    let mut s = Serve::start_on(d.port, &[("ADB2_AGENT_DIR", d.dir.as_os_str())]);
    for id in 1..=2 {
        s.send(&rpc(
            id,
            "agent.getprop",
            serde_json::json!({"name":"ro.build.id","timeout_ms":5000}),
        ));
        let r = s.line();
        assert_eq!(
            r["result"]["via"],
            "shell-v2",
            "{r} {:?}",
            d.log.lock().unwrap()
        );
        assert_eq!(r["result"]["value"], "Pixel", "{r}");
        assert!(
            r["result"]["fallback_reason"]
                .as_str()
                .unwrap()
                .contains("root"),
            "{r}"
        );
    }
    let log = d.log.lock().unwrap().clone();
    // once the device is known to be root, the agent is never tried again
    let starts = log.iter().filter(|q| q.starts_with("exec:if [")).count();
    assert!(starts <= 1, "agent started {starts} times: {log:?}");
    let _ = std::fs::remove_dir_all(&d.dir);
}

/// Documented install: a folder holding adb2 and the agents, and a symlink to adb2 on PATH.
/// On macOS `current_exe()` is the symlink path, so the agent must be looked up beside the target.
#[cfg(unix)]
fn agent_probed_via(exe: &std::path::Path, d: &Device) -> (bool, serde_json::Value) {
    let mut child = Command::new(exe)
        .hermetic()
        .args(["serve", "--stdio"])
        .env("ANDROID_ADB_SERVER_PORT", d.port.to_string())
        .env_remove("ADB_SERVER_SOCKET")
        .env_remove("ADB2_AGENT_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let tx = child.stdin.take().unwrap();
    let rx = BufReader::new(child.stdout.take().unwrap());
    let mut s = Serve { child, tx, rx };
    s.send(&rpc(
        1,
        "agent.getprop",
        serde_json::json!({"name":"ro.build.id","timeout_ms":5000}),
    ));
    let r = s.line();
    let probed = d
        .log
        .lock()
        .unwrap()
        .iter()
        .any(|q| q.starts_with("exec:id -un"));
    (probed, r)
}

#[cfg(unix)]
#[test]
fn agent_is_found_beside_the_real_binary_when_run_through_a_symlink() {
    let d = dying_agent_device("symlink", true);
    let real = d.dir.join("adb2");
    std::fs::copy(env!("CARGO_BIN_EXE_adb2"), &real).unwrap();
    let (direct, _) = agent_probed_via(&real, &d);
    assert!(direct, "control: found when run from its own folder");
    d.log.lock().unwrap().clear();
    let bin = d.dir.with_extension("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let link = bin.join("adb2");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let (via_link, r) = agent_probed_via(&link, &d);
    let _ = std::fs::remove_dir_all(&bin);
    assert!(via_link, "agent not found through the symlink: {r}");
    let _ = std::fs::remove_dir_all(&d.dir);
}

#[test]
fn a_missing_agent_file_says_which_file_and_where() {
    let d = dying_agent_device("missing", true);
    let empty = d.dir.with_extension("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let mut s = Serve::start_on(d.port, &[("ADB2_AGENT_DIR", empty.as_os_str())]);
    s.send(&rpc(
        1,
        "agent.getprop",
        serde_json::json!({"name":"ro.build.id","timeout_ms":5000}),
    ));
    let r = s.line();
    let why = r["result"]["fallback_reason"].as_str().unwrap_or_default();
    assert!(
        why.contains("adb2-agent-<triple>") && why.contains(empty.to_str().unwrap()),
        "{r}"
    );
    let _ = std::fs::remove_dir_all(&empty);
    let _ = std::fs::remove_dir_all(&d.dir);
}

// ---- #46: global options before an adb2-only subcommand -----------------------------------

/// `getprop` on a root fake device (the agent is skipped, shell v2 answers "Pixel"): proves which
/// server the session talked to, and what it asked for.
fn getprop_pixel(s: &mut Serve) {
    s.send(&rpc(
        1,
        "agent.getprop",
        serde_json::json!({"name":"ro.build.id","timeout_ms":5000}),
    ));
    let r = s.line();
    assert_eq!(r["result"]["value"], "Pixel", "{r}");
}

#[test]
fn global_server_options_before_serve_pick_the_server() {
    let d = dying_agent_device("globals", true);
    let p = d.port.to_string();
    let sock = format!("tcp:{}", d.port);
    let agent_dir = d.dir.clone();
    let env = [("ADB2_AGENT_DIR", agent_dir.as_os_str())];
    let closed = closed_port();
    type Env<'a> = Vec<(&'a str, &'a std::ffi::OsStr)>;
    let cases: Vec<(Vec<&str>, Env)> = vec![
        (vec!["-P", &p, "serve", "--stdio"], vec![]),
        (vec!["-P", &p, "--json", "serve", "--stdio"], vec![]),
        (
            vec!["-H", "127.0.0.1", "-P", &p, "serve", "--stdio"],
            vec![],
        ),
        (vec!["-L", &sock, "serve", "--stdio"], vec![]),
        (
            vec!["serve", "--stdio"],
            vec![("ADB_SERVER_SOCKET", std::ffi::OsStr::new(&sock))],
        ),
    ];
    for (args, extra) in cases {
        let mut e: Vec<(&str, &std::ffi::OsStr)> = env.to_vec();
        e.extend(extra);
        let mut s = Serve::start_args(&args, closed, &e);
        getprop_pixel(&mut s);
    }
    let _ = std::fs::remove_dir_all(&d.dir);
}

#[test]
fn device_selectors_before_serve_become_the_default_device() {
    let cases: [(&[&str], &str); 3] = [
        (
            &["-s", "SER1", "serve", "--stdio"],
            "host:tport:serial:SER1",
        ),
        (&["-d", "serve", "--stdio"], "host:tport:usb"),
        (&["-t", "7", "serve", "--stdio"], "host:transport-id:7"),
    ];
    for (i, (args, want)) in cases.into_iter().enumerate() {
        let d = dying_agent_device(&format!("sel{i}"), true);
        let mut s = Serve::start_args(args, d.port, &[("ADB2_AGENT_DIR", d.dir.as_os_str())]);
        s.send(&rpc(
            1,
            "shell",
            serde_json::json!({"command":"true","timeout_ms":5000}),
        ));
        let _ = s.line();
        let log = d.log.lock().unwrap().clone();
        assert!(
            log.iter().any(|q| q.starts_with(want)),
            "{args:?}: wanted a request starting {want}, got {log:?}"
        );
        let _ = std::fs::remove_dir_all(&d.dir);
    }
}

#[test]
fn global_timeout_is_the_default_per_request_deadline_of_a_session() {
    let mut s = Serve::start_args(&["--timeout", "300", "serve", "--stdio"], black_hole(), &[]);
    let t = Instant::now();
    s.send(&rpc(1, "shell", serde_json::json!({"command":"true"})));
    let r = s.line();
    assert_eq!(r["error"]["code"], -32001, "{r}");
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
}

fn adb2(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(args)
        .env("ADB2_STOCK_ADB", "/nonexistent-stock-adb")
        .env_remove("ADB2_JSON")
        // the ambient server variables (the project sets a placeholder port) are not this test's;
        // port 1 never reaches the shared 5037 if a usage check regresses
        .env("ANDROID_ADB_SERVER_PORT", "1")
        .env_remove("ADB_SERVER_SOCKET")
        .env_remove("ANDROID_ADB_SERVER_ADDRESS")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn serve_without_stdio_is_an_adb2_usage_error_never_stock() {
    let o = adb2(&["-s", "X", "serve"]);
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    let e = String::from_utf8_lossy(&o.stderr);
    assert!(e.contains("serve") && e.contains("--stdio"), "{e}");
    assert!(!e.contains("nonexistent"), "reached stock: {e}");
}

// ---- review of #85 ---------------------------------------------------------------------------

/// The `shell` request the fake device saw, to learn which device the session picked.
fn selection_of(args: &[&str], tag: &str) -> Vec<String> {
    let d = dying_agent_device(tag, true);
    let mut s = Serve::start_args(args, d.port, &[("ADB2_AGENT_DIR", d.dir.as_os_str())]);
    s.send(&rpc(
        1,
        "shell",
        serde_json::json!({"command":"true","timeout_ms":5000}),
    ));
    let _ = s.line();
    let log = d.log.lock().unwrap().clone();
    let _ = std::fs::remove_dir_all(&d.dir);
    log
}

#[test]
fn serve_options_after_stdio_still_select_the_device_in_either_order() {
    for (i, args) in [
        &["serve", "--stdio", "-s", "SER1"][..],
        &["-s", "SER1", "serve", "--stdio"],
        &["-s", "SER1", "serve", "--stdio", "-s", "SER1"],
        &["serve", "-s", "SER1", "--stdio"],
    ]
    .into_iter()
    .enumerate()
    {
        let log = selection_of(args, &format!("trail{i}"));
        assert!(
            log.iter().any(|q| q.starts_with("host:tport:serial:SER1")),
            "{args:?}: {log:?}"
        );
    }
    for (i, (args, want)) in [
        (&["serve", "--stdio", "-d"][..], "host:tport:usb"),
        (&["serve", "--stdio", "-t", "7"][..], "host:transport-id:7"),
        (&["-t3", "serve", "--stdio"][..], "host:transport-id:3"),
        (
            &["-s5555", "serve", "--stdio"][..],
            "host:tport:serial:5555",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let log = selection_of(args, &format!("trailb{i}"));
        assert!(log.iter().any(|q| q.starts_with(want)), "{args:?}: {log:?}");
    }
}

#[test]
fn conflicting_or_unknown_serve_arguments_are_usage_errors() {
    for args in [
        &["-s", "A", "serve", "--stdio", "-s", "B"][..],
        &["-d", "serve", "--stdio", "-e"],
        &["serve", "--stdio", "extra"],
        &["serve", "--stdio", "--stdio"],
        &["serve", "--stdio", "-s"],
    ] {
        let o = adb2(args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {o:?}");
    }
}

#[test]
fn a_prefix_the_global_walkers_disagree_on_is_a_usage_error_not_a_session_on_defaults() {
    for args in [
        &["nodaemon", "serve", "--stdio"][..],
        &["server", "serve", "--stdio"],
        &["--one-device", "x", "serve", "--stdio"],
        &["--reply-fd", "3", "agent", "getprop", "a"],
    ] {
        let o = adb2(args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {o:?}");
    }
}

fn adb2_env(args: &[&str], port: u16, env: &[(&str, &str)]) -> (std::process::Output, Duration) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
    c.hermetic();
    c.args(args)
        .env("ADB2_STOCK_ADB", "/nonexistent-stock-adb")
        .env("ANDROID_ADB_SERVER_PORT", port.to_string())
        .env_remove("ADB2_JSON")
        .env_remove("ADB2_TIMEOUT_MS")
        .env_remove("ADB_SERVER_SOCKET")
        .env_remove("ANDROID_ADB_SERVER_ADDRESS")
        .env_remove("ANDROID_SERIAL")
        .stdin(Stdio::null());
    for (k, v) in env {
        c.env(k, v);
    }
    let t = Instant::now();
    let o = c.output().unwrap();
    (o, t.elapsed())
}

#[test]
fn json_agent_getprop_is_a_full_envelope() {
    let d = dying_agent_device("envelope", true);
    let env = [("ADB2_AGENT_DIR", d.dir.to_str().unwrap())];
    let (o, _) = adb2_env(
        &[
            "--json", "--via", "agent", "-s", "SER1", "agent", "getprop", "ro.a", "ro.b",
        ],
        d.port,
        &env,
    );
    envelope::assert_no_duplicate_keys(&o.stdout, "agent/native success envelope");
    let j: serde_json::Value =
        serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {o:?}"));
    assert_eq!(j["schema"], 1, "{j}");
    assert_eq!(j["op"], "agent getprop");
    assert_eq!(j["ok"], true);
    assert_eq!(j["status"], 0);
    assert_eq!(j["serial"], "SER1");
    assert_eq!(
        j["values"],
        serde_json::json!({"ro.a":"Pixel","ro.b":"Pixel"}),
        "{j}"
    );
    assert!(j["via"].is_string());
    assert!(
        j["fallback_reason"].as_str().unwrap().contains("agent"),
        "root adbd: {j}"
    );
    assert!(j["duration_ms"].is_number());
    let _ = std::fs::remove_dir_all(&d.dir);
    // an unreachable server is a typed error, never exit 1 text
    let (o, _) = adb2_env(
        &["--json", "--via", "agent", "agent", "getprop", "ro.a"],
        closed_port(),
        &[],
    );
    let j: serde_json::Value =
        serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {o:?}"));
    assert_eq!(j["ok"], false);
    assert_eq!(j["op"], "agent getprop");
    assert!(matches!(j["status"].as_u64(), Some(10..=14 | 30)), "{j}");
    assert_eq!(o.status.code().map(i64::from), j["status"].as_i64());
}

#[test]
fn timeout_bounds_agent_getprop_including_its_setup() {
    let port = black_hole();
    let (o, took) = adb2_env(
        &[
            "--timeout",
            "400",
            "--via",
            "agent",
            "agent",
            "getprop",
            "ro.a",
        ],
        port,
        &[],
    );
    assert_eq!(o.status.code(), Some(124), "{o:?}");
    assert!(String::from_utf8_lossy(&o.stderr).contains("timed out after 400 ms"));
    assert!(took < Duration::from_millis(1500), "{took:?}");
    let (o, took) = adb2_env(
        &[
            "--json",
            "--timeout",
            "400",
            "--via",
            "agent",
            "agent",
            "getprop",
            "ro.a",
        ],
        port,
        &[],
    );
    let j: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(
        (j["status"].as_u64(), j["error"]["kind"].as_str()),
        (Some(30), Some("timeout")),
        "{j}"
    );
    assert!(took < Duration::from_millis(1500), "{took:?}");
}

#[test]
fn adb2_timeout_ms_does_not_set_a_sessions_default_deadline() {
    let mut s = Serve::start_on(
        black_hole(),
        &[("ADB2_TIMEOUT_MS", std::ffi::OsStr::new("300"))],
    );
    s.send(&rpc(1, "shell", serde_json::json!({"command":"true"})));
    let (tx, rx) = std::sync::mpsc::channel();
    let mut rx_line = std::mem::replace(
        &mut s.rx,
        BufReader::new(
            Command::new("true")
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
                .stdout
                .take()
                .unwrap(),
        ),
    );
    std::thread::spawn(move || {
        let mut l = String::new();
        let _ = rx_line.read_line(&mut l);
        let _ = tx.send(l);
    });
    assert!(
        rx.recv_timeout(Duration::from_millis(4000)).is_err(),
        "the env variable must not cut a session's requests at 300 ms"
    );
}

/// Answers the version check and the device list at once and then never says another word, so
/// only the request itself can time out.
fn half_hole() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            std::thread::spawn(move || {
                let mut s = c;
                if let Some(req) = read_request(&mut s) {
                    if req == "host:version" {
                        let _ = s.write_all(b"OKAY00040029");
                        return;
                    } else if req == "host:track-devices" {
                        let _ = s.write_all(b"OKAY000cfake\tdevice\n");
                    } else {
                        let _ = s.write_all(b"OKAY");
                    }
                    let mut b = [0u8; 1];
                    let _ = s.read(&mut b);
                }
            });
        }
    });
    port
}

#[test]
fn agent_getprop_never_overruns_its_budget() {
    // the first device list takes the whole 2 s cap on this server, the request would take
    // another budget: together they must still end at the budget
    let port = black_hole();
    let (o, took) = adb2_env(
        &[
            "--timeout",
            "1000",
            "--via",
            "agent",
            "agent",
            "getprop",
            "ro.a",
        ],
        port,
        &[],
    );
    assert_eq!(o.status.code(), Some(124), "{o:?}");
    assert!(took < Duration::from_millis(1400), "{took:?}");
    let (o, took) = adb2_env(
        &[
            "--json",
            "--timeout",
            "1000",
            "--via",
            "agent",
            "agent",
            "getprop",
            "ro.a",
        ],
        port,
        &[],
    );
    let j: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(j["status"], 30, "{j}");
    assert!(took < Duration::from_millis(1400), "{took:?}");
}

#[test]
fn a_flag_deadline_cuts_a_session_request_but_the_env_variable_does_not() {
    let mut s = Serve::start_args(&["--timeout", "300", "serve", "--stdio"], half_hole(), &[]);
    s.send(&rpc(1, "shell", serde_json::json!({"command":"true"})));
    let t = Instant::now();
    let r = s.line();
    assert_eq!(r["error"]["code"], -32001, "{r}");
    assert!(
        t.elapsed() < Duration::from_millis(1500),
        "{:?}",
        t.elapsed()
    );
    let mut s = Serve::start_on(
        half_hole(),
        &[("ADB2_TIMEOUT_MS", std::ffi::OsStr::new("300"))],
    );
    s.send(&rpc(1, "shell", serde_json::json!({"command":"true"})));
    let (tx, rx) = std::sync::mpsc::channel();
    // the thread owns the session (its Drop kills the child when the test ends)
    std::thread::spawn(move || {
        let mut s = s;
        let mut l = String::new();
        let _ = s.rx.read_line(&mut l);
        let _ = tx.send(l);
    });
    assert!(
        rx.recv_timeout(Duration::from_millis(1500)).is_err(),
        "env cut a session request"
    );
}

#[test]
fn a_bad_adb2_timeout_ms_does_not_stop_serve() {
    let mut s = Serve::start_on(
        closed_port(),
        &[("ADB2_TIMEOUT_MS", std::ffi::OsStr::new("abc"))],
    );
    s.send(&rpc(1, "ping", serde_json::json!({})));
    assert_eq!(s.line()["result"], "pong");
}

/// #173: without `command` the index, with it the full rows, as `help <command> --json` gives them.
#[test]
fn rpc_discover_takes_an_optional_command() {
    let mut s = Serve::start();
    let names = |d: &serde_json::Value| -> Vec<String> {
        d["result"]["commands"]
            .as_array()
            .unwrap_or_else(|| panic!("{d}"))
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_owned())
            .collect()
    };
    s.send(&rpc(
        1,
        "rpc.discover",
        serde_json::json!({"command": "ui"}),
    ));
    let d = s.line();
    assert_eq!(names(&d), ["ui dump", "ui find", "ui release"]);
    assert_eq!(d["result"]["help_schema"], 2);
    assert!(d["result"]["commands"][0]["stock"].is_string());
    for (command, want) in [
        ("ui find", "ui find"),
        ("install", "*"),
        ("wait boot", "wait"),
    ] {
        s.send(&rpc(
            2,
            "rpc.discover",
            serde_json::json!({"command": command}),
        ));
        assert_eq!(names(&s.line()), [want], "{command}");
    }
    // empty is no command: the index
    s.send(&rpc(3, "rpc.discover", serde_json::json!({"command": ""})));
    let d = s.line();
    assert!(d["result"]["detail"].is_string(), "{d}");
    for wrong in [
        serde_json::json!(7),
        serde_json::json!(null),
        serde_json::json!(["ui"]),
    ] {
        s.send(&rpc(
            4,
            "rpc.discover",
            serde_json::json!({"command": wrong}),
        ));
        assert_eq!(s.line()["error"]["code"], -32602, "{wrong}");
    }
}

/// #34: `info` and `settings.get|put` are session methods: listed by `rpc.discover`, validated
/// before any device call, and a down server is a device error (nothing is retried elsewhere).
#[test]
fn the_helper_methods_are_discoverable_validated_and_fail_cleanly_without_a_server() {
    let mut s = Serve::start();
    s.send(&rpc(1, "rpc.discover", serde_json::json!({})));
    let d = s.line();
    let names: Vec<&str> = d["result"]["commands"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["name"].as_str())
        .collect();
    for n in ["info", "settings get", "settings put"] {
        assert!(names.contains(&n), "{n} not in {names:?}");
    }
    s.send(&rpc(
        2,
        "settings.get",
        serde_json::json!({"ns": "bogus", "keys": ["k"]}),
    ));
    assert_eq!(s.line()["error"]["code"], -32602);
    s.send(&rpc(
        3,
        "settings.put",
        serde_json::json!({"ns": "global", "values": {"k": "v"}}),
    ));
    assert_eq!(s.line()["error"]["code"], -32000);
    s.send(&rpc(4, "info", serde_json::json!({})));
    assert_eq!(s.line()["error"]["code"], -32000);
}
