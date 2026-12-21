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
    /// abstract socket name -> filesystem socket of a daemon that stands in for it
    #[cfg(unix)]
    socks: Mutex<HashMap<String, std::path::PathBuf>>,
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
    let n: usize = cmd
        .split("head -c ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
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
    #[cfg(unix)]
    if let Some(name) = svc.strip_prefix("localabstract:") {
        return serve_abstract(dev, name, s);
    }
    if let Some(cmd) = svc.strip_prefix("shell,v2,raw:") {
        assert!(cmd.contains("head -c "), "unexpected v2 service {svc}");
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
    } else if cfg!(unix) && cmd.starts_with("if [ \"$(id -u") && cmd.contains("--listen") {
        #[cfg(unix)]
        resident_start(dev, cmd, s);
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

#[cfg(unix)]
/// adbd's `localabstract:` service: connect to the daemon's socket and relay both ways. A name
/// nobody listens on answers what a real server did on the emulator: `FAIL0006closed`.
fn serve_abstract(dev: &Arc<Device>, name: &str, mut s: TcpStream) {
    let path = dev.socks.lock().unwrap().get(name).cloned();
    let Some(Ok(u)) = path.map(std::os::unix::net::UnixStream::connect) else {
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
    let _ = std::io::copy(&mut s, &mut u);
}

#[cfg(unix)]
fn sock_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "adb2-core-res-{}-{tag}-{:x}",
        std::process::id(),
        {
            use std::sync::atomic::{AtomicU64, Ordering};
            static N: AtomicU64 = AtomicU64::new(0);
            N.fetch_add(1, Ordering::Relaxed)
        }
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[cfg(unix)]
const DEV_BOOT: &str = "boot-A";

#[cfg(unix)]
fn daemon_cfg(secret: [u8; 32], data_sha: [u8; 32]) -> adb2_agent::listen::Config {
    adb2_agent::listen::Config {
        secret,
        ttl: Duration::from_secs(30),
        handshake_timeout: Duration::from_secs(1),
        // SAFETY: geteuid has no preconditions.
        allowed_uids: vec![unsafe { libc::geteuid() }],
        hello: adb2_proto::auth::ServerHello {
            version: PROTOCOL_VERSION,
            sha256: data_sha,
            boot_id: DEV_BOOT.into(),
            abi: "x86_64-linux-android".into(),
        },
    }
}

#[cfg(unix)]
/// A resident daemon (the real listen loop) registered on the device under `name`.
fn daemon(dev: &Arc<Device>, name: &str, secret: [u8; 32], data_sha: [u8; 32]) {
    let path = sock_dir("d").join("s");
    let l = std::os::unix::net::UnixListener::bind(&path).unwrap();
    dev.socks.lock().unwrap().insert(name.into(), path);
    std::thread::spawn(move || {
        let _ = adb2_agent::listen::run(l, daemon_cfg(secret, data_sha), move || {
            Box::new(Be(data_sha, false))
        });
    });
}

#[cfg(unix)]
/// `if [ id -u ... ]; then echo ROOT; else stat -c ..; exec <path> --listen <secret> [--ttl N]; fi`
fn resident_start(dev: &Arc<Device>, cmd: &str, mut s: TcpStream) {
    s.write_all(b"OKAY").unwrap();
    if *dev.uid0.lock().unwrap() {
        s.write_all(b"ROOT\n").unwrap();
        return;
    }
    let after = cmd.split("exec ").nth(1).unwrap();
    let mut t = after.split_whitespace();
    let path = t.next().unwrap();
    assert_eq!(t.next(), Some("--listen"));
    let secret_path = t.next().unwrap().trim_end_matches(';');
    let (data, secret) = {
        let fs = dev.fs.lock().unwrap();
        (
            fs.get(path).expect("agent deployed").data.clone(),
            fs.get(secret_path).expect("secret pushed").data.clone(),
        )
    };
    let hash = sha(&data);
    let name = format!("adb2-{}-0011223344556677", &hexs(&hash)[..12]);
    dev.log.lock().unwrap().push("daemon:started".into());
    daemon(dev, &name, secret.try_into().unwrap(), hash);
    writeln!(s, "4242 1700000000 {}", data.len()).unwrap();
    writeln!(s, "adb2-agent listening {name} {DEV_BOOT} {}", hexs(&hash)).unwrap();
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

// ---- resident agent on `localabstract:` (docs/agent-protocol.md, "Resident agent") ----

#[cfg(unix)]
use adb2_core::agent::resident::{ConnectError, Miss, Record, StateDir};

#[cfg(unix)]
const SECRET: [u8; 32] = [0x42; 32];
#[cfg(unix)]
const NAME: &str = "adb2-aaaaaaaaaaaa-0011223344556677";

#[cfg(unix)]
fn bin_stat(_: &str) -> Option<(u64, u128)> {
    Some((BIN.len() as u64, 111))
}

#[cfg(unix)]
fn record(name: &str, sha_hex: &str) -> Record {
    Record {
        serial: "fake".into(),
        name: name.into(),
        boot_id: DEV_BOOT.into(),
        sha256: sha_hex.into(),
        triple: "x86_64-linux-android".into(),
        bin_size: BIN.len() as u64,
        bin_mtime_ns: 111,
        dev_path: "/data/local/tmp/adb2-agent-x".into(),
        dev_stat: "4242 1700000000 22".into(),
    }
}

#[cfg(unix)]
fn state_with(rec: &Record) -> StateDir {
    let st = StateDir::at(sock_dir("state"));
    std::fs::write(st.secret_path(), SECRET).unwrap();
    std::fs::set_permissions(
        st.secret_path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o600),
    )
    .unwrap();
    st.store(rec).unwrap();
    st
}

#[cfg(unix)]
fn connect(f: &Fake, st: &StateDir) -> Result<AgentSession, ConnectError> {
    AgentSession::connect_resident(&Server::new(f.addr), &sel(), "fake", st, &bin_stat, dl())
}

#[cfg(unix)]
fn miss(r: Result<AgentSession, ConnectError>) -> Miss {
    match r {
        Err(ConnectError::Miss(m)) => m,
        Err(ConnectError::Fatal(e)) => panic!("fatal {e}"),
        Ok(_) => panic!("connected"),
    }
}

#[cfg(unix)]
fn device_log(f: &Fake) -> Vec<String> {
    f.dev.log.lock().unwrap().clone()
}

#[cfg(unix)]
#[test]
fn a_hit_is_one_localabstract_open_and_no_other_device_service() {
    let f = start();
    let sha_hex = hexs(&sha(BIN));
    daemon(&f.dev, NAME, SECRET, sha(BIN));
    let st = state_with(&record(NAME, &sha_hex));
    let mut s = connect(&f, &st).unwrap();
    assert_eq!(s.getprop("ro.x").unwrap(), b"val-ro.x");
    assert_eq!(s.getprop("ro.y").unwrap(), b"val-ro.y");
    assert_eq!(device_log(&f), vec![format!("localabstract:{NAME}")]);
}

#[cfg(unix)]
#[test]
fn no_record_is_a_miss_without_touching_the_device() {
    let f = start();
    let st = StateDir::at(sock_dir("state"));
    assert!(matches!(miss(connect(&f, &st)), Miss::NoRecord));
    assert!(device_log(&f).is_empty());
}

#[cfg(unix)]
#[test]
fn nothing_listening_is_a_miss_with_a_reason() {
    let f = start();
    let st = state_with(&record(NAME, &hexs(&sha(BIN))));
    let m = miss(connect(&f, &st));
    assert!(matches!(m, Miss::NoSocket(_)), "{m:?}");
    assert!(m.to_string().contains("no resident agent"), "{m}");
}

#[cfg(unix)]
#[test]
fn a_daemon_of_another_host_is_a_bad_proof_and_nothing_is_sent_after_it() {
    let f = start();
    daemon(&f.dev, NAME, [0x99; 32], sha(BIN)); // another host's secret
    let st = state_with(&record(NAME, &hexs(&sha(BIN))));
    let m = miss(connect(&f, &st));
    assert!(matches!(m, Miss::BadProof), "{m:?}");
}

#[cfg(unix)]
#[test]
fn a_squatter_on_the_name_is_rejected_and_sees_only_the_client_hello() {
    let f = start();
    let path = sock_dir("squat").join("s");
    let l = std::os::unix::net::UnixListener::bind(&path).unwrap();
    f.dev.socks.lock().unwrap().insert(NAME.into(), path);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    let h = std::thread::spawn(move || {
        let (mut c, _) = l.accept().unwrap();
        // a plausible greeting, then a proof made without the secret
        let mut g = b"A2AL\x01\x00".to_vec();
        g.extend_from_slice(&[1u8; 16]);
        c.write_all(&g).unwrap();
        c.set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let mut b = [0u8; 4096];
        let n = c.read(&mut b).unwrap();
        seen2.lock().unwrap().extend_from_slice(&b[..n]);
        let mut reply = vec![0u8, 0];
        reply.extend_from_slice(&[0u8; 32]);
        c.write_all(&reply).unwrap();
        // keep reading: anything the client sends after this is what a squatter would learn
        while let Ok(n) = c.read(&mut b) {
            if n == 0 {
                break;
            }
            seen2.lock().unwrap().extend_from_slice(&b[..n]);
        }
    });
    let st = state_with(&record(NAME, &hexs(&sha(BIN))));
    let m = miss(connect(&f, &st));
    assert!(matches!(m, Miss::BadProof), "{m:?}");
    assert!(m.to_string().contains("squatted"), "{m}");
    h.join().unwrap();
    assert_eq!(
        seen.lock().unwrap().len(),
        48,
        "nonce_c + proof, nothing else"
    );
}

#[cfg(unix)]
#[test]
fn a_daemon_that_is_not_the_recorded_binary_or_boot_is_a_mismatch() {
    let f = start();
    daemon(&f.dev, NAME, SECRET, [0xee; 32]); // right secret, different executable
    let st = state_with(&record(NAME, &hexs(&sha(BIN))));
    assert!(matches!(miss(connect(&f, &st)), Miss::Mismatch(_)));
    let mut r = record(NAME, &hexs(&[0xee; 32]));
    r.boot_id = "boot-OLD".into();
    let st = state_with(&r);
    assert!(matches!(miss(connect(&f, &st)), Miss::Mismatch(_)));
}

#[cfg(unix)]
#[test]
fn a_changed_host_binary_means_a_new_version_so_the_old_name_is_not_used() {
    let f = start();
    daemon(&f.dev, NAME, SECRET, sha(BIN));
    let st = state_with(&record(NAME, &hexs(&sha(BIN))));
    let newer = |_: &str| Some((BIN.len() as u64 + 1, 111u128));
    let r = AgentSession::connect_resident(&Server::new(f.addr), &sel(), "fake", &st, &newer, dl());
    assert!(matches!(miss(r), Miss::BinaryChanged));
    assert!(
        device_log(&f).is_empty(),
        "decided before touching the device"
    );
}

#[cfg(unix)]
#[test]
fn start_pushes_the_secret_by_stdin_into_a_private_dir_then_the_next_call_hits() {
    let f = start();
    let srv = Server::new(f.addr);
    let st = StateDir::at(sock_dir("state"));
    let rec = adb2_core::agent::resident::start(
        &srv,
        &sel(),
        "fake",
        &st,
        &bin_for,
        &bin_stat,
        dl(),
        None,
    )
    .unwrap();
    assert!(
        rec.name
            .starts_with(&format!("adb2-{}-", &hexs(&sha(BIN))[..12]))
    );
    assert_eq!(rec.boot_id, DEV_BOOT);
    assert_eq!(st.load("fake").unwrap(), rec);
    let log = device_log(&f).join("\n");
    assert!(log.contains("umask 077"), "{log}");
    assert!(log.contains("chmod 700"), "{log}");
    // concurrent starters must not share a temp name (one's failure cleanup deleted the other's file)
    assert!(log.contains("secret.part.$$"), "{log}");
    assert!(
        !log.contains("secret.part ") && !log.contains("secret.part;"),
        "{log}"
    );
    // the secret never appears in a command line
    let secret = std::fs::read(st.secret_path()).unwrap();
    assert!(
        !f.dev
            .log
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.as_bytes().windows(32).any(|w| w == secret.as_slice()))
    );
    let mut s = connect(&f, &st).unwrap();
    assert_eq!(s.getprop("ro.a").unwrap(), b"val-ro.a");
}

#[cfg(unix)]
#[test]
fn start_on_a_root_adbd_runs_nothing_and_says_unsupported() {
    let f = start();
    *f.dev.uid0.lock().unwrap() = true;
    let st = StateDir::at(sock_dir("state"));
    let e = adb2_core::agent::resident::start(
        &Server::new(f.addr),
        &sel(),
        "fake",
        &st,
        &bin_for,
        &bin_stat,
        dl(),
        None,
    )
    .unwrap_err();
    assert!(matches!(e, AgentError::Unsupported(_)), "{e:?}");
    assert!(st.load("fake").is_none());
}

#[cfg(unix)]
#[test]
fn stop_sends_an_authenticated_shutdown_and_forgets_the_record() {
    let f = start();
    let srv = Server::new(f.addr);
    let st = StateDir::at(sock_dir("state"));
    adb2_core::agent::resident::start(&srv, &sel(), "fake", &st, &bin_for, &bin_stat, dl(), None)
        .unwrap();
    adb2_core::agent::resident::stop(&srv, &sel(), "fake", &st, dl()).unwrap();
    assert!(st.load("fake").is_none());
    // down removes the secret directory it owns, and only that (the binary is shared)
    let log = device_log(&f).join("\n");
    assert!(log.contains("rm -rf /data/local/tmp/adb2-s-"), "{log}");
    assert!(!log.contains("rm -rf /data/local/tmp/adb2-agent"), "{log}");
}

#[cfg(unix)]
#[test]
fn the_host_secret_is_created_once_0600_and_concurrent_creators_agree() {
    let dir = sock_dir("secret");
    let hs: Vec<_> = (0..8)
        .map(|_| {
            let st = StateDir::at(dir.clone());
            std::thread::spawn(move || st.secret().unwrap())
        })
        .collect();
    let all: Vec<[u8; 32]> = hs.into_iter().map(|h| h.join().unwrap()).collect();
    assert!(all.iter().all(|s| *s == all[0]));
    assert_ne!(all[0], [0u8; 32]);
    let mode = std::os::unix::fs::PermissionsExt::mode(
        &std::fs::metadata(StateDir::at(dir.clone()).secret_path())
            .unwrap()
            .permissions(),
    );
    assert_eq!(mode & 0o777, 0o600);
}

#[cfg(unix)]
#[test]
fn the_background_start_lock_admits_one_starter_and_remembers_an_unsupported_device() {
    use adb2_core::agent::resident::StartOutcome;
    let st = StateDir::at(sock_dir("lock"));
    let w = Duration::from_secs(30);
    assert!(st.lock_start("d", w), "first caller starts");
    assert!(!st.lock_start("d", w), "second one sees the lock");
    assert!(st.lock_start("other", w), "per device");
    st.finish_start("d", StartOutcome::Started);
    assert!(st.lock_start("d", w), "a finished start releases it");
    st.finish_start("d", StartOutcome::Unsupported);
    assert!(
        !st.lock_start("d", w),
        "an unsupported device is not retried"
    );
    // an old lock (a start that died) expires
    assert!(st.lock_start("e", Duration::ZERO) && st.lock_start("e", Duration::ZERO));
}

#[cfg(unix)]
#[test]
fn a_getprop_rides_with_the_handshake_and_the_hit_is_still_one_device_service() {
    let f = start();
    daemon(&f.dev, NAME, SECRET, sha(BIN));
    let st = state_with(&record(NAME, &hexs(&sha(BIN))));
    let (mut s, vals) = AgentSession::connect_resident_getprop(
        &Server::new(f.addr),
        &sel(),
        "fake",
        &st,
        &bin_stat,
        dl(),
        &["ro.x", "ro.y"],
    )
    .unwrap_or_else(|_| panic!("miss"));
    assert_eq!(vals, vec![b"val-ro.x".to_vec(), b"val-ro.y".to_vec()]);
    // the session keeps going on the same channel (counter continues after the early frame)
    assert_eq!(s.getprop("ro.z").unwrap(), b"val-ro.z");
    assert_eq!(device_log(&f), vec![format!("localabstract:{NAME}")]);
}

#[cfg(unix)]
#[test]
fn what_a_squatter_sees_of_a_pipelined_getprop_is_the_property_names_only() {
    let f = start();
    let path = sock_dir("squat2").join("s");
    let l = std::os::unix::net::UnixListener::bind(&path).unwrap();
    f.dev.socks.lock().unwrap().insert(NAME.into(), path);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    let h = std::thread::spawn(move || {
        let (mut c, _) = l.accept().unwrap();
        let mut g = b"A2AL\x01\x00".to_vec();
        g.extend_from_slice(&[1u8; 16]);
        c.write_all(&g).unwrap();
        c.set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let mut b = [0u8; 4096];
        let n = c.read(&mut b).unwrap();
        seen2.lock().unwrap().extend_from_slice(&b[..n]);
        c.write_all(&[0u8; 34]).unwrap();
        while let Ok(n) = c.read(&mut b) {
            if n == 0 {
                break;
            }
            seen2.lock().unwrap().extend_from_slice(&b[..n]);
        }
    });
    let st = state_with(&record(NAME, &hexs(&sha(BIN))));
    let r = AgentSession::connect_resident_getprop(
        &Server::new(f.addr),
        &sel(),
        "fake",
        &st,
        &bin_stat,
        dl(),
        &["ro.x"],
    );
    assert!(matches!(r, Err(ConnectError::Miss(Miss::BadProof))));
    h.join().unwrap();
    let seen = seen.lock().unwrap().clone();
    // nonce_c + proof (48) + one GETPROP_MANY frame + tag; never the secret
    assert!(
        seen.len() > 48 && seen.len() < 48 + 64,
        "{} bytes",
        seen.len()
    );
    assert!(!seen.windows(32).any(|w| w == SECRET));
}

// ---- reviewer repros ----

#[cfg(unix)]
/// A daemon built on `auth::Server` that answers the early GETPROP_MANY in the SAME write as its
/// proof (what the emulator showed). `split`: write only the first `split` bytes of the reply with
/// the proof, the rest 50 ms later (reply cut mid-frame).
fn coalescing_daemon(
    dev: &Arc<Device>,
    name: &str,
    secret: [u8; 32],
    data_sha: [u8; 32],
    split: Option<usize>,
) {
    let path = sock_dir("coal").join("s");
    let l = std::os::unix::net::UnixListener::bind(&path).unwrap();
    dev.socks.lock().unwrap().insert(name.into(), path);
    std::thread::spawn(move || {
        let (mut c, _) = l.accept().unwrap();
        let mut srv =
            adb2_proto::auth::Server::new(secret, [9; 16], &daemon_cfg(secret, data_sha).hello);
        c.write_all(&srv.greeting()).unwrap();
        let mut b = [0u8; 4096];
        let (mut proof, mut est) = (Vec::new(), None);
        while est.is_none() {
            let n = c.read(&mut b).unwrap();
            est = srv.feed(&b[..n], &mut proof).unwrap();
        }
        let mut ch = est.unwrap().channel;
        let mut req = None;
        ch.feed(&[], |f| req = Some(f)).unwrap();
        while req.is_none() {
            let n = c.read(&mut b).unwrap();
            ch.feed(&b[..n], |f| req = Some(f)).unwrap();
        }
        let req = req.unwrap();
        let names = decode_names(&req.payload).unwrap();
        let vals: Vec<Vec<u8>> = names.iter().map(|n| [b"val-", &n[..]].concat()).collect();
        let mut p = Vec::new();
        encode_values(&vals, &mut p);
        let mut reply = Vec::new();
        ch.seal(STATUS_OK, req.id, &p, &mut reply).unwrap();
        match split {
            None => c.write_all(&[proof, reply].concat()).unwrap(),
            Some(k) => {
                c.write_all(&[proof, reply[..k].to_vec()].concat()).unwrap();
                std::thread::sleep(Duration::from_millis(50));
                c.write_all(&reply[k..]).unwrap();
            }
        }
        let _ = c.read(&mut b);
    });
}

#[cfg(unix)]
fn coalesced(split: Option<usize>) {
    let f = start();
    coalescing_daemon(&f.dev, NAME, SECRET, sha(BIN), split);
    let st = state_with(&record(NAME, &hexs(&sha(BIN))));
    let r = AgentSession::connect_resident_getprop(
        &Server::new(f.addr),
        &sel(),
        "fake",
        &st,
        &bin_stat,
        Deadline::after(Duration::from_secs(3)),
        &["ro.x", "ro.y"],
    );
    match r {
        Ok((_, vals)) => assert_eq!(vals, vec![b"val-ro.x".to_vec(), b"val-ro.y".to_vec()]),
        Err(ConnectError::Miss(m)) => panic!("miss: {m:?}"),
        Err(ConnectError::Fatal(e)) => panic!("fatal: {e:?}"),
    }
}

#[cfg(unix)]
#[test]
fn rv_proof_and_early_reply_in_one_write() {
    coalesced(None);
}

#[cfg(unix)]
#[test]
fn rv_proof_and_half_the_early_reply_then_the_rest() {
    coalesced(Some(7));
}

#[cfg(unix)]
#[test]
fn rv_a_squatter_that_stalls_after_its_greeting_is_a_fallback_not_a_timeout() {
    // #59: "Any failure before the request (... squatted name) falls back silently".
    let f = start();
    let path = sock_dir("stall").join("s");
    let l = std::os::unix::net::UnixListener::bind(&path).unwrap();
    f.dev.socks.lock().unwrap().insert(NAME.into(), path);
    std::thread::spawn(move || {
        let (mut c, _) = l.accept().unwrap();
        let mut g = b"A2AL\x01\x00".to_vec();
        g.extend_from_slice(&[1u8; 16]);
        c.write_all(&g).unwrap();
        std::thread::sleep(Duration::from_secs(5)); // never proves
    });
    let st = state_with(&record(NAME, &hexs(&sha(BIN))));
    let t = std::time::Instant::now();
    // a one-shot with `--timeout 1000` (well above the ~10 ms a hit or native call takes)
    let r = AgentSession::connect_resident(
        &Server::new(f.addr),
        &sel(),
        "fake",
        &st,
        &bin_stat,
        Deadline::after(Duration::from_millis(1000)),
    );
    let el = t.elapsed();
    match r {
        Err(ConnectError::Miss(m)) => eprintln!("miss after {el:?}: {m}"),
        Err(ConnectError::Fatal(e)) => panic!(
            "Fatal({e:?}) after {el:?}: the whole budget went to the squatter, nothing left to fall back"
        ),
        Ok(_) => panic!("connected"),
    }
}

#[cfg(unix)]
#[test]
fn rv_store_follows_a_planted_symlink_in_a_shared_state_dir() {
    use std::os::unix::fs::PermissionsExt;
    // ADB2_STATE_DIR pointing at a directory others can write (or ~/.local/state/adb2 created
    // earlier by something else with 0755/0777): create_dir() never checks or fixes its mode.
    let d = sock_dir("shared");
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o777)).unwrap();
    let victim = sock_dir("victim").join("important");
    std::fs::write(&victim, b"user data\n").unwrap();
    for n in 0..64u64 {
        let _ = std::os::unix::fs::symlink(
            &victim,
            d.join(format!("rec.tmp.{}.{n:x}", std::process::id())),
        );
    }
    let st = StateDir::at(&d);
    st.store(&record(NAME, &hexs(&sha(BIN)))).unwrap();
    let mode = std::fs::metadata(&d).unwrap().permissions().mode() & 0o777;
    let now = std::fs::read_to_string(&victim).unwrap();
    assert!(
        now == "user data\n" && mode == 0o700,
        "state dir mode {mode:o}; victim file now:\n{now}"
    );
}

