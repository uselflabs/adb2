//! `adb2 agent up|down|status` and the one-shot hit path, as processes. A fake adb server stands
//! in for adbd's `localabstract:` service and relays to the real resident listener
//! (`adb2_agent::listen::run`) on a filesystem socket.
#![cfg(unix)]

#[path = "support/hermetic.rs"]
mod hermetic;
use adb2_agent::{Backend, ExecFail, Sink};
use adb2_proto::auth::ServerHello;
use hermetic::Hermetic;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::time::Duration;

struct Be;
impl Backend for Be {
    fn abi(&self) -> &str {
        "x"
    }
    fn sha256(&self) -> Result<[u8; 32], String> {
        Ok([1; 32])
    }
    fn getprop(&mut self, n: &str) -> Result<Vec<u8>, String> {
        Ok(format!("v-{n}").into_bytes())
    }
    fn exec(&mut self, _: &[Vec<u8>], _: &mut Sink<'_>) -> Result<i32, ExecFail> {
        Err(ExecFail::Spawn("no".into()))
    }
    fn stat(&mut self, _: &str) -> Result<(u32, u64, i64), String> {
        Err("no".into())
    }
    fn read_file(&mut self, _: &str) -> Result<Vec<u8>, String> {
        Err("no".into())
    }
}

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("adb2-cli-res-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn closed_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn adb2(args: &[&str], port: u16, state: &Path, agents: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(args)
        .env_remove("ADB_SERVER_SOCKET")
        .env_remove("ANDROID_SERIAL")
        .env_remove("ADB2_JSON")
        .env_remove("ADB2_RESIDENT")
        .env("ANDROID_ADB_SERVER_PORT", port.to_string())
        .env("ADB2_STATE_DIR", state)
        .env("ADB2_AGENT_DIR", agents)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn json(o: &Output) -> Value {
    serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&o.stdout)))
}

#[test]
fn status_without_a_record_says_not_running_with_a_reason_and_touches_no_device() {
    let (st, ag) = (tmp("s1"), tmp("a1"));
    let o = adb2(
        &["--json", "-s", "X", "agent", "status"],
        closed_port(),
        &st,
        &ag,
    );
    let j = json(&o);
    assert_eq!(o.status.code(), Some(0), "{j}");
    assert_eq!(
        (j["op"].as_str(), j["ok"].as_bool()),
        (Some("agent status"), Some(true))
    );
    assert_eq!(j["running"], false, "{j}");
    assert!(
        j["reason"]
            .as_str()
            .unwrap()
            .contains("no resident agent recorded"),
        "{j}"
    );
}

#[test]
fn up_needs_a_serial_and_down_without_a_record_is_a_no_op() {
    let (st, ag) = (tmp("s2"), tmp("a2"));
    let o = adb2(&["--json", "agent", "up"], closed_port(), &st, &ag);
    assert_eq!(
        o.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let o = adb2(
        &["--json", "-s", "X", "agent", "down"],
        closed_port(),
        &st,
        &ag,
    );
    let j = json(&o);
    assert_eq!(
        (o.status.code(), j["stopped"].as_bool()),
        (Some(0), Some(false)),
        "{j}"
    );
}

#[test]
fn the_route_table_lists_the_agent_subcommands() {
    let (st, ag) = (tmp("s3"), tmp("a3"));
    let o = adb2(&["help", "--json"], closed_port(), &st, &ag);
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    for name in ["agent up", "agent down", "agent status"] {
        assert!(text.contains(&format!("\"{name}\"")), "{name} missing");
    }
}

/// adbd for the tests: version, tport, and `localabstract:<name>` relayed to `socks[name]`.
fn fake_adbd(socks: Vec<(String, PathBuf)>) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let socks = Arc::new(socks);
    std::thread::spawn(move || {
        for c in l.incoming() {
            let (mut s, socks) = (c.unwrap(), socks.clone());
            std::thread::spawn(move || {
                loop {
                    let mut len = [0u8; 4];
                    if s.read_exact(&mut len).is_err() {
                        return;
                    }
                    let n = usize::from_str_radix(std::str::from_utf8(&len).unwrap(), 16).unwrap();
                    let mut b = vec![0u8; n];
                    s.read_exact(&mut b).unwrap();
                    let req = String::from_utf8(b).unwrap();
                    if req == "host:version" {
                        s.write_all(b"OKAY00040029").unwrap();
                        return;
                    } else if req.starts_with("host:tport:") {
                        s.write_all(b"OKAY\x01\0\0\0\0\0\0\0").unwrap();
                    } else if let Some(name) = req.strip_prefix("localabstract:") {
                        relay(
                            &mut s,
                            socks.iter().find(|(n, _)| n == name).map(|(_, p)| p),
                        );
                        return;
                    } else {
                        s.write_all(b"FAIL0006closed").unwrap();
                        return;
                    }
                }
            });
        }
    });
    port
}

