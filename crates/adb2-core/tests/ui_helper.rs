//! The UI helper client (`adb2_core::agent::ui_helper`) against a fake adbd whose
//! `localabstract:` service is the server half of the authenticated session
//! (`adb2_proto::auth::Server`, the same codec the Java helper is pinned to by shared vectors).
#![cfg(unix)]

use adb2_core::agent::ui_helper::{self, CallError, ConnectError, Jar, Miss, UiSession};
use adb2_core::transport::{Deadline, Server};
use adb2_proto::agent::{STATUS_ERR, STATUS_OK};
use adb2_proto::auth::{Server as AuthServer, ServerHello};
use adb2_proto::smart::Selector;
use adb2_proto::ui::*;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SECRET: [u8; 32] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31,
];
const JAR_SHA: [u8; 32] = [0xcc; 32];
/// A jar no fake helper runs.
const OUR_JAR: Jar = Jar {
    bytes: b"jar",
    sha256: [0x11; 32],
};
const XML: &[u8] =
    b"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?><hierarchy rotation=\"0\"/>";

#[derive(Clone, Copy)]
enum Mode {
    Normal,
    /// nothing listens on the name: adbd's `FAIL0006closed`
    Closed,
    /// a squatter that holds another secret
    OtherSecret,
    /// the helper of another jar
    OtherJar,
    /// our own helper exiting (release, TTL) after its greeting went out and the hello came in
    ExitsMidHandshake,
    /// our own helper closing its listener: the connection is accepted, then dropped unanswered
    DropsAtOnce,
    /// our own helper at its connection limit: the busy marker, then close
    Busy,
}

type Ops = Arc<Mutex<Vec<(u8, Vec<u8>)>>>;

struct Fake {
    addr: SocketAddr,
    log: Arc<Mutex<Vec<String>>>,
    /// op codes the helper received, in order
    ops: Ops,
}

fn read_req(s: &mut TcpStream) -> Option<String> {
    let mut len = [0u8; 4];
    s.read_exact(&mut len).ok()?;
    let n = usize::from_str_radix(std::str::from_utf8(&len).ok()?, 16).ok()?;
    let mut b = vec![0u8; n];
    s.read_exact(&mut b).ok()?;
    String::from_utf8(b).ok()
}

fn fake(mode: Mode) -> Fake {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let ops = Arc::new(Mutex::new(Vec::new()));
    let (log2, ops2) = (log.clone(), ops.clone());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { return };
            let (log, ops) = (log2.clone(), ops2.clone());
            std::thread::spawn(move || {
                let Some(first) = read_req(&mut s) else {
                    return;
                };
                log.lock().unwrap().push(first.clone());
                if first.starts_with("host:tport:") {
                    s.write_all(b"OKAY\x01\0\0\0\0\0\0\0").unwrap();
                } else {
                    return;
                }
                let Some(svc) = read_req(&mut s) else { return };
                log.lock().unwrap().push(svc.clone());
                if matches!(mode, Mode::Closed) {
                    s.write_all(b"FAIL0006closed").unwrap();
                    return;
                }
                s.write_all(b"OKAY").unwrap();
                helper(mode, &mut s, &ops);
            });
        }
    });
    Fake { addr, log, ops }
}