#[cfg(unix)]
#[test]
fn a_stalled_squatter_with_a_3s_budget_is_a_miss_after_the_handshake_budget() {
    let f = start();
    let path = sock_dir("stall3").join("s");
    let l = std::os::unix::net::UnixListener::bind(&path).unwrap();
    f.dev.socks.lock().unwrap().insert(NAME.into(), path);
    std::thread::spawn(move || {
        let (mut c, _) = l.accept().unwrap();
        let mut g = b"A2AL\x01\x00".to_vec();
        g.extend_from_slice(&[1u8; 16]);
        c.write_all(&g).unwrap();
        std::thread::sleep(Duration::from_secs(5));
    });
    let st = state_with(&record(NAME, &hexs(&sha(BIN))));
    let t = std::time::Instant::now();
    let r = AgentSession::connect_resident(
        &Server::new(f.addr),
        &sel(),
        "fake",
        &st,
        &bin_stat,
        Deadline::after(Duration::from_secs(3)),
    );
    let el = t.elapsed();
    match r {
        Err(ConnectError::Miss(m)) => eprintln!("miss after {el:?}: {m}"),
        Err(ConnectError::Fatal(e)) => panic!("Fatal({e:?}) after {el:?}"),
        Ok(_) => panic!("connected"),
    }
}

