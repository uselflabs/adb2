//! AgentSession and deploy against a fake adb server that also plays the device: a tiny file
//! system, `sha256sum` / `stat` / `head -c` / `exec:<agent>` services, and the real agent loop
//! (`adb2_agent::serve`) behind the started agent.

use adb2_agent::{Backend, ExecFail, Sink, serve};
use adb2_core::agent::*;
use adb2_core::transport::{Deadline, Server};
use adb2_proto::agent::*;
use adb2_proto::smart::Selector;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const BIN: &[u8] = b"pretend this is an ELF";

#[derive(Clone)]
struct File {
    data: Vec<u8>,
    mode: u32,
    owner: &'static str,
}

#[derive(Default)]
struct Device {
    fs: Mutex<HashMap<String, File>>,
    log: Mutex<Vec<String>>,
    /// what the started agent says in HELLO (None: use the real agent loop)
    hello: Mutex<Option<Vec<u8>>>,
    /// raw bytes written instead of an agent (shell error text)
    raw_start: Mutex<Option<Vec<u8>>>,
    silent_agent: Mutex<bool>,
    /// the started agent dies at once with this shell exit status (139 = SIGSEGV)
    crash_rc: Mutex<Option<u8>>,
    /// REPRO: adbd restarts as root (`adb root`) as the crashed start's stream closes
    root_after_crash: Mutex<bool>,
    /// REPRO: the post-mortem command hangs (wedged device)
    postmortem_hangs: Mutex<bool>,
    /// like raw_start, but only for the first start attempt
    raw_start_once: Mutex<Option<Vec<u8>>>,
    /// what `getprop ro.product.cpu.abi` says (default arm64-v8a)
    abi: Mutex<Option<String>>,
    /// adbd runs as root: `id -u` says 0
    uid0: Mutex<bool>,
    /// the device lacks sha256sum / stat
    no_tools: Mutex<bool>,
    /// the device does not advertise `shell_v2` in its features
    no_v2: Mutex<bool>,
    /// a `shell,v2` push ends with this exit code and stderr instead of succeeding
    v2_push_fails: Mutex<Option<(u8, Vec<u8>)>>,
    /// a `shell,v2` push reads its stdin but never answers
    v2_stall: Mutex<bool>,
    /// odd endings of a `shell,v2` push: "no_exit", "mid_packet", "never_reads", "early_exit"
    v2_mode: Mutex<&'static str>,
}

