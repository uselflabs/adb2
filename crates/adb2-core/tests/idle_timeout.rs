//! `Server::with_idle_timeout` (#124): a no-progress timer on open streams, re-armed on every read.
//! A stream that goes silent ends with a typed idle timeout carrying `idle_ms` and the bytes that
//! arrived; a stream that keeps trickling data is never cut; the whole-run deadline still wins
//! when it is sooner.

#[path = "fake_server.rs"]
mod fake_server;

use adb2_core::ops::{ExecOut, ExecOutRequest, Io, Op, Shell, ShellRequest};
use adb2_core::transport::{Deadline, IdleTimeout, Server};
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

fn exec_script(tail: Vec<Step>) -> Vec<Vec<Step>> {
    let mut s = vec![
        expect(TPORT_REQ),
        send(TPORT_OK),
        expect(b"000dexec:sleep 30"),
        send(b"OKAY"),
    ];
    s.extend(tail);
    vec![s]
}

fn run_exec(server: &Server) -> (Result<(), adb2_core::transport::Error>, Vec<u8>) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let r = ExecOut::run(
        server,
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
    (r.map(|_| ()), out)
}

#[test]
fn a_silent_exec_stream_ends_at_the_idle_timeout_with_idle_ms_and_bytes() {
    let f = Fake::start_v(exec_script(vec![send(b"partial"), Step::Sleep(3000)]));
    let idle = Duration::from_millis(400);
    let t = Instant::now();
    let server = Server::new(f.addr).with_idle_timeout(idle);
    let (r, out) = run_exec(&server);
    let e = r.expect_err("a stalled stream is not a clean end");
    assert!(e.is_timeout(), "{e:?}");
    assert!(e.command_may_have_started(), "{e:?}");
    assert_eq!(
        e.idle_timeout(),
        Some(IdleTimeout {
            idle_ms: 400,
            bytes_received: 7
        })
    );
    assert_eq!(out, b"partial");
    let took = t.elapsed();
    assert!(
        took >= idle * 3 / 4 && took < Duration::from_secs(2),
        "{took:?}"
    );
}

#[test]
fn a_trickling_exec_stream_is_never_idle() {
    // five bytes, 250 ms apart: 1.25 s in all, each gap under the 600 ms idle limit
    let mut tail = Vec::new();
    for _ in 0..5 {
        tail.push(send(b"x"));
        tail.push(Step::Sleep(250));
    }
    let f = Fake::start_v(exec_script(tail));
    let server = Server::new(f.addr).with_idle_timeout(Duration::from_millis(600));
    let (r, out) = run_exec(&server);
    r.expect("progress re-arms the timer");
    assert_eq!(out, b"xxxxx");
}

#[test]
fn the_whole_run_deadline_still_wins_when_it_is_sooner() {
    let f = Fake::start_v(exec_script(vec![send(b"p"), Step::Sleep(3000)]));
    let server = Server::new(f.addr)
        .with_deadline(Deadline::after(Duration::from_millis(300)))
        .with_idle_timeout(Duration::from_secs(30));
    let (r, _) = run_exec(&server);
    let e = r.expect_err("deadline");
    assert!(e.is_timeout(), "{e:?}");
    assert_eq!(e.idle_timeout(), None, "the budget, not the idle timer");
}

#[test]
fn a_silent_shell_stream_ends_at_the_idle_timeout_with_idle_ms_and_bytes() {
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
    let server = Server::new(f.addr).with_idle_timeout(Duration::from_millis(400));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let e = Shell::run(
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
    )
    .expect_err("a stalled stream is not a command result");
    assert!(e.is_timeout() && e.command_may_have_started(), "{e:?}");
    // decoded payload (what reached `out`/`err`), not raw packet bytes: "part\n" is 5, the packet 10
    assert_eq!(
        e.idle_timeout(),
        Some(IdleTimeout {
            idle_ms: 400,
            bytes_received: 5
        })
    );
    assert_eq!(out, b"part\n");
}

/// A stdin that yields one byte every 300 ms, five times, then EOF.
struct Trickle(u8);
impl std::io::Read for Trickle {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        if self.0 == 0 {
            return Ok(0);
        }
        self.0 -= 1;
        std::thread::sleep(Duration::from_millis(300));
        b[0] = b'a';
        Ok(1)
    }
}

#[test]
fn stdin_that_keeps_flowing_is_progress_even_when_the_device_is_silent() {
    // `cat > f`: the device prints nothing until stdin closes. 1.5 s of uploading, 600 ms limit.
    let mut s = vec![
        expect(TPORT_REQ),
        send(TPORT_OK),
        expect(b"001dshell,v2,raw:cat > /dev/null "),
        send(b"OKAY"),
    ];
    for _ in 0..5 {
        s.push(expect(b"\x00\x01\0\0\0a"));
    }
    s.extend([
        expect(CLOSE),
        send(b"\x01\x05\0\0\0done\n"),
        send(b"\x03\x01\0\0\0\0"),
    ]);
    let f = Fake::start_v(vec![vec![expect(FEATURES_REQ), send(FEATURES_OK)], s]);
    let server = Server::new(f.addr).with_idle_timeout(Duration::from_millis(600));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let r = Shell::run(
        &server,
        &ShellRequest {
            selector: sel(),
            term: None,
            command: "cat > /dev/null ".into(),
            stop_on_write_error: false,
        },
        Io {
            stdin: Some(Box::new(Trickle(5))),
            out: &mut out,
            err: &mut err,
        },
    )
    .expect("stdin progress re-arms the idle timer");
    assert_eq!(r.exit_code, 0);
    assert_eq!(out, b"done\n");
}