fn relay(s: &mut TcpStream, path: Option<&PathBuf>) {
    let Some(Ok(u)) = path.map(UnixStream::connect) else {
        s.write_all(b"FAIL0006closed").unwrap();
        return;
    };
    s.write_all(b"OKAY").unwrap();
    let (mut u2, mut s2) = (u.try_clone().unwrap(), s.try_clone().unwrap());
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut u2, &mut s2);
        let _ = s2.shutdown(std::net::Shutdown::Both);
    });
    let mut u = u;
    let _ = std::io::copy(s, &mut u);
}

#[test]
fn a_one_shot_with_a_recorded_daemon_is_answered_by_it() {
    let (st, ag, sd) = (tmp("s4"), tmp("a4"), tmp("d4"));
    let secret = [0x42u8; 32];
    let triple = "aarch64-linux-android";
    let bin = ag.join(format!("adb2-agent-{triple}"));
    std::fs::write(&bin, b"pretend ELF").unwrap();
    let m = std::fs::metadata(&bin).unwrap();
    let mtime = m
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::fs::write(st.join("secret"), secret).unwrap();
    std::fs::set_permissions(
        st.join("secret"),
        std::os::unix::fs::PermissionsExt::from_mode(0o600),
    )
    .unwrap();
    let name = "adb2-aaaaaaaaaaaa-0011223344556677";
    let sha_hex = "aa".repeat(32);
    let key = {
        use sha2::{Digest, Sha256};
        let h = Sha256::digest(b"X");
        h[..8]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    std::fs::write(
        st.join(format!("dev-{key}.rec")),
        format!(
            "serial=X\nname={name}\nboot_id=b1\nsha256={sha_hex}\ntriple={triple}\nbin_size={}\nbin_mtime_ns={mtime}\ndev_path=/data/local/tmp/x\ndev_stat=1 2 3\n",
            m.len()
        ),
    )
    .unwrap();
    let sock = sd.join("s");
    let l = UnixListener::bind(&sock).unwrap();
    let cfg = adb2_agent::listen::Config {
        secret,
        ttl: Duration::from_secs(30),
        handshake_timeout: Duration::from_secs(1),
        // SAFETY: geteuid has no preconditions.
        allowed_uids: vec![unsafe { libc::geteuid() }],
        hello: ServerHello {
            version: adb2_proto::agent::PROTOCOL_VERSION,
            sha256: [0xaa; 32],
            boot_id: "b1".into(),
            abi: "aarch64".into(),
        },
    };
    std::thread::spawn(move || adb2_agent::listen::run(l, cfg, || Box::new(Be)));
    let port = fake_adbd(vec![(name.into(), sock)]);
    let o = adb2(
        &[
            "--json", "--via", "agent", "-s", "X", "agent", "getprop", "ro.a", "ro.b",
        ],
        port,
        &st,
        &ag,
    );
    let j = json(&o);
    assert_eq!(o.status.code(), Some(0), "{j}");
    assert_eq!(j["via"], "agent", "{j}");
    assert_eq!(j["values"]["ro.a"], "v-ro.a");
    assert_eq!(j["values"]["ro.b"], "v-ro.b");
    assert!(j.get("fallback_reason").is_none(), "{j}");
}

#[test]
fn up_honours_the_callers_timeout_budget_against_a_silent_server() {
    let (st, ag) = (tmp("rv2s"), tmp("rv2a"));
    // a fake server that never answers: whatever `agent up` does, it must give up by its budget
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _keep: Vec<_> = l.incoming().take(50).collect();
        std::thread::sleep(Duration::from_secs(60));
    });
    let t = std::time::Instant::now();
    let o = Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(["--json", "-s", "X", "agent", "up", "--background"])
        .env("ANDROID_ADB_SERVER_PORT", port.to_string())
        .env("ADB2_STATE_DIR", &st)
        .env("ADB2_AGENT_DIR", &ag)
        .env("ADB2_TIMEOUT_MS", "300")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    eprintln!(
        "{:?} exit {:?} {}",
        t.elapsed(),
        o.status.code(),
        String::from_utf8_lossy(&o.stdout)
    );
}

