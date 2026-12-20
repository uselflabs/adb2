//! Resident device-side helper. `serve` is the request loop; `Backend` is what touches the OS, so
//! the loop is testable on the host.

use adb2_proto::agent::*;
use std::io::{Read, Write};

#[cfg(unix)]
pub mod sys;

/// Where an EXEC backend delivers output: `(KIND_STDOUT | KIND_STDERR, chunk)`. An error means the
/// client is gone and the backend must stop the child.
pub type Sink<'a> = dyn FnMut(u8, &[u8]) -> std::io::Result<()> + 'a;

pub enum ExecFail {
    /// The program could not be started: nothing ran.
    Spawn(String),
    /// The sink failed (client gone).
    Sink(std::io::Error),
}

/// OS access. Errors are messages for an ERR response.
pub trait Backend {
    fn abi(&self) -> &str;
    /// SHA-256 of the running executable, reported in HELLO.
    fn sha256(&self) -> [u8; 32];
    fn getprop(&mut self, name: &str) -> Result<Vec<u8>, String>;
    /// Run `argv`, delivering output in chunks of at most [`MAX_CHUNK`] bytes; returns the exit code.
    fn exec(&mut self, argv: &[Vec<u8>], sink: &mut Sink<'_>) -> Result<i32, ExecFail>;
    fn stat(&mut self, path: &str) -> Result<(u32, u64, i64), String>;
    fn read_file(&mut self, path: &str) -> Result<Vec<u8>, String>;
}

/// Response writer: batched replies in `buf`, streamed chunks written straight through after
/// flushing `buf` first so frame order is preserved.
struct Out<'w, W: Write> {
    w: &'w mut W,
    buf: Vec<u8>,
    io_err: Option<std::io::Error>,
}

impl<W: Write> Out<'_, W> {
    fn flush(&mut self) -> std::io::Result<()> {
        if !self.buf.is_empty() {
            self.w.write_all(&self.buf)?;
            self.buf.clear();
        }
        self.w.flush()
    }

    fn reply(&mut self, status: u8, id: u32, payload: &[u8]) {
        // A reply that cannot be framed is reported as an ERR (which always fits).
        if encode_frame(status, id, payload, &mut self.buf).is_err() {
            let msg = format!("response too large ({} bytes)", payload.len());
            encode_frame(STATUS_ERR, id, msg.as_bytes(), &mut self.buf).expect("short message");
        }
    }

    fn chunk(&mut self, kind: u8, id: u32, data: &[u8]) -> std::io::Result<()> {
        self.flush()?;
        let mut f = Vec::with_capacity(9 + data.len());
        encode_frame(kind, id, data, &mut f)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{e:?}")))?;
        self.w.write_all(&f)?;
        self.w.flush()
    }
}

/// Answer requests until EOF. Responses for everything read in one `read` call are written with
/// one `write`, so a pipelined batch costs one syscall each way instead of one per request.
pub fn serve<R: Read, W: Write>(mut r: R, mut w: W, b: &mut dyn Backend) -> std::io::Result<()> {
    let mut out = Out {
        w: &mut w,
        buf: Vec::new(),
        io_err: None,
    };
    encode_magic(&mut out.buf);
    encode_hello(b.abi(), b.sha256(), &mut out.buf)
        .map_err(|e| std::io::Error::other(format!("{e:?}")))?;
    out.flush()?;
    let mut dec = FrameDecoder::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match r.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        let mut frames = Vec::new();
        let fed = dec.feed(&buf[..n], |f| frames.push(f));
        // Answer what was complete before a bad frame, then end the session.
        for f in &frames {
            respond(b, f, &mut out);
            if let Some(e) = out.io_err.take() {
                return Err(e);
            }
        }
        out.flush()?;
        if let Err(e) = fed {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("{e:?}"),
            ));
        }
    }
}

fn respond<W: Write>(b: &mut dyn Backend, f: &Frame, out: &mut Out<'_, W>) {
    if f.kind == OP_EXEC {
        return exec(b, f, out);
    }
    match handle(b, f) {
        Ok(p) => out.reply(STATUS_OK, f.id, &p),
        Err((status, m)) => out.reply(status, f.id, m.as_bytes()),
    }
}