fn helper(mode: Mode, s: &mut TcpStream, ops: &Mutex<Vec<(u8, Vec<u8>)>>) {
    let secret = if matches!(mode, Mode::OtherSecret) {
        [9u8; 32]
    } else {
        SECRET
    };
    let sha = if matches!(mode, Mode::OtherJar) {
        [0xdd; 32]
    } else {
        JAR_SHA
    };
    let hello = ServerHello {
        version: 1,
        sha256: sha,
        boot_id: "boot-A".into(),
        abi: "ui-helper/1".into(),
    };
    let mut srv = AuthServer::new(secret, [7u8; 16], &hello);
    if matches!(mode, Mode::DropsAtOnce) {
        return;
    }
    if matches!(mode, Mode::Busy) {
        s.write_all(BUSY).unwrap();
        return;
    }
    s.write_all(&srv.greeting()).unwrap();
    let mut buf = [0u8; 4096];
    if matches!(mode, Mode::ExitsMidHandshake) {
        let _ = s.read(&mut buf);
        return;
    }
    let mut chan = loop {
        let n = s.read(&mut buf).unwrap_or(0);
        if n == 0 {
            return;
        }
        let mut out = Vec::new();
        match srv.feed(&buf[..n], &mut out) {
            Ok(Some(est)) => {
                s.write_all(&out).unwrap();
                break est.channel;
            }
            Ok(None) => {}
            Err(_) => return, // a bad proof is answered with silence
        }
    };
    loop {
        let n = s.read(&mut buf).unwrap_or(0);
        if n == 0 {
            return;
        }
        let mut reqs = Vec::new();
        if chan.feed(&buf[..n], |f| reqs.push(f)).is_err() {
            return;
        }
        for f in reqs {
            ops.lock().unwrap().push((f.kind, f.payload.clone()));
            let mut out = Vec::new();
            match (f.kind, parse_dump_request(&f.payload).map(|r| r.0)) {
                (OP_UI_DUMP, Some(1)) => chan
                    .seal(
                        STATUS_ERR,
                        f.id,
                        b"no_root\nthe active window has no root node",
                        &mut out,
                    )
                    .unwrap(),
                (OP_UI_DUMP, Some(2)) => chan
                    .seal(STATUS_ERR, f.id, b"not_idle\nno idle state", &mut out)
                    .unwrap(),
                // a helper of an older jar: the bare XML, no TTL in front
                (OP_UI_DUMP, Some(3)) => chan.seal(STATUS_OK, f.id, XML, &mut out).unwrap(),
                (OP_UI_DUMP, Some(_)) => {
                    // slot_ttl_ms = 90 000 (90 s), then the XML
                    let mut ok = vec![0x90, 0x5f, 0x01, 0x00];
                    ok.extend_from_slice(XML);
                    chan.seal(STATUS_OK, f.id, &ok, &mut out).unwrap()
                }
                (OP_UI_RELEASE, _) => chan.seal(STATUS_OK, f.id, &[], &mut out).unwrap(),
                _ => unreachable!("unexpected op"),
            }
            s.write_all(&out).unwrap();
        }
    }
}

fn connect(f: &Fake) -> Result<UiSession, ConnectError> {
    UiSession::connect(
        &Server::new(f.addr),
        &Selector::Serial("emulator-5576".into()),
        &SECRET,
        Deadline::after(Duration::from_secs(5)),
    )
}

fn dl() -> Deadline {
    Deadline::after(Duration::from_secs(5))
}

#[test]
fn the_socket_name_comes_from_the_secret_alone() {
    // python3 hmac, bench/probes/resident-agent/vectors.py (ui_name)
    assert_eq!(ui_helper::socket_name(&SECRET), "adb2-ui-80500c4669547a7b");
    assert_ne!(
        ui_helper::socket_name(&[9; 32]),
        ui_helper::socket_name(&SECRET)
    );
}

#[test]
fn a_warm_dump_is_one_localabstract_open_and_returns_the_helpers_bytes() {
    let f = fake(Mode::Normal);
    let mut s = connect(&f).unwrap();
    assert_eq!(s.dump(1000, None, dl()).unwrap(), XML);
    assert_eq!(s.dump(0, None, dl()).unwrap(), XML);
    assert_eq!(
        *f.log.lock().unwrap(),
        vec![
            "host:tport:serial:emulator-5576".to_string(),
            "localabstract:adb2-ui-80500c4669547a7b".to_string()
        ],
        "no other device service runs on a hit"
    );
    assert_eq!(
        *f.ops.lock().unwrap(),
        vec![
            (OP_UI_DUMP, 1000u32.to_le_bytes().to_vec()),
            (OP_UI_DUMP, 0u32.to_le_bytes().to_vec())
        ]
    );
    assert_eq!(s.jar_sha(), &JAR_SHA);
}

#[test]
fn a_helper_error_is_typed() {
    let f = fake(Mode::Normal);
    let mut s = connect(&f).unwrap();
    match s.dump(1, None, dl()) {
        Err(CallError::Ui(e)) => {
            assert_eq!(e.code, ERR_NO_ROOT);
            assert_eq!(e.message, "the active window has no root node");
        }
        other => panic!("{other:?}"),
    }
    // the session is still in step after an error reply
    match s.dump(2, None, dl()) {
        Err(CallError::Ui(e)) => assert_eq!(e.code, ERR_NOT_IDLE),
        other => panic!("{other:?}"),
    }
    assert_eq!(s.slot_ttl_ms(), None, "an error reply carries no TTL");
    assert_eq!(s.dump(1000, None, dl()).unwrap(), XML);
    assert_eq!(s.slot_ttl_ms(), Some(90_000), "the helper's own TTL");
}

#[test]
fn nothing_listening_is_a_miss_that_names_it() {
    let f = fake(Mode::Closed);
    match connect(&f) {
        Err(ConnectError::Miss(Miss::NoSocket(_))) => {}
        other => panic!("{:?}", other.map(|_| ())),
    }
}