#[test]
fn up_on_an_unknown_device_is_device_not_found_not_a_protocol_error() {
    let (st, ag) = (tmp("nf-s"), tmp("nf-a"));
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { break };
            std::thread::spawn(move || {
                let mut b = [0u8; 4096];
                while let Ok(n) = s.read(&mut b) {
                    if n == 0 {
                        break;
                    }
                    if b[..n].ends_with(b"host:version") {
                        let _ = s.write_all(b"OKAY00040029");
                        continue;
                    }
                    let m = b"device 'nope' not found";
                    let _ = s.write_all(format!("FAIL{:04x}", m.len()).as_bytes());
                    let _ = s.write_all(m);
                }
            });
        }
    });
    let o = adb2(&["--json", "-s", "nope", "agent", "up"], port, &st, &ag);
    let j = json(&o);
    assert_eq!(o.status.code(), Some(10), "{j}");
    assert_eq!(j["error"]["kind"], "device_not_found", "{j}");
}

// ---- `agent getprop` by default: a resident hit, else stock (ADR-0004 §1, §2) --------------------

/// A host with a recorded daemon for serial `X` (record + secret + agent file), the listener of
/// the daemon, and a fake adbd that relays `localabstract:<name>` to it. `live`: whether a daemon
/// listens (false: the record is stale and adbd answers `closed`).
struct Hit {
    st: PathBuf,
    ag: PathBuf,
    port: u16,
}

