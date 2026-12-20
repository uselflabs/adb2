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

fn within(limit: Duration, what: &str, f: impl FnOnce() -> Result<(), Error>) {
    let t = Instant::now();
    let e = f().expect_err(what);
    let took = t.elapsed();
    assert!(e.is_timeout(), "{what}: expected a timeout, got {e}");
    assert!(took < limit, "{what}: took {took:?}");
}

#[test]
fn every_setup_wait_stops_at_the_deadline() {
    let srv = Server::new(black_hole());
    let lim = Duration::from_millis(600);
    let dl = || Deadline::after(Duration::from_millis(200));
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