fn exec<W: Write>(b: &mut dyn Backend, f: &Frame, out: &mut Out<'_, W>) {
    let argv = match decode_argv(&f.payload) {
        Ok(a) if !a.is_empty() => a,
        Ok(_) => return out.reply(STATUS_BAD_REQUEST, f.id, b"empty argv"),
        Err(e) => return out.reply(STATUS_BAD_REQUEST, f.id, format!("{e:?}").as_bytes()),
    };
    let id = f.id;
    let mut failed: Option<std::io::Error> = None;
    let res = {
        let mut sink = |kind: u8, data: &[u8]| -> std::io::Result<()> {
            for c in data.chunks(MAX_CHUNK) {
                if let Err(e) = out.chunk(kind, id, c) {
                    failed = Some(std::io::Error::new(e.kind(), e.to_string()));
                    return Err(e);
                }
            }
            Ok(())
        };
        b.exec(&argv, &mut sink)
    };
    match res {
        Ok(code) => {
            let mut p = Vec::new();
            encode_exit(code, &mut p);
            out.reply(STATUS_OK, id, &p);
        }
        Err(ExecFail::Spawn(m)) => out.reply(STATUS_ERR, id, m.as_bytes()),
        Err(ExecFail::Sink(e)) => out.io_err = Some(failed.unwrap_or(e)),
    }
}

fn utf8(p: &[u8]) -> Result<&str, (u8, String)> {
    std::str::from_utf8(p).map_err(|_| (STATUS_BAD_REQUEST, "not utf-8".into()))
}