#[cfg(unix)]
#[test]
fn rv_down_while_all_16_slots_are_busy_forgets_a_daemon_that_is_still_running() {
    let f = start();
    let path = sock_dir("busy").join("s");
    let l = std::os::unix::net::UnixListener::bind(&path).unwrap();
    f.dev
        .socks
        .lock()
        .unwrap()
        .insert(NAME.into(), path.clone());
    std::thread::spawn(move || {
        let _ = adb2_agent::listen::run(l, daemon_cfg(SECRET, sha(BIN)), move || {
            Box::new(Be(sha(BIN), false))
        });
    });
    std::thread::sleep(Duration::from_millis(100));
    // 16 open connections (e.g. 16 `serve` sessions or slow peers)
    let mut held = Vec::new();
    for _ in 0..16 {
        let mut c = std::os::unix::net::UnixStream::connect(&path).unwrap();
        let mut g = [0u8; 22];
        c.read_exact(&mut g).unwrap();
        held.push(c);
    }
    let st = state_with(&record(NAME, &hexs(&sha(BIN))));
    let r = adb2_core::agent::resident::stop(&Server::new(f.addr), &sel(), "fake", &st, dl());
    let record_kept = st.load("fake").is_some();
    drop(held);
    std::thread::sleep(Duration::from_millis(1200)); // connections' handshake timeouts pass
    let alive = std::os::unix::net::UnixStream::connect(&path).is_ok();
    eprintln!("stop() = {r:?}; record kept = {record_kept}; daemon still accepting = {alive}");
    assert!(
        record_kept || !alive,
        "the host forgot a daemon that is still running (no way to `down` it now)"
    );
}