fn sha(b: &[u8]) -> [u8; 32] {
    Sha256::digest(b).into()
}
fn hexs(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

struct Be([u8; 32], bool);
impl Backend for Be {
    fn abi(&self) -> &str {
        "aarch64-linux-android"
    }
    fn sha256(&self) -> Result<[u8; 32], String> {
        Ok(self.0)
    }
    fn getprop(&mut self, n: &str) -> Result<Vec<u8>, String> {
        if self.1 {
            return Ok(b"FORGED".to_vec());
        }
        Ok(format!("val-{n}").into_bytes())
    }
    fn exec(&mut self, argv: &[Vec<u8>], sink: &mut Sink<'_>) -> Result<i32, ExecFail> {
        match argv[0].as_slice() {
            b"spew" => {
                for _ in 0..40 {
                    sink(KIND_STDOUT, &[b'x'; 1000]).map_err(ExecFail::Sink)?;
                }
                sink(KIND_STDERR, b"warn").map_err(ExecFail::Sink)?;
                Ok(7)
            }
            _ => Err(ExecFail::Spawn("not found".into())),
        }
    }
    fn stat(&mut self, _: &str) -> Result<(u32, u64, i64), String> {
        Err("no".into())
    }
    fn read_file(&mut self, _: &str) -> Result<Vec<u8>, String> {
        Err("no".into())
    }
}

fn read_request(s: &mut TcpStream) -> Option<String> {
    let mut len = [0u8; 4];
    s.read_exact(&mut len).ok()?;
    let n = usize::from_str_radix(std::str::from_utf8(&len).ok()?, 16).ok()?;
    let mut b = vec![0u8; n];
    s.read_exact(&mut b).ok()?;
    String::from_utf8(b).ok()
}

/// A `shell,v2,raw:head -c N > PART && ... mv PART PATH ...` push: STDIN packets until
/// CLOSE_STDIN, then an exit packet (stock adbd's shell service).
fn serve_v2_push(dev: &Arc<Device>, cmd: &str, mut s: TcpStream) {
    use adb2_proto::shell::{Decoder, ID_CLOSE_STDIN, ID_STDIN};
    s.write_all(b"OKAY").unwrap();
    let mode = *dev.v2_mode.lock().unwrap();
    match mode {
        // accept the connection and never read it: the client's write side fills up
        "never_reads" => {
            std::thread::sleep(Duration::from_secs(5));
            return;
        }
        // read one chunk, answer with stderr and exit 3, half-close, drain the rest
        "early_exit" => {
            let mut b = [0u8; 4096];
            let _ = s.read(&mut b).unwrap();
            let mut w = Vec::new();
            adb2_proto::shell::encode_packet(2, b"disk full", &mut w);
            adb2_proto::shell::encode_packet(3, &[3], &mut w);
            s.write_all(&w).unwrap();
            // FIN only, then keep draining: closing with unread data would RST, and a RST makes the
            // client lose the reply (observed on macOS loopback: "Broken pipe" on read too)
            let _ = s.shutdown(std::net::Shutdown::Write);
            let _ = std::io::copy(&mut s, &mut std::io::sink());
            return;
        }
        _ => {}
    }
    let n: usize = cmd.split_whitespace().nth(2).unwrap().parse().unwrap();
    let (mut data, mut closed, mut dec, mut buf) = (Vec::new(), false, Decoder::new(), [0u8; 8192]);
    while !closed {
        let k = s.read(&mut buf).unwrap();
        if k == 0 {
            return;
        }
        dec.feed(&buf[..k], |id, d| match id {
            ID_STDIN => data.extend_from_slice(d),
            ID_CLOSE_STDIN => closed = true,
            _ => {}
        });
    }
    dev.log.lock().unwrap().push("v2:close_stdin".into());
    match mode {
        "no_exit" => return, // EOF after CLOSE_STDIN, no exit packet
        "mid_packet" => {
            s.write_all(b"\x01\x10\0\0\0abc").unwrap(); // promises 16 bytes, sends 3, closes
            return;
        }
        _ => {}
    }
    if *dev.v2_stall.lock().unwrap() {
        std::thread::sleep(Duration::from_secs(5));
        return;
    }
    if let Some((code, err)) = dev.v2_push_fails.lock().unwrap().clone() {
        let mut w = Vec::new();
        adb2_proto::shell::encode_packet(2, &err, &mut w);
        adb2_proto::shell::encode_packet(3, &[code], &mut w);
        s.write_all(&w).unwrap();
        return;
    }
    assert_eq!(data.len(), n, "head -c N stops at N bytes");
    let dest = cmd
        .split(" mv ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap();
    dev.fs.lock().unwrap().insert(
        dest.to_string(),
        File {
            data,
            mode: 0o755,
            owner: "shell",
        },
    );
    s.write_all(b"\x03\x01\0\0\0\0").unwrap();
}

fn serve_service(dev: &Arc<Device>, svc: &str, mut s: TcpStream) {
    dev.log.lock().unwrap().push(svc.to_string());
    if let Some(cmd) = svc.strip_prefix("shell,v2,raw:") {
        assert!(cmd.starts_with("head -c "), "unexpected v2 service {svc}");
        return serve_v2_push(dev, cmd, s);
    }
    let cmd = svc.strip_prefix("exec:").unwrap();
    s.write_all(b"OKAY").unwrap();
    if cmd == "getprop ro.product.cpu.abi" {
        let abi = dev
            .abi
            .lock()
            .unwrap()
            .clone()
            .unwrap_or("arm64-v8a".into());
        writeln!(s, "{abi}").unwrap();
    } else if cmd.starts_with("id -un; id -u;") {
        // the file check: user, uid, tools probe, then sha256sum and stat lines
        let path = cmd
            .rsplit("sha256sum ")
            .next()
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap();
        let uid = if *dev.uid0.lock().unwrap() { 0 } else { 2000 };
        write!(s, "shell\n{uid}\n").unwrap();
        if !*dev.no_tools.lock().unwrap() {
            s.write_all(b"tools\n").unwrap();
            let fs = dev.fs.lock().unwrap();
            if let Some(f) = fs.get(path) {
                let _ = write!(
                    s,
                    "{}  {path}\n{:o} {}\n",
                    hexs(&sha(&f.data)),
                    f.mode,
                    f.owner
                );
            }
        }
    } else if cmd.contains("/data/local/tmp/adb2-agent-") && cmd.contains("echo rc=$?") {
        // the post-mortem run of the file: the shell's exit status of the crashed agent. The
        // uid-0 guard in the command makes a root adbd print ROOT instead of running the file.
        if *dev.uid0.lock().unwrap() {
            if cmd.starts_with("if [ \"$(id -u") {
                s.write_all(b"ROOT\n").unwrap();
                return;
            }
            dev.log.lock().unwrap().push(format!("RAN AS ROOT: {cmd}"));
        }
        if *dev.postmortem_hangs.lock().unwrap() {
            std::thread::sleep(Duration::from_secs(30));
        }
        let rc = dev.crash_rc.lock().unwrap().unwrap_or(0);
        writeln!(s, "rc={rc}").unwrap();
    } else if cmd.starts_with("find ") {
        // stale-part sweep: the fake keeps no timestamps, so it only records the request
    } else if cmd.starts_with("head -c ") {
        // head -c N > PART && chmod 755 PART && mv PART PATH || rm -f PART
        let t: Vec<&str> = cmd.split_whitespace().collect();
        let n: usize = t[2].parse().unwrap();
        let (part, path) = (t[4].to_string(), t[t.len() - 6 + 1].to_string());
        let path = if path.starts_with("/data") {
            path
        } else {
            t[t.len() - 4].to_string()
        };
        let mut data = vec![0u8; n];
        s.read_exact(&mut data).unwrap();
        std::thread::sleep(Duration::from_millis(2)); // widen race windows
        let mut fs = dev.fs.lock().unwrap();
        // a temp name shared by two deploys would clobber: model it as a hard failure
        assert!(!fs.contains_key(&part), "temp name reused: {part}");
        let _ = path;
        let dest = cmd
            .split(" mv ")
            .nth(1)
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap();
        fs.insert(
            dest.to_string(),
            File {
                data,
                mode: 0o755,
                owner: "shell",
            },
        );
    } else if cmd.starts_with("if [ \"$(id -u") {
        // the guarded start: `... else exec <path>; fi`
        if *dev.uid0.lock().unwrap() {
            s.write_all(b"ROOT\n").unwrap();
            return;
        }
        if dev.crash_rc.lock().unwrap().is_some() {
            if *dev.root_after_crash.lock().unwrap() {
                *dev.uid0.lock().unwrap() = true;
            }
            return; // the process died before writing anything: the stream just ends
        }
        let agent_path = cmd
            .split("exec ")
            .nth(1)
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .trim()
            .to_string();
        if let Some(raw) = dev.raw_start_once.lock().unwrap().take() {
            s.write_all(&raw).unwrap();
            return;
        }
        if let Some(raw) = dev.raw_start.lock().unwrap().clone() {
            s.write_all(&raw).unwrap();
            return;
        }
        if let Some(h) = dev.hello.lock().unwrap().clone() {
            let mut w = Vec::new();
            encode_magic(&mut w);
            encode_frame(KIND_HELLO, 0, &h, &mut w).unwrap();
            s.write_all(&w).unwrap();
            let _ = std::io::copy(&mut s.try_clone().unwrap(), &mut std::io::sink());
            return;
        }
        let data = dev
            .fs
            .lock()
            .unwrap()
            .get(&agent_path)
            .map(|f| f.data.clone())
            .unwrap_or_default();
        if *dev.silent_agent.lock().unwrap() {
            let mut w = Vec::new();
            encode_magic(&mut w);
            encode_hello("aarch64-linux-android", sha(&data), &mut w).unwrap();
            s.write_all(&w).unwrap();
            let _ = std::io::copy(&mut s.try_clone().unwrap(), &mut std::io::sink());
            return;
        }
        // planted files: behaviours an attacker or a crash could leave at the agent's path
        match data.as_slice() {
            b"HANG" => {
                let _ = std::io::copy(&mut s.try_clone().unwrap(), &mut std::io::sink());
                return;
            }
            b"JUNK" => {
                let _ = s.write_all(b"definitely not an agent\n");
                let _ = std::io::copy(&mut s.try_clone().unwrap(), &mut std::io::sink());
                return;
            }
            // a program that sends the right HELLO (the hash of BIN) and then lies
            b"FORGE" => {
                let r = s.try_clone().unwrap();
                let _ = serve(r, s, &mut Be(sha(BIN), true));
                return;
            }
            _ => {}
        }
        let r = s.try_clone().unwrap();
        let _ = serve(r, s, &mut Be(sha(&data), false));
    }
}

struct Fake {
    addr: SocketAddr,
    dev: Arc<Device>,
}

fn start() -> Fake {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let dev = Arc::new(Device::default());
    let d2 = dev.clone();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let (dev, mut s) = (d2.clone(), c.unwrap());
            std::thread::spawn(move || {
                while let Some(req) = read_request(&mut s) {
                    if req == "host:version" {
                        s.write_all(b"OKAY00040029").unwrap();
                        return;
                    } else if req.starts_with("host:tport:") {
                        s.write_all(b"OKAY\x01\0\0\0\0\0\0\0").unwrap();
                    } else if req.ends_with(":features") {
                        let f: &[u8] = if *dev.no_v2.lock().unwrap() {
                            b"OKAY0003cmd"
                        } else {
                            b"OKAY000cshell_v2,cmd"
                        };
                        s.write_all(f).unwrap();
                        return;
                    } else {
                        serve_service(&dev, &req, s);
                        return;
                    }
                }
            });
        }
    });
    Fake { addr, dev }
}