#[test]
fn a_peer_with_another_secret_is_never_believed() {
    let f = fake(Mode::OtherSecret);
    // a helper that holds another secret rejects our proof and closes without a word, which looks
    // the same as a helper that is exiting: `Gone` (open() calls it a squatter only when a
    // freshly started helper keeps closing on us)
    match connect(&f) {
        Err(ConnectError::Miss(Miss::Gone(_))) => {}
        other => panic!("{:?}", other.map(|_| ())),
    }
    // the squatter heard the client hello and nothing else: no request was sealed
    assert!(f.ops.lock().unwrap().is_empty());
}

#[test]
fn release_is_sent_and_acknowledged() {
    let f = fake(Mode::Normal);
    let mut s = connect(&f).unwrap();
    s.release(dl()).unwrap();
    assert_eq!(*f.ops.lock().unwrap(), vec![(OP_UI_RELEASE, vec![])]);
}

#[test]
fn a_helper_of_another_jar_is_reported_so_the_caller_can_release_and_restart_it() {
    let f = fake(Mode::OtherJar);
    let s = connect(&f).unwrap();
    assert_eq!(s.jar_sha(), &[0xdd; 32]);
}

#[test]
fn the_start_output_is_read_as_listening_or_a_typed_error() {
    use ui_helper::StartOutput::*;
    // literal: stdout of the helper on an Android 17 emulator (2026-12-21)
    let ok = "adb2-ui listening adb2-spike-1 7d3a1e2c6b51bf46f2dcb5872720fee1feb2d849f0cab49de89a9b2b618ae854\n";
    assert_eq!(ui_helper::parse_start_output(ok), Listening);
    assert_eq!(
        ui_helper::parse_start_output("adb2-ui error in_use abstract name x is taken\n"),
        InUse
    );
    assert_eq!(ui_helper::parse_start_output("ROOT\n"), Root);
    assert_eq!(
        ui_helper::parse_start_output("UNSUPPORTED sdk=29\n"),
        Unsupported("sdk=29".into())
    );
    assert_eq!(
        ui_helper::parse_start_output("UNSUPPORTED no-uiautomator-jar\n"),
        Unsupported("no-uiautomator-jar".into())
    );
    assert_eq!(ui_helper::parse_start_output("JARMISSING\n"), JarMissing);
    assert!(matches!(ui_helper::parse_start_output(""), Failed(_)));
    assert!(matches!(
        ui_helper::parse_start_output("adb2-ui error connect boom\n"),
        Failed(m) if m.contains("boom")
    ));
}

#[test]
fn a_helper_that_exits_mid_handshake_is_gone_not_squatted() {
    let f = fake(Mode::ExitsMidHandshake);
    assert!(matches!(
        connect(&f),
        Err(ConnectError::Miss(Miss::Gone(_)))
    ));
}

#[test]
fn a_connection_dropped_before_the_greeting_is_gone_too() {
    let f = fake(Mode::DropsAtOnce);
    assert!(matches!(
        connect(&f),
        Err(ConnectError::Miss(Miss::Gone(_)))
    ));
}

#[test]
fn open_without_leave_to_start_reads_a_vanishing_helper_as_absent() {
    for mode in [Mode::ExitsMidHandshake, Mode::DropsAtOnce] {
        let f = fake(mode);
        let r = ui_helper::open(
            &Server::new(f.addr),
            &Selector::Serial("emulator-5576".into()),
            &SECRET,
            &OUR_JAR,
            false,
            None,
            dl(),
        );
        assert!(
            matches!(r, Err(ui_helper::OpenError::NoHelper)),
            "{:?}",
            r.err()
        );
    }
}

#[test]
fn releasing_a_helper_that_is_already_going_is_not_an_error() {
    let f = fake(Mode::DropsAtOnce);
    let r = ui_helper::release(
        &Server::new(f.addr),
        &Selector::Serial("emulator-5576".into()),
        &SECRET,
        dl(),
    );
    assert!(matches!(r, Ok(false)), "{r:?}");
}

#[test]
fn a_full_helper_is_busy_never_squatted_and_a_release_to_it_is_not_a_success() {
    let f = fake(Mode::Busy);
    assert!(matches!(connect(&f), Err(ConnectError::Miss(Miss::Busy))));
    let sel = Selector::Serial("emulator-5576".into());
    let r = ui_helper::release(&Server::new(f.addr), &sel, &SECRET, dl());
    assert!(
        matches!(r, Err(ConnectError::Miss(Miss::Busy))),
        "a release that did not happen must not read as released:false or true"
    );
    for start_ok in [false, true] {
        let r = ui_helper::open(
            &Server::new(f.addr),
            &sel,
            &SECRET,
            &OUR_JAR,
            start_ok,
            None,
            dl(),
        );
        assert!(
            matches!(r, Err(ui_helper::OpenError::Miss(Miss::Busy))),
            "start_ok={start_ok}: {:?}",
            r.err()
        );
    }
    // nothing but the marker was ever answered: no request was sealed
    assert!(f.ops.lock().unwrap().is_empty());
}