fn handle(b: &mut dyn Backend, f: &Frame) -> Result<Vec<u8>, (u8, String)> {
    let malformed = |e: FrameError| (STATUS_BAD_REQUEST, format!("{e:?}"));
    let err = |m: String| (STATUS_ERR, m);
    match f.kind {
        OP_ECHO => Ok(f.payload.clone()),
        OP_GETPROP => b.getprop(utf8(&f.payload)?).map_err(err),
        OP_GETPROP_MANY => {
            let names = decode_names(&f.payload).map_err(malformed)?;
            let mut values = Vec::with_capacity(names.len());
            for n in &names {
                values.push(b.getprop(utf8(n)?).map_err(err)?);
            }
            let mut p = Vec::new();
            encode_values(&values, &mut p);
            Ok(p)
        }
        OP_STAT => {
            let (mode, size, mtime) = b.stat(utf8(&f.payload)?).map_err(err)?;
            let mut p = Vec::new();
            encode_stat(mode, size, mtime, &mut p);
            Ok(p)
        }
        OP_READ_FILE => b.read_file(utf8(&f.payload)?).map_err(err),
        k => Err((STATUS_BAD_REQUEST, format!("unknown op {k:#04x}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;
    impl Backend for Fake {
        fn abi(&self) -> &str {
            "fake"
        }
        fn sha256(&self) -> [u8; 32] {
            [7; 32]
        }
        fn getprop(&mut self, name: &str) -> Result<Vec<u8>, String> {
            Ok(match name {
                "ro.x" => b"1".to_vec(),
                "big" => vec![b'v'; MAX_FRAME as usize],
                _ => vec![],
            })
        }
        fn exec(&mut self, argv: &[Vec<u8>], sink: &mut Sink<'_>) -> Result<i32, ExecFail> {
            if argv[0] == b"missing" {
                return Err(ExecFail::Spawn("not found".into()));
            }
            sink(KIND_STDOUT, &argv.concat()).map_err(ExecFail::Sink)?;
            sink(KIND_STDERR, b"e").map_err(ExecFail::Sink)?;
            Ok(3)
        }
        fn stat(&mut self, p: &str) -> Result<(u32, u64, i64), String> {
            if p == "/ok" {
                Ok((0o100644, 9, 7))
            } else {
                Err("ENOENT".into())
            }
        }
        fn read_file(&mut self, _: &str) -> Result<Vec<u8>, String> {
            Ok(b"data".to_vec())
        }
    }

    fn req(kind: u8, id: u32, p: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        encode_frame(kind, id, p, &mut v).unwrap();
        v
    }

    fn run_bytes(input: &[u8]) -> (Vec<Frame>, std::io::Result<()>) {
        let mut out = Vec::new();
        let r = serve(input, &mut out, &mut Fake);
        let mut frames = Vec::new();
        FrameDecoder::expecting_magic()
            .feed(&out, |f| frames.push(f))
            .unwrap();
        (frames, r)
    }

    fn run(reqs: &[(u8, u32, Vec<u8>)]) -> Vec<Frame> {
        let input: Vec<u8> = reqs.iter().flat_map(|(k, id, p)| req(*k, *id, p)).collect();
        run_bytes(&input).0
    }

    #[test]
    fn magic_hello_then_pipelined_answers_in_order() {
        let mut names = Vec::new();
        encode_names(&["ro.x", "nope"], &mut names);
        let mut argv = Vec::new();
        encode_argv(&["a", "b"], &mut argv);
        let f = run(&[
            (OP_ECHO, 1, b"hi".to_vec()),
            (OP_GETPROP, 2, b"ro.x".to_vec()),
            (OP_GETPROP_MANY, 3, names),
            (OP_EXEC, 4, argv),
            (OP_STAT, 5, b"/ok".to_vec()),
            (OP_STAT, 6, b"/no".to_vec()),
            (OP_READ_FILE, 7, b"/f".to_vec()),
            (0x7f, 8, vec![]),
        ]);
        assert_eq!(f[0].kind, KIND_HELLO);
        let h = parse_hello(&f[0].payload).unwrap();
        assert_eq!(
            (h.version, h.sha256, h.abi.as_str()),
            (PROTOCOL_VERSION, [7; 32], "fake")
        );
        let r = &f[1..];
        // exec produces stdout, stderr, then the final frame, all with id 4
        assert_eq!(
            r.iter().map(|x| x.id).collect::<Vec<_>>(),
            [1, 2, 3, 4, 4, 4, 5, 6, 7, 8]
        );
        assert_eq!((r[0].kind, &r[0].payload[..]), (STATUS_OK, &b"hi"[..]));
        assert_eq!((r[1].kind, &r[1].payload[..]), (STATUS_OK, &b"1"[..]));
        assert_eq!(
            decode_names(&r[2].payload).unwrap(),
            vec![b"1".to_vec(), vec![]]
        );
        assert_eq!((r[3].kind, &r[3].payload[..]), (KIND_STDOUT, &b"ab"[..]));
        assert_eq!((r[4].kind, &r[4].payload[..]), (KIND_STDERR, &b"e"[..]));
        assert_eq!(
            (r[5].kind, parse_exit(&r[5].payload).unwrap()),
            (STATUS_OK, 3)
        );
        assert_eq!(parse_stat(&r[6].payload).unwrap(), (0o100644, 9, 7));
        assert_eq!((r[7].kind, &r[7].payload[..]), (STATUS_ERR, &b"ENOENT"[..]));
        assert_eq!((r[8].kind, &r[8].payload[..]), (STATUS_OK, &b"data"[..]));
        assert_eq!(r[9].kind, STATUS_BAD_REQUEST);
    }

    #[test]
    fn exec_that_cannot_start_is_one_err_frame() {
        let mut argv = Vec::new();
        encode_argv(&["missing"], &mut argv);
        let f = run(&[(OP_EXEC, 1, argv)]);
        assert_eq!(f.len(), 2);
        assert_eq!(
            (f[1].kind, &f[1].payload[..]),
            (STATUS_ERR, &b"not found"[..])
        );
    }

    #[test]
    fn a_response_that_would_exceed_the_frame_cap_becomes_err() {
        let f = run(&[
            (OP_GETPROP, 1, b"big".to_vec()),
            (OP_ECHO, 2, b"x".to_vec()),
        ]);
        assert_eq!(f[1].kind, STATUS_ERR);
        assert!(String::from_utf8_lossy(&f[1].payload).contains("too large"));
        // the session survives
        assert_eq!((f[2].kind, &f[2].payload[..]), (STATUS_OK, &b"x"[..]));
    }

    #[test]
    fn malformed_payload_is_bad_request_not_a_different_command() {
        // argv entry claims 5 bytes but 1 follows
        let mut p = 5u32.to_le_bytes().to_vec();
        p.push(b'a');
        let f = run(&[(OP_EXEC, 1, p)]);
        assert_eq!(f[1].kind, STATUS_BAD_REQUEST);
    }

    #[test]
    fn bad_length_ends_the_session_after_answering_what_came_before() {
        let mut input = req(OP_ECHO, 1, b"a");
        input.extend_from_slice(&[1, 0, 0, 0]);
        let (frames, r) = run_bytes(&input);
        assert!(r.is_err());
        assert_eq!(frames.len(), 2); // HELLO + the echo
    }

    #[cfg(unix)]
    mod sys {
        use super::*;
        use crate::sys::Sys;

        /// Counts what the agent writes: the biggest single write is what it holds in memory.
        struct Meter {
            max_write: usize,
            total: u64,
            cut_after: Option<u64>,
        }
        impl Write for Meter {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                if self.cut_after.is_some_and(|c| self.total >= c) {
                    return Err(std::io::ErrorKind::BrokenPipe.into());
                }
                self.max_write = self.max_write.max(b.len());
                self.total += b.len() as u64;
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        #[test]
        fn exec_streams_bounded_chunks_for_huge_output() {
            let mut argv = Vec::new();
            encode_argv(&["head", "-c", "200000000", "/dev/zero"], &mut argv);
            let input = req(OP_EXEC, 1, &argv);
            let mut m = Meter {
                max_write: 0,
                total: 0,
                cut_after: None,
            };
            serve(&input[..], &mut m, &mut Sys).unwrap();
            // 200 MB of output, no single write above one chunk plus its frame header
            assert!(m.total >= 200_000_000);
            assert!(m.max_write <= MAX_CHUNK + 9, "max write {}", m.max_write);
        }

        #[test]
        fn exec_stops_the_child_when_the_client_goes_away() {
            let mut argv = Vec::new();
            encode_argv(&["yes"], &mut argv); // infinite output
            let input = req(OP_EXEC, 1, &argv);
            let mut m = Meter {
                max_write: 0,
                total: 0,
                cut_after: Some(1 << 20),
            };
            let r = serve(&input[..], &mut m, &mut Sys);
            assert!(r.is_err(), "serve must stop, not run `yes` forever");
        }

        #[test]
        fn exec_keeps_stdout_stderr_and_exit_code_apart() {
            let mut argv = Vec::new();
            encode_argv(&["sh", "-c", "echo out; echo err >&2; exit 3"], &mut argv);
            let input = req(OP_EXEC, 9, &argv);
            let mut out = Vec::new();
            serve(&input[..], &mut out, &mut Sys).unwrap();
            let mut frames = Vec::new();
            FrameDecoder::expecting_magic()
                .feed(&out, |f| frames.push(f))
                .unwrap();
            let so: Vec<u8> = frames
                .iter()
                .filter(|f| f.kind == KIND_STDOUT)
                .flat_map(|f| f.payload.clone())
                .collect();
            let se: Vec<u8> = frames
                .iter()
                .filter(|f| f.kind == KIND_STDERR)
                .flat_map(|f| f.payload.clone())
                .collect();
            assert_eq!((so, se), (b"out\n".to_vec(), b"err\n".to_vec()));
            let last = frames.last().unwrap();
            assert_eq!(
                (last.kind, parse_exit(&last.payload).unwrap()),
                (STATUS_OK, 3)
            );
        }

        #[test]
        fn hello_carries_the_sha256_of_the_running_executable() {
            use sha2::{Digest, Sha256};
            let exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
            let want: [u8; 32] = Sha256::digest(&exe).into();
            assert_eq!(Sys.sha256(), want);
        }
    }
}