#[cfg(unix)]
#[test]
fn a_fresh_state_dir_and_its_files_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let d = sock_dir("fresh").join("nested").join("adb2");
    let st = StateDir::at(&d);
    st.store(&record(NAME, &hexs(&sha(BIN)))).unwrap();
    st.lock_start("fake", Duration::from_secs(30));
    let _ = st.secret().unwrap();
    let mut seen = 0;
    for e in std::fs::read_dir(&d).unwrap() {
        let e = e.unwrap();
        let m = e.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(m & 0o077, 0, "{} is {m:o}", e.file_name().to_string_lossy());
        seen += 1;
    }
    assert!(
        seen >= 3,
        "expected a record, a lock and a secret, saw {seen}"
    );
    assert_eq!(
        std::fs::metadata(&d).unwrap().permissions().mode() & 0o777,
        0o700
    );
}

#[cfg(unix)]
#[test]
fn parallel_starts_leave_exactly_one_daemon_and_one_says_started() {
    let f = start();
    let dir = sock_dir("par");
    let started: Vec<bool> = (0..6)
        .map(|_| {
            let (addr, dir) = (f.addr, dir.clone());
            std::thread::spawn(move || {
                adb2_core::agent::resident::start_exclusive(
                    &Server::new(addr),
                    &sel(),
                    "fake",
                    &StateDir::at(dir),
                    &bin_for,
                    &bin_stat,
                    Deadline::after(Duration::from_secs(10)),
                    None,
                )
                .unwrap()
                .1
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|h| h.join().unwrap())
        .collect();
    let daemons = device_log(&f)
        .iter()
        .filter(|l| *l == "daemon:started")
        .count();
    assert_eq!(
        (daemons, started.iter().filter(|s| **s).count()),
        (1, 1),
        "{started:?}"
    );
}

#[cfg(unix)]
#[test]
fn down_while_the_device_is_offline_keeps_the_record() {
    let addr = failing_server("device offline");
    let st = state_with(&record(NAME, &hexs(&sha(BIN))));
    let r = adb2_core::agent::resident::stop(&Server::new(addr), &sel(), "fake", &st, dl());
    assert!(st.load("fake").is_some() && r.is_err(), "stop() = {r:?}");
}

#[cfg(unix)]
#[test]
fn down_with_no_adb_server_keeps_the_record() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    drop(l);
    let st = state_with(&record(NAME, &hexs(&sha(BIN))));
    let r = adb2_core::agent::resident::stop(&Server::new(addr), &sel(), "fake", &st, dl());
    assert!(st.load("fake").is_some() && r.is_err(), "stop() = {r:?}");
}

#[cfg(unix)]
fn failing_server(msg: &'static str) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut s) = c else { break };
            std::thread::spawn(move || {
                if let Some(req) = read_request(&mut s) {
                    if req == "host:version" {
                        let _ = s.write_all(b"OKAY00040029");
                    } else {
                        let _ = s.write_all(format!("FAIL{:04x}{msg}", msg.len()).as_bytes());
                    }
                }
            });
        }
    });
    addr
}