fn recorded_daemon(tag: &str, live: bool) -> Hit {
    let (st, ag, sd) = (
        tmp(&format!("{tag}s")),
        tmp(&format!("{tag}a")),
        tmp(&format!("{tag}d")),
    );
    let secret = [0x42u8; 32];
    let triple = "aarch64-linux-android";
    let bin = ag.join(format!("adb2-agent-{triple}"));
    std::fs::write(&bin, b"pretend ELF").unwrap();
    let m = std::fs::metadata(&bin).unwrap();
    let mtime = m
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::fs::write(st.join("secret"), secret).unwrap();
    std::fs::set_permissions(
        st.join("secret"),
        std::os::unix::fs::PermissionsExt::from_mode(0o600),
    )
    .unwrap();
    let name = "adb2-aaaaaaaaaaaa-0011223344556677";
    let key = {
        use sha2::{Digest, Sha256};
        Sha256::digest(b"X")[..8]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    std::fs::write(
        st.join(format!("dev-{key}.rec")),
        format!(
            "serial=X\nname={name}\nboot_id=b1\nsha256={}\ntriple={triple}\nbin_size={}\nbin_mtime_ns={mtime}\ndev_path=/x\ndev_stat=1 2 3\n",
            "aa".repeat(32),
            m.len()
        ),
    )
    .unwrap();
    let mut socks = vec![];
    if live {
        let sock = sd.join("s");
        let l = UnixListener::bind(&sock).unwrap();
        let cfg = adb2_agent::listen::Config {
            secret,
            ttl: Duration::from_secs(30),
            handshake_timeout: Duration::from_secs(1),
            // SAFETY: geteuid has no preconditions.
            allowed_uids: vec![unsafe { libc::geteuid() }],
            hello: ServerHello {
                version: adb2_proto::agent::PROTOCOL_VERSION,
                sha256: [0xaa; 32],
                boot_id: "b1".into(),
                abi: "aarch64".into(),
            },
        };
        std::thread::spawn(move || adb2_agent::listen::run(l, cfg, || Box::new(Be)));
        socks.push((name.to_string(), sock));
    }
    Hit {
        st,
        ag,
        port: fake_adbd(socks),
    }
}

/// A stand-in `adb` that answers like `adb shell 'getprop N'` with `stock-<N>` and says so.
fn stock_stub(tag: &str) -> PathBuf {
    let d = tmp(&format!("{tag}b"));
    let p = d.join("adb");
    std::fs::write(
        &p,
        "#!/bin/sh\ngetprop() { echo \"stock-$1\"; }\nfor a in \"$@\"; do last=\"$a\"; done\neval \"$last\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    d
}

fn adb2_stock(args: &[&str], h: &Hit, stock: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(args)
        .env_remove("ADB_SERVER_SOCKET")
        .env_remove("ANDROID_SERIAL")
        .env_remove("ADB2_JSON")
        .env_remove("ADB2_RESIDENT")
        .env_remove("ADB2_STOCK_ADB")
        .env("HOME", "/nonexistent-home")
        .env("ANDROID_ADB_SERVER_PORT", h.port.to_string())
        .env("ADB2_STATE_DIR", &h.st)
        .env("ADB2_AGENT_DIR", &h.ag)
        .env("PATH", stock)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn auto_a_resident_hit_serves_agent_getprop_without_stock_or_flags() {
    let h = recorded_daemon("ar1", true);
    let stock = stock_stub("ar1");
    let o = adb2_stock(&["-s", "X", "agent", "getprop", "ro.a", "ro.b"], &h, &stock);
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert_eq!(String::from_utf8_lossy(&o.stdout), "v-ro.a\nv-ro.b\n");
    let o = adb2_stock(
        &["--json", "-s", "X", "agent", "getprop", "ro.a"],
        &h,
        &stock,
    );
    let j = json(&o);
    assert_eq!(
        (j["via"].as_str(), j["values"]["ro.a"].as_str()),
        (Some("agent"), Some("v-ro.a")),
        "{j}"
    );
    assert!(j.get("fallback_reason").is_none(), "{j}");
}

#[test]
fn auto_without_any_record_runs_stock_silently_and_starts_nothing() {
    let h = recorded_daemon("ar2", false);
    for e in std::fs::read_dir(&h.st).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == "rec") {
            std::fs::remove_file(p).unwrap();
        }
    }
    let stock = stock_stub("ar2");
    let n = || std::fs::read_dir(&h.st).unwrap().count();
    let before = n();
    let o = adb2_stock(&["-s", "X", "agent", "getprop", "ro.a"], &h, &stock);
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert_eq!(String::from_utf8_lossy(&o.stdout), "stock-ro.a\n");
    assert!(
        o.stderr.is_empty(),
        "plain mode is silent: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    let j = json(&adb2_stock(
        &["--json", "-s", "X", "agent", "getprop", "ro.a"],
        &h,
        &stock,
    ));
    assert_eq!(j["via"], "stock-adb", "{j}");
    let why = j["fallback_reason"].as_str().unwrap_or("");
    assert!(why.contains("no resident agent recorded"), "{j}");
    assert_eq!(j["values"]["ro.a"], "stock-ro.a", "{j}");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(before, n(), "a one-shot in auto mode starts no daemon");
}

