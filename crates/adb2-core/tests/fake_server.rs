//! In-process scripted fake of the adb server's smart socket. Each accepted connection runs the
//! next script: a list of steps (expect bytes from the client, send bytes, pause, close).
#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

pub enum Step {
    /// The client must send exactly these bytes next.
    Expect(Vec<u8>),
    Send(Vec<u8>),
    /// Send each chunk in its own write with a short pause (partial reads on the client).
    Dribble(Vec<u8>, usize),
    Sleep(u64),
    /// Wait until the client closes its write side or the socket, reading and ignoring bytes.
    ReadToEof,
    /// The client must send nothing for this many milliseconds.
    ExpectSilence(u64),
    /// Abort the connection with a TCP RST (the peer's next read fails with ECONNRESET).
    #[cfg(unix)]
    Reset,
}

pub struct Fake {
    pub addr: SocketAddr,
    pub errors: Arc<Mutex<Vec<String>>>,
    handle: Option<JoinHandle<()>>,
}

impl Fake {
    pub fn start(scripts: Vec<Vec<Step>>) -> Fake {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let errors = Arc::new(Mutex::new(Vec::new()));
        let e2 = errors.clone();
        let handle = std::thread::spawn(move || {
            let mut conns = Vec::new();
            for (i, script) in scripts.into_iter().enumerate() {
                // Bounded accept: a client that never connects fails the test instead of hanging it.
                l.set_nonblocking(true).unwrap();
                let deadline = std::time::Instant::now() + Duration::from_secs(5);
                let mut s = loop {
                    match l.accept() {
                        Ok((s, _)) => break s,
                        Err(_) if std::time::Instant::now() < deadline => {
                            std::thread::sleep(Duration::from_millis(2))
                        }
                        Err(_) => {
                            e2.lock()
                                .unwrap()
                                .push(format!("conn{i}: client never connected"));
                            return;
                        }
                    }
                };
                s.set_nonblocking(false).unwrap();
                s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
                let e = e2.clone();
                conns.push(std::thread::spawn(move || {
                    for step in script {
                        match step {
                            Step::Expect(want) => {
                                let mut got = vec![0u8; want.len()];
                                if let Err(err) = s.read_exact(&mut got) {
                                    e.lock().unwrap().push(format!("conn{i}: read: {err}"));
                                    return;
                                }
                                if got != want {
                                    e.lock().unwrap().push(format!(
                                        "conn{i}: got {:?} want {:?}",
                                        String::from_utf8_lossy(&got),
                                        String::from_utf8_lossy(&want)
                                    ));
                                }
                            }
                            Step::Send(b) => {
                                let _ = s.write_all(&b);
                            }
                            Step::Dribble(b, n) => {
                                for c in b.chunks(n) {
                                    let _ = s.write_all(c);
                                    let _ = s.flush();
                                    std::thread::sleep(Duration::from_millis(2));
                                }
                            }
                            Step::Sleep(ms) => std::thread::sleep(Duration::from_millis(ms)),
                            Step::ExpectSilence(ms) => {
                                s.set_read_timeout(Some(Duration::from_millis(ms))).unwrap();
                                let mut b = [0u8; 256];
                                match s.read(&mut b) {
                                    Err(ref err)
                                        if matches!(
                                            err.kind(),
                                            std::io::ErrorKind::WouldBlock
                                                | std::io::ErrorKind::TimedOut
                                        ) => {}
                                    Ok(0) => {}
                                    other => e.lock().unwrap().push(format!(
                                        "conn{i}: client sent {other:?} during silence"
                                    )),
                                }
                                s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
                            }
                            #[cfg(unix)]
                            Step::Reset => {
                                use std::os::fd::AsRawFd;
                                let l = libc::linger {
                                    l_onoff: 1,
                                    l_linger: 0,
                                };
                                // SAFETY: valid fd, valid linger struct of the stated size.
                                unsafe {
                                    libc::setsockopt(
                                        s.as_raw_fd(),
                                        libc::SOL_SOCKET,
                                        libc::SO_LINGER,
                                        std::ptr::from_ref(&l).cast(),
                                        std::mem::size_of::<libc::linger>() as libc::socklen_t,
                                    );
                                }
                                return; // dropping the socket sends the RST (no FIN first)
                            }
                            Step::ReadToEof => {
                                let mut b = [0u8; 256];
                                while matches!(s.read(&mut b), Ok(n) if n > 0) {}
                            }
                        }
                    }
                }));
            }
            for c in conns {
                let _ = c.join();
            }
        });
        Fake {
            addr,
            errors,
            handle: Some(handle),
        }
    }

    /// Join the server and assert that every connection saw exactly the scripted client bytes.
    pub fn finish(mut self) {
        self.handle.take().unwrap().join().unwrap();
        let e = self.errors.lock().unwrap();
        assert!(e.is_empty(), "fake server saw: {e:?}");
    }
}

/// The `host:version` connection stock opens first (capture bench/probes/captures/c/conn1.*:
/// `000chost:version` answered `OKAY00040029`, version 41); the server then closes it.
pub fn version_conn() -> Vec<Step> {
    vec![
        Step::Expect(include_bytes!("../../../bench/probes/captures/c/conn1.c2s").to_vec()),
        Step::Send(include_bytes!("../../../bench/probes/captures/c/conn1.s2c").to_vec()),
    ]
}

impl Fake {
    /// Like [`Fake::start`] with the version check connection in front of `scripts`.
    pub fn start_v(scripts: Vec<Vec<Step>>) -> Fake {
        let mut all = vec![version_conn()];
        all.extend(scripts);
        Fake::start(all)
    }
}

pub fn expect(s: &[u8]) -> Step {
    Step::Expect(s.to_vec())
}
pub fn send(s: &[u8]) -> Step {
    Step::Send(s.to_vec())
}