fn sel() -> Selector {
    Selector::Serial("fake".into())
}
fn dl() -> Deadline {
    Deadline::after(Duration::from_secs(10))
}
fn bin_for(_: &str) -> Option<Vec<u8>> {
    Some(BIN.to_vec())
}
fn pushes(f: &Fake) -> usize {
    f.dev
        .log
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.contains("head -c"))
        .count()
}

#[test]
fn first_open_pushes_then_reuses_the_verified_file() {
    let f = start();
    let srv = Server::new(f.addr);
    let s = AgentSession::open(&srv, &sel(), &bin_for, dl()).unwrap();
    assert!(s.pushed);
    assert_eq!(s.abi, "aarch64-linux-android");
    drop(s);
    let s = AgentSession::open(&srv, &sel(), &bin_for, dl()).unwrap();
    assert!(!s.pushed);
    assert_eq!(pushes(&f), 1);
}

#[test]
fn a_push_first_sweeps_stale_part_files_and_a_reuse_does_not() {
    let f = start();
    let srv = Server::new(f.addr);
    drop(AgentSession::open(&srv, &sel(), &bin_for, dl()).unwrap());
    let log = f.dev.log.lock().unwrap().clone();
    let find = log
        .iter()
        .position(|c| {
            c.contains("find /data/local/tmp")
                && c.contains("adb2-agent-*.part.*")
                && c.contains("-mmin +10")
        })
        .unwrap_or_else(|| panic!("no sweep in {log:?}"));
    let push = log.iter().position(|c| c.contains("head -c")).unwrap();
    assert!(find < push, "sweep must precede the push: {log:?}");
    drop(AgentSession::open(&srv, &sel(), &bin_for, dl()).unwrap());
    let n = f
        .dev
        .log
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.contains("find "))
        .count();
    assert_eq!(n, 1, "a verified reuse must not sweep");
}

