//! Resident device-side helper. `serve` is the request loop; `Backend` is what touches the OS, so
//! the loop is testable on the host.

use adb2_proto::agent::*;
use std::io::{Read, Write};

/// OS access. Errors are messages for an ERR response.
pub trait Backend {
    fn abi(&self) -> &str;
    fn getprop(&mut self, name: &str) -> Result<Vec<u8>, String>;
    fn exec(&mut self, argv: &[Vec<u8>]) -> Result<ExecOutput, String>;
    fn stat(&mut self, path: &str) -> Result<(u32, u64, i64), String>;
    fn read_file(&mut self, path: &str) -> Result<Vec<u8>, String>;
}

/// Answer requests until EOF. Responses for everything read in one `read` call are written with
/// one `write`, so a pipelined batch costs one syscall each way instead of one per request.
pub fn serve<R: Read, W: Write>(mut r: R, mut w: W, b: &mut dyn Backend) -> std::io::Result<()> {
    let mut out = Vec::new();
    encode_hello(b.abi(), &mut out);
    w.write_all(&out)?;
    w.flush()?;
    let mut dec = FrameDecoder::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match r.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        out.clear();
        let fed = dec.feed(&buf[..n], |f| respond(b, &f, &mut out));
        // Answer what was complete before the bad frame, then end the session.
        if !out.is_empty() {
            w.write_all(&out)?;
            w.flush()?;
        }
        if let Err(e) = fed {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("{e:?}"),
            ));
        }
    }
}

fn respond(b: &mut dyn Backend, f: &Frame, out: &mut Vec<u8>) {
    let res: Result<Vec<u8>, (u8, String)> = handle(b, f);
    match res {
        Ok(p) => encode_frame(STATUS_OK, f.id, &p, out),
        Err((status, m)) => encode_frame(status, f.id, m.as_bytes(), out),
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
        OP_EXEC => {
            let argv = decode_argv(&f.payload).map_err(malformed)?;
            if argv.is_empty() {
                return Err((STATUS_BAD_REQUEST, "empty argv".into()));
            }
            let o = b.exec(&argv).map_err(err)?;
            let mut p = Vec::new();
            encode_exec(o.code, &o.stdout, &o.stderr, &mut p);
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
        fn getprop(&mut self, name: &str) -> Result<Vec<u8>, String> {
            Ok(match name {
                "ro.x" => b"1".to_vec(),
                _ => vec![],
            })
        }
        fn exec(&mut self, argv: &[Vec<u8>]) -> Result<ExecOutput, String> {
            Ok(ExecOutput {
                code: 3,
                stdout: argv.concat(),
                stderr: b"e".to_vec(),
            })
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

    fn run(reqs: &[(u8, u32, Vec<u8>)]) -> Vec<Frame> {
        let mut input = Vec::new();
        for (k, id, p) in reqs {
            encode_frame(*k, *id, p, &mut input);
        }
        let mut out = Vec::new();
        serve(&input[..], &mut out, &mut Fake).unwrap();
        let mut frames = Vec::new();
        FrameDecoder::new().feed(&out, |f| frames.push(f)).unwrap();
        frames
    }

    #[test]
    fn hello_then_pipelined_answers_in_order() {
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
        assert_eq!(
            parse_hello(&f[0].payload).unwrap(),
            (PROTOCOL_VERSION, "fake".into())
        );
        let r = &f[1..];
        assert_eq!(
            r.iter().map(|x| x.id).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5, 6, 7, 8]
        );
        assert_eq!((r[0].kind, &r[0].payload[..]), (STATUS_OK, &b"hi"[..]));
        assert_eq!((r[1].kind, &r[1].payload[..]), (STATUS_OK, &b"1"[..]));
        assert_eq!(
            decode_names(&r[2].payload).unwrap(),
            vec![b"1".to_vec(), vec![]]
        );
        assert_eq!(
            parse_exec(&r[3].payload).unwrap(),
            ExecOutput {
                code: 3,
                stdout: b"ab".to_vec(),
                stderr: b"e".to_vec()
            }
        );
        assert_eq!(parse_stat(&r[4].payload).unwrap(), (0o100644, 9, 7));
        assert_eq!((r[5].kind, &r[5].payload[..]), (STATUS_ERR, &b"ENOENT"[..]));
        assert_eq!((r[6].kind, &r[6].payload[..]), (STATUS_OK, &b"data"[..]));
        assert_eq!(r[7].kind, STATUS_BAD_REQUEST);
    }

    #[test]
    fn bad_length_ends_the_session() {
        let mut out = Vec::new();
        let r = serve(&[1u8, 0, 0, 0][..], &mut out, &mut Fake);
        assert!(r.is_err());
    }
}