#[test]
fn auto_with_a_record_but_no_listening_daemon_falls_back_to_stock() {
    let h = recorded_daemon("ar4", false); // record written, adbd answers `closed`
    let stock = stock_stub("ar4");
    let o = adb2_stock(&["-s", "X", "agent", "getprop", "ro.a"], &h, &stock);
    assert_eq!(String::from_utf8_lossy(&o.stdout), "stock-ro.a\n", "{o:?}");
    assert!(
        o.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
}

#[test]
fn auto_without_a_serial_is_stock() {
    let h = recorded_daemon("ar5", true);
    let stock = stock_stub("ar5");
    let o = adb2_stock(&["agent", "getprop", "ro.a"], &h, &stock);
    assert_eq!(String::from_utf8_lossy(&o.stdout), "stock-ro.a\n", "{o:?}");
    let j = json(&adb2_stock(
        &["--json", "agent", "getprop", "ro.a"],
        &h,
        &stock,
    ));
    let why = j["fallback_reason"].as_str().unwrap_or("");
    assert!(why.contains("needs a device chosen with -s"), "{j}");
}

struct Be2;
impl Backend for Be2 {
    fn abi(&self) -> &str {
        "x"
    }
    fn sha256(&self) -> Result<[u8; 32], String> {
        Ok([1; 32])
    }
    fn getprop(&mut self, n: &str) -> Result<Vec<u8>, String> {
        match n {
            "missing.x" => Ok(vec![]),
            "bin.x" => Ok(vec![b'a', 0xff, b'b']),
            "multi.x" => Ok(b"l1\nl2".to_vec()),
            "slow.x" => {
                std::thread::sleep(Duration::from_millis(1500));
                Ok(b"late".to_vec())
            }
            "hang.x" => {
                std::thread::sleep(Duration::from_secs(60));
                Ok(vec![])
            }
            "panic.x" => panic!("daemon dies mid-request"),
            _ => Ok(format!("v-{n}").into_bytes()),
        }
    }
    fn exec(&mut self, _: &[Vec<u8>], _: &mut Sink<'_>) -> Result<i32, ExecFail> {
        Err(ExecFail::Spawn("no".into()))
    }
    fn stat(&mut self, _: &str) -> Result<(u32, u64, i64), String> {
        Err("no".into())
    }
    fn read_file(&mut self, _: &str) -> Result<Vec<u8>, String> {
        Err("no".into())
    }
}

/// like recorded_daemon(tag, true) but with Be2; `port_override`: use this adb server port instead
fn rv_daemon(tag: &str, port_override: Option<u16>, secret_on_daemon: [u8; 32]) -> Hit {
    let (st, ag, sd) = (
        tmp(&format!("{tag}s")),
        tmp(&format!("{tag}a")),
        tmp(&format!("{tag}d")),
    );
    let secret = [0x42u8; 32];
    let triple = "aarch64-linux-android";
    let bin = ag.join(format!("adb2-agent-{triple}"));
    std::fs::write(&bin, b"pretend ELF").unwrap();
    let m = std::fs::metadata(&bin).unwrap();
    let mtime = m
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::fs::write(st.join("secret"), secret).unwrap();
    std::fs::set_permissions(
        st.join("secret"),
        std::os::unix::fs::PermissionsExt::from_mode(0o600),
    )
    .unwrap();
    let name = "adb2-aaaaaaaaaaaa-0011223344556677";
    let key = {
        use sha2::{Digest, Sha256};
        Sha256::digest(b"X")[..8]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    std::fs::write(st.join(format!("dev-{key}.rec")), format!(
        "serial=X\nname={name}\nboot_id=b1\nsha256={}\ntriple={triple}\nbin_size={}\nbin_mtime_ns={mtime}\ndev_path=/x\ndev_stat=1 2 3\n",
        "aa".repeat(32), m.len())).unwrap();
    let sock = sd.join("s");
    let l = UnixListener::bind(&sock).unwrap();
    let cfg = adb2_agent::listen::Config {
        secret: secret_on_daemon,
        ttl: Duration::from_secs(30),
        handshake_timeout: Duration::from_secs(1),
        // SAFETY: geteuid has no preconditions.
        allowed_uids: vec![unsafe { libc::geteuid() }],
        hello: ServerHello {
            version: adb2_proto::agent::PROTOCOL_VERSION,
            sha256: [0xaa; 32],
            boot_id: "b1".into(),
            abi: "aarch64".into(),
        },
    };
    std::thread::spawn(move || adb2_agent::listen::run(l, cfg, || Box::new(Be2)));
    let port = port_override.unwrap_or_else(|| fake_adbd(vec![(name.to_string(), sock)]));
    Hit { st, ag, port }
}

/// stock stub that also logs each invocation
fn logging_stub(tag: &str) -> (PathBuf, PathBuf) {
    let d = tmp(&format!("{tag}b"));
    let log = d.join("calls.log");
    let p = d.join("adb");
    std::fs::write(&p, format!(
        "#!/bin/sh\necho \"$@\" >> '{}'\ngetprop() {{ echo \"stock-$1\"; }}\nfor a in \"$@\"; do last=\"$a\"; done\neval \"$last\"\n",
        log.display())).unwrap();
    std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    (d, log)
}

fn calls(log: &Path) -> usize {
    std::fs::read_to_string(log)
        .map(|s| s.lines().count())
        .unwrap_or(0)
}

fn rec_files(h: &Hit) -> usize {
    std::fs::read_dir(&h.st)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "rec")
        })
        .count()
}