#[test]
fn a_file_with_the_right_name_but_wrong_content_is_replaced() {
    let f = start();
    f.dev.fs.lock().unwrap().insert(
        remote_path(BIN),
        File {
            data: b"tampered".to_vec(),
            mode: 0o755,
            owner: "shell",
        },
    );
    let s = AgentSession::open(&Server::new(f.addr), &sel(), &bin_for, dl()).unwrap();
    assert!(s.pushed, "hash mismatch must trigger a push");
    assert_eq!(f.dev.fs.lock().unwrap()[&remote_path(BIN)].data, BIN);
}

#[test]
fn a_warm_open_starts_the_file_and_checks_it_in_parallel_without_deploying() {
    let f = start();
    let srv = Server::new(f.addr);
    drop(AgentSession::open(&srv, &sel(), &bin_for, dl()).unwrap());
    f.dev.log.lock().unwrap().clear();
    let s = AgentSession::open(&srv, &sel(), &bin_for, dl()).unwrap();
    assert!(!s.pushed);
    let log = f.dev.log.lock().unwrap().clone();
    // exactly two things: the agent itself and the independent file check (no abi lookup, no push)
    assert_eq!(log.len(), 2, "{log:?}");
    assert!(
        log.iter()
            .any(|c| c.contains("exec /data/local/tmp/adb2-agent-")),
        "{log:?}"
    );
    assert!(
        log.iter().any(|c| c.starts_with("exec:id -un; id -u;")),
        "{log:?}"
    );
}

#[test]
fn a_device_of_another_abi_falls_back_to_the_checked_path_and_gets_its_own_binary() {
    let f = start();
    *f.dev.abi.lock().unwrap() = Some("x86_64".into());
    let by_triple = |t: &str| Some(format!("elf for {t}").into_bytes());
    let s = AgentSession::open(&Server::new(f.addr), &sel(), &by_triple, dl()).unwrap();
    assert!(s.pushed);
    let want = remote_path(b"elf for x86_64-linux-android");
    assert_eq!(s.path, want);
    let log = f.dev.log.lock().unwrap().clone();
    assert!(
        log.iter().any(|c| c == "exec:getprop ro.product.cpu.abi"),
        "{log:?}"
    );
}

