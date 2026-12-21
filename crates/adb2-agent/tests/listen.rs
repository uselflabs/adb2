//! The resident listener (`adb2_agent::listen`) over filesystem unix sockets (macOS has no abstract
//! namespace; the abstract bind is a thin wrapper checked on the emulator).
#![cfg(unix)]

use adb2_agent::listen::{self, Config};
use adb2_agent::{Backend, ExecFail, Sink};
use adb2_proto::agent::*;
use adb2_proto::auth::{Channel, Client, ServerHello};
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

struct Be;
impl Backend for Be {
    fn abi(&self) -> &str {
        "test"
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

fn hello() -> ServerHello {
    ServerHello {
        version: PROTOCOL_VERSION,
        sha256: [7; 32],
        boot_id: "boot-1".into(),
        abi: "test".into(),
    }
}

fn tmp(name: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "adb2-listen-{}-{}-{name}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cfg(secret: [u8; 32], ttl: Duration) -> Config {
    Config {
        secret,
        ttl,
        handshake_timeout: Duration::from_millis(500),
        allowed_uids: vec![unsafe { libc::geteuid() }],
        hello: hello(),
    }
}

/// Spawn `listen::run` on a fresh socket path; the handle ends when run() returns.
fn spawn(c: Config) -> (PathBuf, std::thread::JoinHandle<std::io::Result<()>>) {
    let path = tmp("sock").join("s");
    let l = UnixListener::bind(&path).unwrap();
    let h = std::thread::spawn(move || listen::run(l, c, || Box::new(Be)));
    (path, h)
}

/// Client side of the handshake with `secret`; returns the stream, the channel and the hello.
fn connect(path: &PathBuf, secret: [u8; 32]) -> Result<(UnixStream, Channel, ServerHello), String> {
    let mut s = UnixStream::connect(path).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut c = Client::new(secret, [5; 16]);
    let mut buf = [0u8; 256];
    let mut out = Vec::new();
    loop {
        let n = s.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("closed".into());
        }
        out.clear();
        let r = c.feed(&buf[..n], &mut out).map_err(|e| format!("{e:?}"))?;
        if !out.is_empty() {
            s.write_all(&out).unwrap();
        }
        if let Some((h, est)) = r {
            return Ok((s, est.channel, h));
        }
    }
}

fn call(s: &mut UnixStream, ch: &mut Channel, op: u8, id: u32, p: &[u8]) -> Frame {
    let mut w = Vec::new();
    ch.seal(op, id, p, &mut w).unwrap();
    s.write_all(&w).unwrap();
    let mut got = None;
    let mut buf = [0u8; 4096];
    while got.is_none() {
        let n = s.read(&mut buf).unwrap();
        assert!(n > 0, "closed before a response");
        ch.feed(&buf[..n], |f| got = Some(f)).unwrap();
    }
    got.unwrap()
}

const SECRET: [u8; 32] = [3; 32];

#[test]
fn a_client_with_the_secret_gets_the_hello_and_answers() {
    let (p, _h) = spawn(cfg(SECRET, Duration::from_secs(30)));
    let (mut s, mut ch, h) = connect(&p, SECRET).unwrap();
    assert_eq!(h, hello());
    let r = call(&mut s, &mut ch, OP_GETPROP, 1, b"ro.x");
    assert_eq!((r.kind, r.payload), (STATUS_OK, b"v-ro.x".to_vec()));
    let r = call(&mut s, &mut ch, OP_GETPROP, 2, b"ro.y");
    assert_eq!(r.payload, b"v-ro.y");
}

#[test]
fn a_bad_proof_gets_no_answer_and_a_closed_connection() {
    let (p, _h) = spawn(cfg(SECRET, Duration::from_secs(30)));
    let e = connect(&p, [9; 32]).unwrap_err();
    // the client stops at the server's proof it never receives: the stream just ends
    assert_eq!(e, "closed");
}

#[test]
fn a_peer_with_another_uid_is_dropped_before_the_greeting() {
    let mut c = cfg(SECRET, Duration::from_secs(30));
    c.allowed_uids = vec![unsafe { libc::geteuid() } + 1];
    let (p, _h) = spawn(c);
    let mut s = UnixStream::connect(&p).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut b = [0u8; 8];
    assert_eq!(s.read(&mut b).unwrap(), 0, "no greeting for a refused uid");
}

#[test]
fn a_silent_peer_is_dropped_after_the_handshake_timeout() {
    let (p, _h) = spawn(cfg(SECRET, Duration::from_secs(30)));
    let mut s = UnixStream::connect(&p).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut b = [0u8; 64];
    assert_eq!(s.read(&mut b).unwrap(), 22); // greeting
    let t = Instant::now();
    assert_eq!(s.read(&mut b).unwrap(), 0);
    assert!(t.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_tampered_frame_ends_the_session() {
    let (p, _h) = spawn(cfg(SECRET, Duration::from_secs(30)));
    let (mut s, mut ch, _) = connect(&p, SECRET).unwrap();
    let mut w = Vec::new();
    ch.seal(OP_GETPROP, 1, b"ro.x", &mut w).unwrap();
    let n = w.len();
    w[n - 1] ^= 1;
    s.write_all(&w).unwrap();
    let mut b = [0u8; 64];
    assert_eq!(s.read(&mut b).unwrap(), 0, "no answer to a forged frame");
}

#[test]
fn two_hosts_two_listeners_each_answers_only_its_own_secret() {
    let (pa, _a) = spawn(cfg([1; 32], Duration::from_secs(30)));
    let (pb, _b) = spawn(cfg([2; 32], Duration::from_secs(30)));
    assert!(connect(&pa, [1; 32]).is_ok());
    assert!(connect(&pb, [2; 32]).is_ok());
    assert!(connect(&pa, [2; 32]).is_err());
    assert!(connect(&pb, [1; 32]).is_err());
}

#[test]
fn the_daemon_exits_after_the_idle_ttl() {
    let t = Instant::now();
    let (_p, h) = spawn(cfg(SECRET, Duration::from_millis(400)));
    h.join().unwrap().unwrap();
    let e = t.elapsed();
    assert!(
        e >= Duration::from_millis(400) && e < Duration::from_secs(3),
        "{e:?}"
    );
}

#[test]
fn activity_extends_the_ttl_and_an_open_connection_keeps_it_alive() {
    let (p, h) = spawn(cfg(SECRET, Duration::from_millis(600)));
    let (mut s, mut ch, _) = connect(&p, SECRET).unwrap();
    // 1.2 s of keep-alive requests, each inside the TTL
    for i in 0..4 {
        std::thread::sleep(Duration::from_millis(300));
        call(&mut s, &mut ch, OP_ECHO, i, b"x");
    }
    assert!(!h.is_finished(), "alive while used");
    // an idle but open connection also counts: the daemon does not pull the rug
    std::thread::sleep(Duration::from_millis(900));
    assert!(!h.is_finished(), "alive while a connection is open");
    drop(s);
    h.join().unwrap().unwrap();
}

#[test]
fn an_authenticated_shutdown_stops_the_daemon_and_an_unauthenticated_one_cannot() {
    let (p, h) = spawn(cfg(SECRET, Duration::from_secs(60)));
    assert!(connect(&p, [8; 32]).is_err());
    assert!(!h.is_finished());
    let (mut s, mut ch, _) = connect(&p, SECRET).unwrap();
    let r = call(&mut s, &mut ch, OP_SHUTDOWN, 1, b"");
    assert_eq!(r.kind, STATUS_OK);
    h.join().unwrap().unwrap();
}

#[test]
fn the_secret_file_must_be_exactly_32_bytes_0600_and_ours() {
    let d = tmp("secret");
    let f = d.join("secret");
    std::fs::write(&f, [4u8; 32]).unwrap();
    for (mode, ok) in [
        (0o600, true),
        (0o400, true),
        (0o640, false),
        (0o604, false),
        (0o666, false),
    ] {
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(mode)).unwrap();
        let r = listen::read_secret(&f);
        assert_eq!(r.is_ok(), ok, "mode {mode:o}: {r:?}");
    }
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(listen::read_secret(&f).unwrap(), [4u8; 32]);
    std::fs::write(&f, [4u8; 31]).unwrap();
    assert!(listen::read_secret(&f).is_err(), "short file");
    let link = d.join("link");
    std::fs::write(&f, [4u8; 32]).unwrap();
    std::os::unix::fs::symlink(&f, &link).unwrap();
    assert!(
        listen::read_secret(&link).is_err(),
        "a symlink is not trusted"
    );
    assert!(listen::read_secret(&d.join("nope")).is_err());
}

#[test]
fn the_socket_name_carries_the_version_so_an_upgrade_gets_a_new_name() {
    let a = listen::socket_name(&[0xab; 32], [1; 8]);
    assert_eq!(a, "adb2-abababababab-0101010101010101");
    let b = listen::socket_name(&[0xcd; 32], [1; 8]);
    assert_ne!(a, b);
    assert!(b.starts_with("adb2-cdcdcdcdcdcd-"));
}

// ---- reviewer repros ----

#[test]
fn trickling_peers_are_cut_by_the_total_handshake_deadline_and_do_not_hold_the_ttl() {
    // handshake_timeout 500 ms is a per-read timeout: one byte every 300 ms keeps a connection in
    // the handshake for 48 * 300 ms = 14 s. 16 of them lock out the real client and hold the TTL.
    let (p, h) = spawn(cfg(SECRET, Duration::from_millis(800)));
    let mut hogs = Vec::new();
    for _ in 0..16 {
        let mut s = UnixStream::connect(&p).unwrap();
        let mut g = [0u8; 22];
        s.read_exact(&mut g).unwrap();
        hogs.push(s);
    }
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let st2 = stop.clone();
    let t = std::thread::spawn(move || {
        let mut i = 0;
        while !st2.load(Ordering::Relaxed) && i < 40 {
            for s in &mut hogs {
                let _ = s.write_all(&[0]);
            }
            std::thread::sleep(Duration::from_millis(300));
            i += 1;
        }
    });
    std::thread::sleep(Duration::from_millis(2500)); // > 4x handshake_timeout, > 3x TTL
    let ttl_held = !h.is_finished();
    stop.store(true, Ordering::Relaxed);
    t.join().unwrap();
    assert!(
        !ttl_held,
        "16 unauthenticated trickling peers kept the daemon up past its 800 ms TTL"
    );
}

#[test]
fn a_client_that_disconnects_during_a_silent_exec_hangs_it_up() {
    use adb2_agent::sys::Sys;
    let path = tmp("sock").join("s");
    let l = UnixListener::bind(&path).unwrap();
    let marker = tmp("mark").join("done");
    let c = cfg(SECRET, Duration::from_millis(500));
    let h = std::thread::spawn(move || listen::run(l, c, || Box::new(Sys::new())));
    let (mut s, mut ch, _) = connect(&path, SECRET).unwrap();
    let mut argv = Vec::new();
    let script = format!("sleep 3; touch {}", marker.display());
    encode_argv(&["/bin/sh", "-c", &script], &mut argv);
    let mut w = Vec::new();
    ch.seal(OP_EXEC, 1, &argv, &mut w).unwrap();
    s.write_all(&w).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    drop(s); // host gave up (timeout / Ctrl-C / serve exited)
    let t = Instant::now();
    h.join().unwrap().unwrap();
    let exited_after = t.elapsed();
    let ran_on = marker.exists();
    assert!(
        exited_after < Duration::from_millis(1500) && !ran_on,
        "daemon exited {exited_after:?} after the client left (TTL 500 ms); orphaned command completed = {ran_on}"
    );
}

#[test]
fn commands_run_by_the_daemon_start_with_default_signal_dispositions() {
    // listen.rs:145 (daemonize) does signal(SIGHUP, SIG_IGN) in the process that becomes the
    // daemon; Sys::exec spawns with std::process::Command, which does not reset it.
    unsafe { libc::signal(libc::SIGHUP, libc::SIG_IGN) };
    let mut out = Vec::new();
    let mut sink = |_k: u8, d: &[u8]| -> std::io::Result<()> {
        out.extend_from_slice(d);
        Ok(())
    };
    let mut b = adb2_agent::sys::Sys::new();
    let argv: Vec<Vec<u8>> = ["/bin/sh", "-c", "kill -HUP $$; echo survived-SIGHUP"]
        .iter()
        .map(|s| s.as_bytes().to_vec())
        .collect();
    let code = b.exec(&argv, &mut sink).ok();
    let text = String::from_utf8_lossy(&out).into_owned();
    // stock `adb shell` / the exec: agent: the shell dies of SIGHUP (exit 129) and prints nothing
    assert_eq!(
        (code, text.as_str()),
        (Some(129), ""),
        "child of the daemon ignores SIGHUP"
    );
}

#[test]
fn a_client_that_leaves_a_noisy_command_releases_the_connection() {
    // `yes` fills the bounded channel; the pumps only wake once the receiver is dropped, so the
    // receiver must go before the pumps are joined (a deadlock hung CI on Linux)
    use adb2_agent::sys::Sys;
    let path = tmp("sock").join("s");
    let l = UnixListener::bind(&path).unwrap();
    let c = cfg(SECRET, Duration::from_millis(500));
    let h = std::thread::spawn(move || listen::run(l, c, || Box::new(Sys::new())));
    let (mut s, mut ch, _) = connect(&path, SECRET).unwrap();
    let mut argv = Vec::new();
    encode_argv(&["/bin/sh", "-c", "yes"], &mut argv);
    let mut w = Vec::new();
    ch.seal(OP_EXEC, 1, &argv, &mut w).unwrap();
    s.write_all(&w).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    drop(s);
    let t = Instant::now();
    while !h.is_finished() && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let el = t.elapsed();
    assert!(
        el < Duration::from_millis(1500),
        "daemon (TTL 500 ms) exited only {el:?} after the client left a noisy command"
    );
}