fn silent_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _keep: Vec<_> = l.incoming().take(50).collect();
        std::thread::sleep(Duration::from_secs(120));
    });
    port
}

#[test]
fn a_default_route_hit_writes_nothing_to_stderr_like_stock() {
    let h = rv_daemon("x1", None, [0x42; 32]);
    let (stock, log) = logging_stub("x1");
    let o = adb2_stock(&["-s", "X", "agent", "getprop", "ro.a"], &h, &stock);
    assert_eq!(calls(&log), 0, "was a hit");
    assert_eq!(o.stdout, b"v-ro.a\n");
    assert!(
        o.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
}

#[test]
fn a_hit_prints_what_stock_prints_for_empty_multiline_and_non_utf8_values() {
    let h = rv_daemon("x2", None, [0x42; 32]);
    let (stock, _) = logging_stub("x2");
    let o = adb2_stock(
        &[
            "-s",
            "X",
            "agent",
            "getprop",
            "ro.a",
            "missing.x",
            "multi.x",
            "bin.x",
        ],
        &h,
        &stock,
    );
    assert_eq!(o.stdout, b"v-ro.a\n\nl1\nl2\na\xffb\n");
}

#[test]
fn a_daemon_that_dies_after_the_handshake_runs_stock_once_with_clean_output() {
    let h = rv_daemon("x4", None, [0x42; 32]);
    let (stock, log) = logging_stub("x4");
    let o = adb2_stock(&["-s", "X", "agent", "getprop", "panic.x"], &h, &stock);
    assert_eq!(o.stdout, b"stock-panic.x\n");
    assert_eq!(calls(&log), 1);
    assert!(o.stderr.is_empty());
    let j = json(&adb2_stock(
        &["--json", "-s", "X", "agent", "getprop", "panic.x"],
        &h,
        &stock,
    ));
    assert_eq!(j["via"], "stock-adb", "{j}");
    assert!(j["fallback_reason"].is_string(), "{j}");
}

#[test]
fn a_reply_slower_than_the_handshake_budget_is_still_a_hit() {
    let h = rv_daemon("x5", None, [0x42; 32]);
    let (stock, log) = logging_stub("x5");
    let j = json(&adb2_stock(
        &[
            "--json",
            "--timeout",
            "10000",
            "-s",
            "X",
            "agent",
            "getprop",
            "slow.x",
        ],
        &h,
        &stock,
    ));
    assert_eq!(j["via"], "agent", "{j}");
    assert_eq!(j["values"]["slow.x"], "late", "{j}");
    assert_eq!(calls(&log), 0);
}

#[test]
fn a_reply_slower_than_the_budget_falls_back_to_stock_with_what_is_left() {
    let h = rv_daemon("x5b", None, [0x42; 32]);
    let (stock, log) = logging_stub("x5b");
    let o = adb2_stock(
        &["--timeout", "800", "-s", "X", "agent", "getprop", "slow.x"],
        &h,
        &stock,
    );
    // the reply wait is half of what is left, so stock still has time
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert_eq!(o.stdout, b"stock-slow.x\n");
    assert_eq!(calls(&log), 1);
}

#[test]
fn a_short_timeout_does_not_mark_a_healthy_daemon_hung() {
    let h = rv_daemon("rv1", None, [0x42; 32]);
    let (stock, _log) = logging_stub("rv1");
    let o = adb2_stock(
        &["--timeout", "800", "-s", "X", "agent", "getprop", "slow.x"],
        &h,
        &stock,
    );
    assert_eq!(o.stdout, b"stock-slow.x\n", "{o:?}");
    let j = json(&adb2_stock(
        &["--json", "-s", "X", "agent", "getprop", "ro.a"],
        &h,
        &stock,
    ));
    assert_eq!(j["via"], "agent", "a healthy daemon was skipped: {j}");
}

#[test]
fn a_daemon_wedged_after_the_handshake_falls_back_fast_and_is_then_skipped() {
    let h = rv_daemon("wd", None, [0x42; 32]);
    let (stock, log) = logging_stub("wd");
    for (extra, max) in [(vec!["--timeout", "5000"], 3500), (vec![], 3500)] {
        let mut args = extra;
        args.extend(["-s", "X", "agent", "getprop", "hang.x"]);
        let t = std::time::Instant::now();
        let o = adb2_stock(&args, &h, &stock);
        assert!(
            t.elapsed() < Duration::from_millis(max),
            "{:?}",
            t.elapsed()
        );
        assert_eq!(o.stdout, b"stock-hang.x\n", "{o:?}");
        // the first call marked the daemon hung: the second does not wait again
        let t = std::time::Instant::now();
        let j = json(&adb2_stock(
            &["--json", "-s", "X", "agent", "getprop", "hang.x"],
            &h,
            &stock,
        ));
        assert!(
            t.elapsed() < Duration::from_millis(500),
            "{:?}",
            t.elapsed()
        );
        assert!(
            j["fallback_reason"]
                .as_str()
                .unwrap()
                .contains("not retried"),
            "{j}"
        );
        // forget the mark for the next round of the loop
        for e in std::fs::read_dir(&h.st).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|x| x == "hung") {
                std::fs::remove_file(p).unwrap();
            }
        }
    }
    assert_eq!(calls(&log), 4);
}