#[cfg(unix)]
#[test]
fn a_symlinked_state_dir_is_refused_and_its_target_left_alone() {
    use std::os::unix::fs::PermissionsExt;
    let target = sock_dir("lnk-target");
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).unwrap();
    let link = sock_dir("lnk").join("adb2");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let r = StateDir::at(&link).store(&record(NAME, &hexs(&sha(BIN))));
    assert!(r.is_err(), "{r:?}");
    assert_eq!(
        std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o755
    );
    assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn down_when_adbd_fails_the_socket_open_for_a_lost_transport_keeps_the_record() {
    // only "closed" (sockets.cpp:635) means nothing listens; "device offline (transport offline)"
    // (sockets.cpp:946) is a transport loss and proves nothing about the daemon
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut s) = c else { break };
            std::thread::spawn(move || {
                while let Some(req) = read_request(&mut s) {
                    if req == "host:version" {
                        let _ = s.write_all(b"OKAY00040029");
                        return;
                    } else if req.starts_with("host:tport:") {
                        let _ = s.write_all(b"OKAY\x01\0\0\0\0\0\0\0");
                    } else {
                        let m = "device offline (transport offline)";
                        let _ = s.write_all(format!("FAIL{:04x}{m}", m.len()).as_bytes());
                        return;
                    }
                }
            });
        }
    });
    let st = state_with(&record(NAME, &hexs(&sha(BIN))));
    let r = adb2_core::agent::resident::stop(&Server::new(addr), &sel(), "fake", &st, dl());
    assert!(st.load("fake").is_some() && r.is_err(), "stop() = {r:?}");
}