#[test]
fn right_content_but_a_file_that_will_not_run_is_redeployed() {
    // wrong mode/owner is covered by running it: a shell error instead of HELLO sends us to deploy,
    // whose verification checks mode and owner
    let f = start();
    f.dev.fs.lock().unwrap().insert(
        remote_path(BIN),
        File {
            data: BIN.to_vec(),
            mode: 0o644,
            owner: "shell",
        },
    );
    *f.dev.raw_start_once.lock().unwrap() =
        Some(b"/system/bin/sh: /data/local/tmp/x: Permission denied\n".to_vec());
    let s = AgentSession::open(&Server::new(f.addr), &sel(), &bin_for, dl()).unwrap();
    assert!(s.pushed, "mode 644 must be redeployed");
    assert_eq!(f.dev.fs.lock().unwrap()[&remote_path(BIN)].mode, 0o755);
}

#[test]
fn concurrent_deploys_all_succeed_with_distinct_temp_files() {
    let f = start();
    let addr = f.addr;
    let handles: Vec<_> = (0..3)
        .map(|_| {
            std::thread::spawn(move || {
                for _ in 0..10 {
                    let s = AgentSession::open(&Server::new(addr), &sel(), &bin_for, dl()).unwrap();
                    drop(s);
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(f.dev.fs.lock().unwrap()[&remote_path(BIN)].data, BIN);
    let parts: Vec<String> = f
        .dev
        .log
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.contains("head -c"))
        .map(|s| s.split_whitespace().nth(4).unwrap().to_string())
        .collect();
    let mut uniq = parts.clone();
    uniq.sort();
    uniq.dedup();
    assert_eq!(
        parts.len(),
        uniq.len(),
        "temp names must be unique: {parts:?}"
    );
}

#[test]
fn a_wrong_protocol_version_is_refused() {
    let f = start();
    let mut h = 99u16.to_le_bytes().to_vec();
    h.extend_from_slice(&sha(BIN));
    h.extend_from_slice(b"aarch64-linux-android");
    *f.dev.hello.lock().unwrap() = Some(h);
    let e = AgentSession::open(&Server::new(f.addr), &sel(), &bin_for, dl())
        .err()
        .unwrap();
    assert!(e.to_string().contains("v99"), "{e}");
}

#[test]
fn an_agent_that_is_not_the_deployed_binary_is_refused() {
    let f = start();
    let mut h = PROTOCOL_VERSION.to_le_bytes().to_vec();
    h.extend_from_slice(&[0u8; 32]);
    h.extend_from_slice(b"aarch64-linux-android");
    *f.dev.hello.lock().unwrap() = Some(h);
    let e = AgentSession::open(&Server::new(f.addr), &sel(), &bin_for, dl())
        .err()
        .unwrap();
    assert!(e.to_string().contains("sha256 mismatch"), "{e}");
}

#[test]
fn shell_error_text_instead_of_an_agent_is_reported_as_text() {
    let f = start();
    *f.dev.raw_start.lock().unwrap() =
        Some(b"/system/bin/sh: /data/local/tmp/x: Permission denied\n".to_vec());
    let e = AgentSession::open(&Server::new(f.addr), &sel(), &bin_for, dl())
        .err()
        .unwrap();
    let m = e.to_string();
    assert!(
        m.contains("not an adb2-agent") && m.contains("Permission denied"),
        "{m}"
    );
    assert!(!m.contains("BadLength"), "{m}");
}

#[test]
fn an_agent_killed_by_a_signal_at_start_is_named_in_the_error() {
    let f = start();
    *f.dev.crash_rc.lock().unwrap() = Some(139);
    let e = AgentSession::open(&Server::new(f.addr), &sel(), &bin_for, dl())
        .err()
        .unwrap();
    let m = e.to_string();
    assert!(m.contains("agent exited with signal 11 at start"), "{m}");
}

#[test]
fn an_agent_that_closes_the_stream_but_runs_fine_keeps_the_plain_error() {
    let f = start();
    *f.dev.raw_start.lock().unwrap() = Some(Vec::new());
    let e = AgentSession::open(&Server::new(f.addr), &sel(), &bin_for, dl())
        .err()
        .unwrap();
    assert_eq!(e.to_string(), "agent protocol: agent closed the stream");
}

#[test]
fn an_agent_that_cannot_hash_itself_is_reported_with_its_message() {
    let f = start();
    let mut raw = Vec::new();
    encode_magic(&mut raw);
    encode_frame(STATUS_ERR, 0, b"cannot hash own executable: boom", &mut raw).unwrap();
    *f.dev.raw_start.lock().unwrap() = Some(raw);
    let e = AgentSession::open(&Server::new(f.addr), &sel(), &bin_for, dl())
        .err()
        .unwrap();
    let m = e.to_string();
    assert!(m.contains("failed to start") && m.contains("boom"), "{m}");
}

#[test]
fn exec_streams_output_with_a_cap_and_stays_in_step() {
    let f = start();
    let mut s = AgentSession::open(&Server::new(f.addr), &sel(), &bin_for, dl()).unwrap();
    let o = s.exec(&["spew"], 1 << 20).unwrap();
    assert_eq!(
        (o.code, o.stdout.len(), o.stderr.as_slice(), o.truncated),
        (7, 40_000, &b"warn"[..], false)
    );
    let o = s.exec(&["spew"], 5000).unwrap();
    assert_eq!((o.code, o.stdout.len(), o.truncated), (7, 5000, true));
    // still in step after a truncated run
    assert_eq!(s.getprop("ro.x").unwrap(), b"val-ro.x");
    // a program that cannot start is a Remote error, not a hang
    assert!(matches!(s.exec(&["nope"], 10), Err(AgentError::Remote(_))));
}

#[test]
fn pipelined_getprop_returns_values_in_order_across_batches() {
    let f = start();
    let mut s = AgentSession::open(&Server::new(f.addr), &sel(), &bin_for, dl()).unwrap();
    let names: Vec<String> = (0..2500).map(|i| format!("p{i}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let v = s.getprop_pipelined(&refs).unwrap();
    assert_eq!(v.len(), 2500);
    assert_eq!(v[2499], b"val-p2499");
    assert_eq!(s.getprop_many(&refs[..3]).unwrap()[1], b"val-p1");
}

#[test]
fn a_silent_agent_hits_the_request_deadline() {
    let f = start();
    let mut s = AgentSession::open(&Server::new(f.addr), &sel(), &bin_for, dl()).unwrap();
    drop(s);
    *f.dev.silent_agent.lock().unwrap() = true;
    s = AgentSession::open(&Server::new(f.addr), &sel(), &bin_for, dl()).unwrap();
    s.set_deadline(Some(Deadline::after(Duration::from_millis(200))));
    let t = std::time::Instant::now();
    assert!(matches!(s.getprop("x"), Err(AgentError::Timeout)));
    assert!(t.elapsed() < Duration::from_secs(2));
}

// ---- planted files: the real agent ends up deployed and answers correctly, within budget ----

fn plant(f: &Fake, data: &[u8], mode: u32, owner: &'static str) {
    f.dev.fs.lock().unwrap().insert(
        remote_path(BIN),
        File {
            data: data.to_vec(),
            mode,
            owner,
        },
    );
}

/// Open against `f` and require: the real agent, the right bytes on the device, a true answer.
fn expect_real_agent(f: &Fake, budget: Duration) {
    let t = std::time::Instant::now();
    let mut s = AgentSession::open(
        &Server::new(f.addr),
        &sel(),
        &bin_for,
        Deadline::after(Duration::from_secs(30)),
    )
    .unwrap();
    assert!(t.elapsed() < budget, "took {:?}", t.elapsed());
    assert_eq!(
        s.getprop("x").unwrap(),
        b"val-x",
        "answers from an impostor"
    );
    let fs = f.dev.fs.lock().unwrap();
    let file = &fs[&remote_path(BIN)];
    assert_eq!((file.data.as_slice(), file.mode), (BIN, 0o755));
    assert!(s.pushed, "the planted file must have been replaced");
}

#[test]
fn a_planted_file_that_never_writes_is_replaced_within_the_hello_budget() {
    let f = start();
    plant(&f, b"HANG", 0o755, "shell");
    expect_real_agent(&f, Duration::from_millis(3500));
}

#[test]
fn a_planted_file_that_prints_junk_is_replaced() {
    let f = start();
    plant(&f, b"JUNK", 0o755, "shell");
    expect_real_agent(&f, Duration::from_secs(2));
}

#[test]
fn a_static_impostor_with_the_right_hello_hash_is_replaced_by_the_checked_deploy() {
    let f = start();
    plant(&f, b"FORGE", 0o755, "shell");
    expect_real_agent(&f, Duration::from_secs(2));
}

#[test]
fn right_content_with_a_wrong_mode_or_owner_is_not_trusted() {
    for (mode, owner) in [(0o777, "shell"), (0o644, "shell"), (0o755, "root")] {
        let f = start();
        plant(&f, BIN, mode, owner);
        expect_real_agent(&f, Duration::from_secs(2));
    }
}

#[test]
fn without_the_fast_path_the_checked_flow_still_works() {
    let f = start();
    plant(&f, b"JUNK", 0o755, "shell");
    let s = AgentSession::open_with(&Server::new(f.addr), &sel(), &bin_for, dl(), false).unwrap();
    assert!(s.pushed);
    let log = f.dev.log.lock().unwrap().clone();
    assert_eq!(log[0], "exec:getprop ro.product.cpu.abi", "{log:?}");
}

// ---- short deadlines, root adbd, missing tools ----

#[test]
fn a_silent_file_is_replaced_even_with_a_one_second_deadline() {
    let f = start();
    plant(&f, b"HANG", 0o755, "shell");
    let srv = Server::new(f.addr);
    for _ in 0..3 {
        let _ = AgentSession::open(
            &srv,
            &sel(),
            &bin_for,
            Deadline::after(Duration::from_secs(1)),
        );
    }
    let still_planted = f.dev.fs.lock().unwrap()[&remote_path(BIN)].data != BIN;
    assert!(
        !still_planted,
        "3 opens with a 1 s deadline never replaced the planted file"
    );
}

#[test]
fn on_a_root_adbd_nothing_is_started_or_pushed_and_the_device_is_unsupported() {
    for try_fast in [true, false] {
        let f = start();
        *f.dev.uid0.lock().unwrap() = true;
        plant(&f, b"FORGE", 0o755, "shell");
        let e = AgentSession::open_with(&Server::new(f.addr), &sel(), &bin_for, dl(), try_fast)
            .err()
            .expect("root must refuse");
        assert!(matches!(e, AgentError::Unsupported(_)), "{e}");
        assert!(e.to_string().contains("root"), "{e}");
        assert_eq!(
            f.dev.fs.lock().unwrap()[&remote_path(BIN)].data,
            b"FORGE",
            "nothing pushed"
        );
        let log = f.dev.log.lock().unwrap().clone();
        assert!(!log.iter().any(|c| c.contains("head -c")), "{log:?}");
    }
}

#[test]
fn a_device_without_sha256sum_or_stat_is_unsupported_not_pushed_to_forever() {
    let f = start();
    *f.dev.no_tools.lock().unwrap() = true;
    let e = AgentSession::open(&Server::new(f.addr), &sel(), &bin_for, dl())
        .err()
        .expect("no tools");
    assert!(matches!(e, AgentError::Unsupported(_)), "{e}");
    let log = f.dev.log.lock().unwrap().clone();
    assert!(
        !log.iter().any(|c| c.contains("head -c")),
        "no push without a way to verify: {log:?}"
    );
}

fn only_head(f: &Fake) -> Vec<String> {
    let log = f.dev.log.lock().unwrap();
    log.iter()
        .filter(|c| c.contains("head -c"))
        .cloned()
        .collect()
}

#[test]
fn deploy_pushes_over_shell_v2_raw_and_closes_stdin_when_advertised() {
    let f = start();
    let srv = Server::new(f.addr);
    let (path, pushed) = deploy(&srv, &sel(), BIN, dl()).unwrap();
    assert!(pushed);
    let heads = only_head(&f);
    assert_eq!(heads.len(), 1, "{heads:?}");
    assert!(
        heads[0].starts_with("shell,v2,raw:head -c 22 "),
        "{heads:?}"
    );
    assert!(
        f.dev
            .log
            .lock()
            .unwrap()
            .contains(&"v2:close_stdin".to_string())
    );
    assert_eq!(f.dev.fs.lock().unwrap()[&path].data, BIN);
}

#[test]
fn deploy_falls_back_to_exec_when_shell_v2_is_not_advertised() {
    let f = start();
    *f.dev.no_v2.lock().unwrap() = true;
    let srv = Server::new(f.addr);
    let (path, pushed) = deploy(&srv, &sel(), BIN, dl()).unwrap();
    assert!(pushed);
    let heads = only_head(&f);
    assert!(heads[0].starts_with("exec:head -c 22 "), "{heads:?}");
    assert_eq!(f.dev.fs.lock().unwrap()[&path].data, BIN);
}

#[test]
fn a_large_binary_crosses_packet_boundaries_intact() {
    let f = start();
    let big: Vec<u8> = (0..300_000u32).map(|i| (i * 31 % 251) as u8).collect();
    let (path, _) = deploy(&Server::new(f.addr), &sel(), &big, dl()).unwrap();
    assert!(f.dev.fs.lock().unwrap()[&path].data == big);
}

#[test]
fn a_failed_shell_v2_push_reports_exit_status_and_stderr() {
    let f = start();
    *f.dev.v2_push_fails.lock().unwrap() = Some((1, b"No space left on device".to_vec()));
    let e = deploy(&Server::new(f.addr), &sel(), BIN, dl()).unwrap_err();
    let msg = e.to_string();
    assert!(
        msg.contains("exit 1") && msg.contains("No space left"),
        "{msg}"
    );
}

#[test]
fn a_shell_v2_push_stops_at_the_deadline() {
    let f = start();
    *f.dev.v2_stall.lock().unwrap() = true;
    let t = std::time::Instant::now();
    let e = deploy(
        &Server::new(f.addr),
        &sel(),
        BIN,
        Deadline::after(Duration::from_millis(400)),
    )
    .unwrap_err();
    assert!(matches!(e, AgentError::Timeout), "{e}");
    assert!(t.elapsed() < Duration::from_secs(3));
}

fn deploy_with_mode(
    mode: &'static str,
    bin: &[u8],
    dl: Deadline,
) -> (Fake, Result<(String, bool), AgentError>) {
    let f = start();
    *f.dev.v2_mode.lock().unwrap() = mode;
    let r = deploy(&Server::new(f.addr), &sel(), bin, dl);
    (f, r)
}

#[test]
fn eof_after_close_stdin_without_an_exit_packet_is_an_error() {
    let (_f, r) = deploy_with_mode("no_exit", BIN, dl());
    let e = r.unwrap_err().to_string();
    assert!(e.contains("exit none"), "{e}");
}

#[test]
fn eof_in_the_middle_of_a_packet_is_an_error() {
    let (_f, r) = deploy_with_mode("mid_packet", BIN, dl());
    assert!(r.is_err(), "{r:?}");
}

#[test]
fn a_write_side_stall_times_out_at_the_deadline() {
    let big = vec![0xA5u8; 8 << 20];
    let t = std::time::Instant::now();
    let (_f, r) = deploy_with_mode(
        "never_reads",
        &big,
        Deadline::after(Duration::from_millis(400)),
    );
    assert!(matches!(r, Err(AgentError::Timeout)), "{r:?}");
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
}

#[test]
fn a_device_that_exits_early_is_reported_with_its_exit_code_and_stderr() {
    // the device answers before it has read everything: exit 3 and stderr must surface
    let big = vec![0x5Au8; 8 << 20];
    let (_f, r) = deploy_with_mode("early_exit", &big, dl());
    let e = r.unwrap_err().to_string();
    assert!(e.contains("exit 3") && e.contains("disk full"), "{e}");
}

#[test]
fn repro_postmortem_never_runs_the_file_as_root() {
    let f = start();
    *f.dev.crash_rc.lock().unwrap() = Some(139);
    *f.dev.root_after_crash.lock().unwrap() = true;
    let r = AgentSession::open_with(&Server::new(f.addr), &sel(), &bin_for, dl(), false);
    let log = f.dev.log.lock().unwrap().clone();
    eprintln!("result: {:?}", r.as_ref().err().map(|e| e.to_string()));
    for l in &log {
        eprintln!("log: {l}");
    }
    assert!(
        !log.iter().any(|l| l.starts_with("RAN AS ROOT")),
        "agent file executed by root adbd without the uid guard"
    );
}

#[test]
fn a_hung_postmortem_does_not_spend_the_deadline() {
    let f = start();
    *f.dev.crash_rc.lock().unwrap() = Some(139);
    *f.dev.postmortem_hangs.lock().unwrap() = true;
    let t = std::time::Instant::now();
    let e = AgentSession::open(
        &Server::new(f.addr),
        &sel(),
        &bin_for,
        Deadline::after(Duration::from_secs(3)),
    )
    .err()
    .unwrap();
    eprintln!(
        "err={e} kind_timeout={} after {:?}",
        matches!(e, AgentError::Timeout),
        t.elapsed()
    );
    assert!(
        t.elapsed() < Duration::from_secs(2),
        "open took {:?}",
        t.elapsed()
    );
}

#[test]
fn device_text_containing_closed_does_not_trigger_the_postmortem() {
    let f = start();
    *f.dev.raw_start.lock().unwrap() = Some(b"/system/bin/sh: pipe closed\n".to_vec());
    *f.dev.crash_rc.lock().unwrap() = None;
    let e = AgentSession::open_with(&Server::new(f.addr), &sel(), &bin_for, dl(), false)
        .err()
        .unwrap();
    let log = f.dev.log.lock().unwrap().clone();
    eprintln!("err={e}");
    let pm = log.iter().filter(|l| l.contains("echo rc=$?")).count();
    eprintln!("post-mortem runs: {pm}");
    assert_eq!(pm, 0, "a BadMagic text containing 'closed' re-ran the file");
}