#[test]
fn via_agent_prints_non_utf8_bytes_raw_and_names_its_route_on_stderr() {
    let h = rv_daemon("va", None, [0x42; 32]);
    let (stock, _) = logging_stub("va");
    let o = adb2_stock(
        &[
            "--via", "agent", "-s", "X", "agent", "getprop", "ro.a", "bin.x",
        ],
        &h,
        &stock,
    );
    assert_eq!(o.stdout, b"v-ro.a\na\xffb\n", "{o:?}");
    assert_eq!(o.stderr, b"via: agent\n");
}

#[test]
fn a_wrong_proof_is_a_miss_and_keeps_the_record() {
    let h = rv_daemon("x6", None, [0x13; 32]);
    let (stock, log) = logging_stub("x6");
    let j = json(&adb2_stock(
        &["--json", "-s", "X", "agent", "getprop", "ro.a"],
        &h,
        &stock,
    ));
    assert_eq!(calls(&log), 1);
    assert_eq!(j["via"], "stock-adb", "{j}");
    assert!(
        j["fallback_reason"].as_str().unwrap().contains("squatted"),
        "{j}"
    );
    assert_eq!(
        rec_files(&h),
        1,
        "a proof failure is not proof the daemon is gone"
    );
}

#[test]
fn a_silent_server_falls_back_to_stock_with_or_without_a_timeout() {
    for (tag, extra) in [("y1", vec!["--timeout", "20000"]), ("y3", vec![])] {
        let h = rv_daemon(tag, Some(silent_port()), [0x42; 32]);
        let (stock, log) = logging_stub(tag);
        let mut args = extra.clone();
        args.extend(["-s", "X", "agent", "getprop", "ro.a"]);
        let t = std::time::Instant::now();
        let o = adb2_stock(&args, &h, &stock);
        assert_eq!(o.status.code(), Some(0), "{tag}: {o:?}");
        assert_eq!(o.stdout, b"stock-ro.a\n", "{tag}");
        assert_eq!(calls(&log), 1, "{tag}");
        assert!(
            t.elapsed() < Duration::from_secs(9),
            "{tag}: {:?}",
            t.elapsed()
        );
    }
}

#[test]
fn an_exhausted_timeout_against_a_silent_server_is_exit_124() {
    let h = rv_daemon("y4", Some(silent_port()), [0x42; 32]);
    let (stock, log) = logging_stub("y4");
    let o = adb2_stock(
        &["--timeout", "800", "-s", "X", "agent", "getprop", "ro.a"],
        &h,
        &stock,
    );
    assert_eq!(o.status.code(), Some(124), "{o:?}");
    assert_eq!(calls(&log), 0);
}