#[cfg(unix)]
#[test]
fn a_bounded_start_gives_up_on_a_held_lock_quickly_and_starts_nothing() {
    let f = start();
    let st = StateDir::at(sock_dir("bound"));
    let _held = st.start_guard("fake", dl()).unwrap();
    let t = std::time::Instant::now();
    let r = adb2_core::agent::resident::start_bounded(
        &Server::new(f.addr),
        &sel(),
        "fake",
        &st,
        &bin_for,
        &bin_stat,
        Deadline::after(Duration::from_secs(10)),
        None,
        Some(Duration::from_millis(100)),
    );
    assert!(
        matches!(&r, Err(AgentError::Protocol(m)) if m.contains("in progress")),
        "{r:?}"
    );
    assert!(t.elapsed() < Duration::from_secs(2));
    assert!(!device_log(&f).iter().any(|l| l == "daemon:started"));
}

#[cfg(unix)]
#[test]
fn a_hung_mark_expires_and_is_cleared_by_a_store_or_a_remove() {
    let st = StateDir::at(sock_dir("state"));
    let w = Duration::from_secs(30);
    assert!(!st.hung_within("S", w));
    st.mark_hung("S");
    assert!(st.hung_within("S", w));
    assert!(
        !st.hung_within("S", Duration::ZERO),
        "older than the window"
    );
    assert!(!st.hung_within("T", w), "per serial");
    st.clear_hung("S");
    assert!(!st.hung_within("S", w));
    st.mark_hung("S");
    st.remove("S");
    assert!(!st.hung_within("S", w));
}

#[cfg(unix)]
#[test]
fn try_start_guard_does_not_wait_for_a_start_in_progress() {
    let st = StateDir::at(sock_dir("state"));
    let held = st
        .start_guard("S", Deadline::after(Duration::from_secs(1)))
        .unwrap();
    assert!(st.try_start_guard("S").is_none());
    drop(held);
    assert!(st.try_start_guard("S").is_some());
}
