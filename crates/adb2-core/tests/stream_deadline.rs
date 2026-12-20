//! A `Server::with_deadline` bounds the service streams too, not only the setup: a device that
//! sends some output and then goes silent ends the op with a timeout error at the deadline, and
//! the bytes that arrived are kept. Without a deadline the stream waits (stock's behaviour).

#[path = "fake_server.rs"]
mod fake_server;

use adb2_core::ops::{ExecOut, ExecOutRequest, Io, Op, Shell, ShellRequest};
use adb2_core::transport::{Deadline, Server};
use adb2_proto::smart::Selector;
use fake_server::*;
use std::time::{Duration, Instant};

const FEATURES_REQ: &[u8] = b"0022host-serial:emulator-5572:features";
const FEATURES_OK: &[u8] = b"OKAY0015shell_v2,cmd,stat_v2,abb";
const TPORT_REQ: &[u8] = b"001fhost:tport:serial:emulator-5572";
const TPORT_OK: &[u8] = b"OKAY\x01\0\0\0\0\0\0\0";
const CLOSE: &[u8] = b"\x04\0\0\0\0";

fn sel() -> Selector {
    Selector::Serial("emulator-5572".into())
}

/// The elapsed time must be the deadline's, give or take scheduler slack: not early, not never.
fn ends_at(deadline: Duration, started: Instant) {
    let took = started.elapsed();
    assert!(took >= deadline * 3 / 4, "ended early: {took:?}");
    assert!(
        took < deadline + Duration::from_secs(1),
        "ended late: {took:?}"
    );
}

#[test]
fn a_stalled_shell_stream_ends_at_the_deadline_with_the_partial_output() {
    let f = Fake::start_v(vec![
        vec![expect(FEATURES_REQ), send(FEATURES_OK)],
        vec![
            expect(TPORT_REQ),
            send(TPORT_OK),
            expect(b"0016shell,v2,raw:sleep 30 "),
            send(b"OKAY"),
            expect(CLOSE),
            send(b"\x01\x05\0\0\0part\n"),
            Step::Sleep(3000),
        ],
    ]);
    let d = Duration::from_millis(500);
    let t = Instant::now();
    let server = Server::new(f.addr).with_deadline(Deadline::after(d));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let r = Shell::run(
        &server,
        &ShellRequest {
            selector: sel(),
            term: None,
            command: "sleep 30 ".into(),
            stop_on_write_error: false,
        },
        Io {
            stdin: None,
            out: &mut out,
            err: &mut err,
        },
    );
    let e = r.expect_err("a stalled stream is not a command result");
    assert!(e.is_timeout(), "{e:?}");
    assert!(e.command_may_have_started(), "{e:?}");
    assert_eq!(out, b"part\n");
    ends_at(d, t);
    assert_eq!(
        *f.errors.lock().unwrap(),
        Vec::<String>::new(),
        "the fake saw other bytes"
    );
}

#[test]
fn a_stalled_exec_stream_ends_at_the_deadline_with_the_partial_output() {
    let f = Fake::start_v(vec![vec![
        expect(TPORT_REQ),
        send(TPORT_OK),
        expect(b"000dexec:sleep 30"),
        send(b"OKAY"),
        send(b"partial"),
        Step::Sleep(3000),
    ]]);
    let d = Duration::from_millis(500);
    let t = Instant::now();
    let server = Server::new(f.addr).with_deadline(Deadline::after(d));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let r = ExecOut::run(
        &server,
        &ExecOutRequest {
            selector: sel(),
            service: "exec:sleep 30".into(),
            stop_on_write_error: false,
        },
        Io {
            stdin: None,
            out: &mut out,
            err: &mut err,
        },
    );
    let e = r.expect_err("a stalled stream is not a clean end");
    assert!(e.is_timeout(), "{e:?}");
    assert!(e.command_may_have_started(), "{e:?}");
    assert_eq!(out, b"partial");
    ends_at(d, t);
    assert_eq!(
        *f.errors.lock().unwrap(),
        Vec::<String>::new(),
        "the fake saw other bytes"
    );
}

// ---- a reset after the data must not turn a readable stream into an error -----------------------
// On macOS `setsockopt(SO_RCVTIMEO)` fails with EINVAL once the peer's RST has arrived. The slow
// writer keeps the client busy while the RST lands, so the next timeout re-arm runs on a dead socket.

/// A sink that takes `ms` per write.
#[cfg(unix)]
struct Slow(Vec<u8>, u64);
#[cfg(unix)]
impl std::io::Write for Slow {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        std::thread::sleep(Duration::from_millis(self.1));
        self.0.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(unix)]
#[test]
fn a_reset_after_the_exit_packet_keeps_the_exit_code() {
    let f = Fake::start_v(vec![
        vec![expect(FEATURES_REQ), send(FEATURES_OK)],
        vec![
            expect(TPORT_REQ),
            send(TPORT_OK),
            expect(&b"0011shell,v2,raw:exit 3"[..]),
            send(b"OKAY"),
            expect(CLOSE),
            send(b"\x01\x03\0\0\0hi\n\x03\x01\0\0\0\x03"),
            Step::Sleep(60),
            Step::Reset,
        ],
    ]);
    let server = Server::new(f.addr).with_deadline(Deadline::after(Duration::from_secs(20)));
    let mut out = Slow(Vec::new(), 400);
    let mut err = Vec::new();
    let r = Shell::run(
        &server,
        &ShellRequest {
            selector: sel(),
            term: None,
            command: "exit 3".into(),
            stop_on_write_error: false,
        },
        Io {
            stdin: None,
            out: &mut out,
            err: &mut err,
        },
    )
    .expect("a stream that was read must not become an error");
    assert_eq!((r.exit_code, r.exit_seen), (3, true), "{r:?}");
    assert_eq!(out.0, b"hi\n");
}

#[cfg(unix)]
#[test]
fn a_reset_during_exec_output_is_a_cut_stream_never_a_clean_end() {
    let f = Fake::start_v(vec![vec![
        expect(TPORT_REQ),
        send(TPORT_OK),
        expect(&svc_exec()),
        send(b"OKAY"),
        send(&[b'A'; 4096]),
        Step::Sleep(60),
        Step::Reset,
    ]]);
    let server = Server::new(f.addr).with_deadline(Deadline::after(Duration::from_secs(20)));
    let mut out = Slow(Vec::new(), 400);
    let mut err = Vec::new();
    let r = ExecOut::run(
        &server,
        &ExecOutRequest {
            selector: sel(),
            service: "exec:cat".into(),
            stop_on_write_error: false,
        },
        Io {
            stdin: None,
            out: &mut out,
            err: &mut err,
        },
    );
    match r {
        Ok(r) => assert!(r.read_error.is_some(), "silent truncation: {r:?}"),
        Err(e) => assert!(e.command_may_have_started(), "{e:?}"),
    }
    assert_eq!(out.0.len(), 4096);
}

#[cfg(unix)]
fn svc_exec() -> Vec<u8> {
    b"0008exec:cat".to_vec()
}
