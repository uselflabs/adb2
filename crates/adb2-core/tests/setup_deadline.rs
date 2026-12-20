//! Setup waits honour the request deadline, and a stale server is reported as such. Fake servers
//! here are one-shot TCP listeners: a black hole (accepts, never answers) and a version liar.

use adb2_core::transport::{Deadline, Error, Server};
use adb2_proto::smart::Selector;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::time::{Duration, Instant};

/// Accepts connections and holds them open without ever replying.
fn black_hole() -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        let mut keep = Vec::new();
        for c in l.incoming().flatten() {
            keep.push(c);
        }
    });
    addr
}

/// Answers `host:version` with `reply` on every connection.
fn version_liar(reply: &'static [u8]) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut c in l.incoming().flatten() {
            let mut b = [0u8; 64];
            let _ = c.read(&mut b);
            let _ = c.write_all(reply);
        }
    });
    addr
}

/// The wait must end because the deadline did: not before it, and not later than the deadline plus
/// a second of scheduler slack. (A 5 s setup cap that ignored the deadline is what this catches.)
fn within(deadline: Duration, what: &str, f: impl FnOnce() -> Result<(), Error>) {
    let t = Instant::now();
    let e = f().expect_err(what);
    let took = t.elapsed();
    assert!(e.is_timeout(), "{what}: expected a timeout, got {e}");
    assert!(
        took >= deadline * 3 / 4,
        "{what}: gave up early after {took:?}"
    );
    assert!(
        took < deadline + Duration::from_secs(1),
        "{what}: took {took:?}"
    );
}

#[test]
fn every_setup_wait_stops_at_the_deadline() {
    let srv = Server::new(black_hole());
    let lim = Duration::from_millis(200);
    let dl = || Deadline::after(lim);
    within(lim, "check_version", || {
        srv.with_deadline(dl()).check_version()
    });
    within(lim, "open_raw", || {
        srv.with_deadline(dl())
            .open_raw(&Selector::Any, "exec:true", Duration::from_secs(5))
            .map(|_| ())
    });
    within(lim, "track_devices", || {
        srv.with_deadline(dl()).track_devices().map(|_| ())
    });
    within(lim, "devices_timeout", || {
        srv.with_deadline(dl())
            .devices_timeout(Duration::from_secs(5))
            .map(|_| ())
    });
}

#[test]
fn a_stale_server_names_both_versions() {
    // protocol version 0x28 = 40, ours is 0x29 = 41
    let srv = Server::new(version_liar(b"OKAY00040028"));
    for (what, e) in [
        ("check_version", srv.check_version().err().unwrap()),
        ("track_devices", srv.track_devices().err().unwrap()),
        (
            "devices_timeout",
            srv.devices_timeout(Duration::from_secs(1)).err().unwrap(),
        ),
    ] {
        assert!(matches!(e, Error::StaleServer(_)), "{what}: {e}");
        assert_eq!(
            e.to_string(),
            "adb server version 40 doesn't match this client (41)",
            "{what}"
        );
    }
}

/// A device-side fake that answers the first stages and then stalls. `stall_at`: "tport" (after
/// `host:version`, never answers the transport switch), "okay" (switches, never answers the
/// service request), "hello" (opens the service, then sends nothing).
fn staged(stall_at: &'static str) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        let mut keep = Vec::new();
        for mut c in l.incoming().flatten() {
            let mut buf = [0u8; 256];
            let n = c.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).into_owned();
            if req.contains("host:version") {
                let _ = c.write_all(b"OKAY00040029");
            } else if req.contains("host:tport:") {
                if stall_at != "tport" {
                    let _ = c.write_all(b"OKAY\x01\0\0\0\0\0\0\0");
                    // the service request follows on this connection
                    let n = c.read(&mut buf).unwrap_or(0);
                    if n > 0 && stall_at == "hello" {
                        let _ = c.write_all(b"OKAY");
                    }
                }
                keep.push(c);
            }
        }
    });
    addr
}

#[test]
fn a_stall_after_the_version_check_stops_at_the_deadline_at_every_stage() {
    let lim = Duration::from_millis(300);
    let dl = || Deadline::after(lim);
    for stage in ["tport", "okay"] {
        let srv = Server::new(staged(stage));
        within(lim, stage, || {
            srv.with_deadline(dl())
                .open_raw(&Selector::Any, "exec:true", Duration::from_secs(5))
                .map(|_| ())
        });
    }
    // service open, then no HELLO at all: the session start is bounded by the deadline too
    let srv = Server::new(staged("hello"));
    let t = Instant::now();
    let e = adb2_core::agent::AgentSession::start(
        &srv,
        &Selector::Any,
        "/data/local/tmp/adb2-agent-x",
        None,
        dl(),
    )
    .err()
    .expect("no HELLO");
    assert!(matches!(e, adb2_core::agent::AgentError::Timeout), "{e}");
    assert!(
        t.elapsed() < lim + Duration::from_secs(1),
        "{:?}",
        t.elapsed()
    );
}