#[test]
fn the_ttl_travels_in_the_dump_request() {
    let f = fake(Mode::Normal);
    let mut s = connect(&f).unwrap();
    s.dump(1000, Some(600), dl()).unwrap();
    s.dump(1000, None, dl()).unwrap();
    let ops = f.ops.lock().unwrap();
    assert_eq!(ops[0].1, dump_payload_ttl(1000, 600).to_vec());
    assert_eq!(ops[1].1, dump_payload(1000).to_vec());
}

#[test]
fn an_error_after_an_ok_carries_no_ttl() {
    let f = fake(Mode::Normal);
    let mut s = connect(&f).unwrap();
    assert_eq!(s.dump(1000, None, dl()).unwrap(), XML);
    assert_eq!(s.slot_ttl_ms(), Some(90_000));
    match s.dump(2, Some(600), dl()) {
        Err(CallError::Ui(e)) => assert_eq!(e.code, ERR_NOT_IDLE),
        other => panic!("{other:?}"),
    }
    assert_eq!(s.slot_ttl_ms(), None, "an error reply carries no TTL");
}

#[test]
fn a_reply_in_the_old_format_is_an_error_never_xml_minus_four_bytes() {
    let f = fake(Mode::Normal);
    let mut s = connect(&f).unwrap();
    match s.dump(3, None, dl()) {
        Err(CallError::Agent(_)) => {}
        other => panic!("{other:?}"),
    }
    assert_eq!(s.slot_ttl_ms(), None);
}

#[test]
fn a_helper_of_a_jar_we_did_not_hash_is_not_ours_to_read() {
    let f = fake(Mode::Normal);
    let s = connect(&f).unwrap();
    assert!(!s.runs_jar(&OUR_JAR));
    assert!(s.runs_jar(&Jar {
        sha256: JAR_SHA,
        ..OUR_JAR
    }));
}

/// A device with no helper at first. `exec:` (the start script, whose stdin is the 32-byte
/// secret) answers "listening", and the helper socket then exists and serves `after`. Features
/// are empty, so the start runs over `exec:`.
fn fake_that_starts_a_helper(after: Mode) -> Fake {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let ops = Arc::new(Mutex::new(Vec::new()));
    let started = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (log2, ops2) = (log.clone(), ops.clone());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { return };
            let (log, ops, started) = (log2.clone(), ops2.clone(), started.clone());
            std::thread::spawn(move || {
                let Some(first) = read_req(&mut s) else {
                    return;
                };
                log.lock().unwrap().push(first.clone());
                if first.ends_with(":features") {
                    s.write_all(b"OKAY0000").unwrap();
                    return;
                }
                if first == "host:version" {
                    s.write_all(b"OKAY00040029").unwrap();
                    return;
                }
                if !first.starts_with("host:tport:") {
                    return;
                }
                s.write_all(b"OKAY\x01\0\0\0\0\0\0\0").unwrap();
                let Some(svc) = read_req(&mut s) else { return };
                log.lock().unwrap().push(svc.clone());
                if svc.starts_with("exec:") {
                    let mut secret = [0u8; 32];
                    s.write_all(b"OKAY").unwrap();
                    s.read_exact(&mut secret).unwrap();
                    started.store(true, std::sync::atomic::Ordering::SeqCst);
                    s.write_all(b"adb2-ui listening adb2-x 00\n").unwrap();
                    return;
                }
                if !started.load(std::sync::atomic::Ordering::SeqCst) {
                    s.write_all(b"FAIL0006closed").unwrap();
                    return;
                }
                s.write_all(b"OKAY").unwrap();
                helper(after, &mut s, &ops);
            });
        }
    });
    Fake { addr, log, ops }
}

#[test]
fn a_helper_that_answers_after_our_start_must_run_our_jar() {
    // a concurrent starter of another adb2 version under the same secret won the socket name:
    // what answers after our start is the OtherJar helper, and open() must not hand it out
    let f = fake_that_starts_a_helper(Mode::OtherJar);
    let r = ui_helper::open(
        &Server::new(f.addr),
        &Selector::Serial("emulator-5576".into()),
        &SECRET,
        &OUR_JAR,
        true,
        None,
        dl(),
    );
    assert!(
        matches!(&r, Err(ui_helper::OpenError::Miss(Miss::Version(_)))),
        "{:?} {:?}",
        r.err(),
        f.log.lock().unwrap()
    );
}
