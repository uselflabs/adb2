#![cfg(unix)]
//! A device that keeps reading stdin slowly is making progress (#124, review N1): the idle timer
//! must see partial writes, not only whole STDIN packets. Not on the scripted fake: it needs a
//! reader that drains 2 KiB per 100 ms (20 KiB/s) while the host has far more queued than the
//! socket holds.
//!
//! What the host can observe depends on the OS and the buffer sizes. Measured with this drain and
//! a 4 KiB receive buffer: on macOS loopback the kernel accepted new bytes about 3 s after the
//! initial fill and then every 5.0-5.1 s [M]; on the Android emulator's Linux 6.12 every 0.2 s [M].
//! With default buffers on that Linux kernel the first acceptance came 16 s in [M]. The 7 s limit
//! is above the macOS gap, and below the time a 64 KiB packet needs to be accepted whole, so the
//! test fails without per-write progress and passes with it.

use adb2_core::ops::{Io, Op, Shell, ShellRequest};
use adb2_core::transport::Server;
use adb2_proto::smart::Selector;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

fn read_n(s: &mut std::net::TcpStream, n: usize) -> Vec<u8> {
    let mut b = vec![0; n];
    s.read_exact(&mut b).unwrap();
    b
}

/// `SO_RCVBUF` on the listener is inherited by the accepted sockets.
fn shrink_rcvbuf(l: &TcpListener) {
    use std::os::fd::AsRawFd;
    let v: libc::c_int = 4096;
    // SAFETY: a valid socket fd and a pointer to a c_int of the stated size.
    let rc = unsafe {
        libc::setsockopt(
            l.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_RCVBUF,
            std::ptr::from_ref(&v).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        )
    };
    assert_eq!(rc, 0);
}

#[test]
fn a_device_that_reads_stdin_slowly_is_not_idle() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    shrink_rcvbuf(&l);
    let fake = std::thread::spawn(move || {
        let (mut c, _) = l.accept().unwrap();
        let req = include_bytes!("../../../bench/probes/captures/c/conn1.c2s");
        assert_eq!(read_n(&mut c, req.len()), req);
        c.write_all(include_bytes!("../../../bench/probes/captures/c/conn1.s2c"))
            .unwrap();
        drop(c);
        let (mut c, _) = l.accept().unwrap();
        let req = b"0022host-serial:emulator-5572:features";
        assert_eq!(read_n(&mut c, req.len()), req);
        c.write_all(b"OKAY0015shell_v2,cmd,stat_v2,abb").unwrap();
        drop(c);
        let (mut c, _) = l.accept().unwrap();
        let req = b"001fhost:tport:serial:emulator-5572";
        assert_eq!(read_n(&mut c, req.len()), req);
        c.write_all(b"OKAY\x01\0\0\0\0\0\0\0").unwrap();
        let len =
            usize::from_str_radix(std::str::from_utf8(&read_n(&mut c, 4)).unwrap(), 16).unwrap();
        read_n(&mut c, len);
        c.write_all(b"OKAY").unwrap();
        let mut buf = [0u8; 2048];
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(11) {
            std::thread::sleep(Duration::from_millis(100));
            if !matches!(c.read(&mut buf), Ok(n) if n > 0) {
                return;
            }
        }
        let _ = c.write_all(b"\x03\x01\0\0\0\0");
    });
    let server = Server::new(addr).with_idle_timeout(Duration::from_secs(7));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let r = Shell::run(
        &server,
        &ShellRequest {
            selector: Selector::Serial("emulator-5572".into()),
            term: None,
            command: "while read l; do sleep 1; done".into(),
            stop_on_write_error: false,
        },
        Io {
            stdin: Some(Box::new(std::io::Cursor::new(vec![b'x'; 4 << 20]))),
            out: &mut out,
            err: &mut err,
        },
    );
    let _ = fake.join();
    let r = r.expect("the device read stdin every 100 ms: not idle");
    assert_eq!(r.exit_code, 0);
}
