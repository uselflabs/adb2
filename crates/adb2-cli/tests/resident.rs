//! `adb2 agent up|down|status` and the one-shot hit path, as processes. A fake adb server stands
//! in for adbd's `localabstract:` service and relays to the real resident listener
//! (`adb2_agent::listen::run`) on a filesystem socket.
#![cfg(unix)]

use adb2_agent::{Backend, ExecFail, Sink};
use adb2_proto::auth::ServerHello;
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