#[test]
fn a_gone_daemon_drops_its_record_so_the_next_call_is_a_no_record_miss() {
    let h = recorded_daemon("f6", false); // record written, adbd answers `closed`
    let stock = stock_stub("f6");
    assert_eq!(rec_files(&h), 1);
    let j = json(&adb2_stock(
        &["--json", "-s", "X", "agent", "getprop", "ro.a"],
        &h,
        &stock,
    ));
    assert!(
        j["fallback_reason"].as_str().unwrap().contains("socket"),
        "{j}"
    );
    assert_eq!(
        rec_files(&h),
        0,
        "a `closed` is definitive: the record goes"
    );
    let j = json(&adb2_stock(
        &["--json", "-s", "X", "agent", "getprop", "ro.a"],
        &h,
        &stock,
    ));
    assert!(
        j["fallback_reason"]
            .as_str()
            .unwrap()
            .contains("no resident agent recorded"),
        "{j}"
    );
}

#[test]
fn resident_off_says_so_in_the_fallback_reason() {
    let h = rv_daemon("off", None, [0x42; 32]);
    let (stock, log) = logging_stub("off");
    let o = Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .args(["--json", "-s", "X", "agent", "getprop", "ro.a"])
        .env_remove("ADB_SERVER_SOCKET")
        .env_remove("ANDROID_SERIAL")
        .env_remove("ADB2_JSON")
        .env_remove("ADB2_STOCK_ADB")
        .env("ADB2_RESIDENT", "off")
        .env("HOME", "/nonexistent-home")
        .env("ANDROID_ADB_SERVER_PORT", h.port.to_string())
        .env("ADB2_STATE_DIR", &h.st)
        .env("ADB2_AGENT_DIR", &h.ag)
        .env("PATH", &stock)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let j = json(&o);
    assert_eq!(j["via"], "stock-adb", "{j}");
    assert!(
        j["fallback_reason"]
            .as_str()
            .unwrap()
            .contains("ADB2_RESIDENT=off"),
        "{j}"
    );
    assert_eq!(calls(&log), 1);
}

/// A daemon that accepts the connection and never says hello (stopped, wedged).
fn hung_daemon(tag: &str) -> Hit {
    let name = "adb2-aaaaaaaaaaaa-0011223344556677";
    let sock = tmp(&format!("{tag}x")).join("s");
    let l = UnixListener::bind(&sock).unwrap();
    std::thread::spawn(move || {
        let _held: Vec<_> = l.incoming().take(20).collect();
        std::thread::sleep(Duration::from_secs(120));
    });
    let port = fake_adbd(vec![(name.to_string(), sock)]);
    rv_daemon(tag, Some(port), [0x42; 32])
}

#[test]
fn a_hung_daemon_costs_one_handshake_wait_then_is_skipped_and_the_json_clock_counts_it() {
    let h = hung_daemon("hg");
    let (stock, log) = logging_stub("hg");
    let args = ["--json", "-s", "X", "agent", "getprop", "ro.a"];
    let t = std::time::Instant::now();
    let j = json(&adb2_stock(&args, &h, &stock));
    let first = t.elapsed();
    assert!(first >= Duration::from_millis(280), "{first:?}");
    assert_eq!(j["via"], "stock-adb", "{j}");
    assert!(
        j["duration_ms"].as_u64().unwrap() >= 250,
        "duration_ms leaves out the resident attempt: {j}"
    );
    assert_eq!(rec_files(&h), 1, "the daemon may wake: its record stays");
    let t = std::time::Instant::now();
    let j = json(&adb2_stock(&args, &h, &stock));
    let second = t.elapsed();
    assert!(second < Duration::from_millis(200), "{second:?}");
    assert!(
        j["fallback_reason"]
            .as_str()
            .unwrap()
            .contains("not retried"),
        "{j}"
    );
    assert!(j["duration_ms"].as_u64().unwrap() < 200, "{j}");
    assert_eq!(calls(&log), 2, "stock answered both");
}
