//! adb2-agent wire protocol v2 (`docs/agent-protocol.md`). Sans-IO.

pub const PROTOCOL_VERSION: u16 = 2;
/// First bytes the agent writes, before any frame.
pub const MAGIC: [u8; 4] = *b"A2AG";
/// Largest `len` field either side accepts or produces.
pub const MAX_FRAME: u32 = 16 * 1024 * 1024;
/// Largest stdout/stderr chunk the agent sends for one EXEC frame.
pub const MAX_CHUNK: usize = 64 * 1024;

pub const KIND_HELLO: u8 = 0x00;
pub const OP_ECHO: u8 = 0x01;
pub const OP_GETPROP: u8 = 0x02;
pub const OP_GETPROP_MANY: u8 = 0x03;
pub const OP_EXEC: u8 = 0x04;
pub const OP_STAT: u8 = 0x05;
pub const OP_READ_FILE: u8 = 0x06;
/// Resident agent only (`--listen`): stop the daemon. Answered OK, then the process exits.
pub const OP_SHUTDOWN: u8 = 0x07;

pub const STATUS_OK: u8 = 0x00;
pub const STATUS_ERR: u8 = 0x01;
pub const STATUS_BAD_REQUEST: u8 = 0x02;
/// Intermediate EXEC response frames (the final one is OK with the exit code, or ERR).
pub const KIND_STDOUT: u8 = 0x10;
pub const KIND_STDERR: u8 = 0x11;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    /// `len` below 5 or above [`MAX_FRAME`].
    BadLength(u32),
    /// A frame of this many bytes (kind + id + payload) would exceed [`MAX_FRAME`].
    TooLarge(usize),
    /// The stream did not start with [`MAGIC`]; the first bytes received (at most 64).
    BadMagic(Vec<u8>),
    /// A payload did not parse.
    Malformed(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Op code in a request, status in a response, 0 in HELLO.
    pub kind: u8,
    pub id: u32,
    pub payload: Vec<u8>,
}

/// Append `[u32 len][kind][u32 id][payload]`; refuses what a decoder would refuse.
pub fn encode_frame(
    kind: u8,
    id: u32,
    payload: &[u8],
    out: &mut Vec<u8>,
) -> Result<(), FrameError> {
    let len = payload.len() + 5;
    if len > MAX_FRAME as usize {
        return Err(FrameError::TooLarge(len));
    }
    out.reserve(4 + len);
    out.extend_from_slice(&(len as u32).to_le_bytes());
    out.push(kind);
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(payload);
    Ok(())
}

pub fn encode_magic(out: &mut Vec<u8>) {
    out.extend_from_slice(&MAGIC);
}

/// Incremental frame decoder: feed any chunking, get whole frames.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buf: Vec<u8>,
    need_magic: bool,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// For the client side of a fresh stream: the first 4 bytes must be [`MAGIC`], otherwise
    /// whatever else answered (a shell error, a wrong binary) is reported as `BadMagic`.
    pub fn expecting_magic() -> Self {
        Self {
            buf: Vec::new(),
            need_magic: true,
        }
    }

    /// Call `f` for every complete frame in the bytes seen so far.
    pub fn feed(&mut self, input: &[u8], mut f: impl FnMut(Frame)) -> Result<(), FrameError> {
        self.buf.extend_from_slice(input);
        let mut at = 0;
        if self.need_magic {
            let n = self.buf.len().min(4);
            if self.buf[..n] != MAGIC[..n] {
                self.buf.truncate(64);
                return Err(FrameError::BadMagic(std::mem::take(&mut self.buf)));
            }
            if n < 4 {
                return Ok(());
            }
            self.need_magic = false;
            at = 4;
        }
        loop {
            let rest = &self.buf[at..];
            if rest.len() < 4 {
                break;
            }
            let len = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
            if !(5..=MAX_FRAME).contains(&len) {
                return Err(FrameError::BadLength(len));
            }
            let total = 4 + len as usize;
            if rest.len() < total {
                break;
            }
            f(Frame {
                kind: rest[4],
                id: u32::from_le_bytes([rest[5], rest[6], rest[7], rest[8]]),
                payload: rest[9..total].to_vec(),
            });
            at += total;
        }
        self.buf.drain(..at);
        Ok(())
    }
}

fn bad(m: &'static str) -> FrameError {
    FrameError::Malformed(m)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    pub version: u16,
    /// SHA-256 of the executable the agent is running from.
    pub sha256: [u8; 32],
    pub abi: String,
}

/// HELLO frame: `u16 version`, `[u8; 32] sha256`, ABI string.
pub fn encode_hello(abi: &str, sha256: [u8; 32], out: &mut Vec<u8>) -> Result<(), FrameError> {
    let mut p = PROTOCOL_VERSION.to_le_bytes().to_vec();
    p.extend_from_slice(&sha256);
    p.extend_from_slice(abi.as_bytes());
    encode_frame(KIND_HELLO, 0, &p, out)
}

pub fn parse_hello(p: &[u8]) -> Result<Hello, FrameError> {
    if p.len() < 34 {
        return Err(bad("hello too short"));
    }
    Ok(Hello {
        version: u16::from_le_bytes([p[0], p[1]]),
        sha256: p[2..34].try_into().expect("32 bytes"),
        abi: String::from_utf8_lossy(&p[34..]).into_owned(),
    })
}

fn put_str(b: &[u8], out: &mut Vec<u8>) {
    // Lengths are u32: no argument or name can be silently truncated (a frame is capped at
    // MAX_FRAME, far below 4 GiB, and `encode_frame` refuses anything bigger).
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(b);
}

fn take_u32(p: &[u8], at: &mut usize) -> Result<usize, FrameError> {
    let h = p.get(*at..*at + 4).ok_or_else(|| bad("truncated length"))?;
    *at += 4;
    Ok(u32::from_le_bytes([h[0], h[1], h[2], h[3]]) as usize)
}

fn take_str<'a>(p: &'a [u8], at: &mut usize) -> Result<&'a [u8], FrameError> {
    let n = take_u32(p, at)?;
    let s = at
        .checked_add(n)
        .and_then(|end| p.get(*at..end))
        .ok_or_else(|| bad("truncated string"))?;
    *at += n;
    Ok(s)
}

/// GETPROP_MANY request payload: `u32 count`, then `u32 len` + bytes each.
pub fn encode_names(names: &[&str], out: &mut Vec<u8>) {
    out.extend_from_slice(&(names.len() as u32).to_le_bytes());
    for n in names {
        put_str(n.as_bytes(), out);
    }
}

/// Counted list of strings (GETPROP_MANY request and response payloads).
pub fn decode_names(p: &[u8]) -> Result<Vec<Vec<u8>>, FrameError> {
    let mut at = 0;
    let n = take_u32(p, &mut at)?;
    // Each entry takes at least 4 bytes, so a larger count is a lie (and must not pre-allocate).
    if n > (p.len() - at) / 4 {
        return Err(bad("count exceeds payload"));
    }
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        v.push(take_str(p, &mut at)?.to_vec());
    }
    if at != p.len() {
        return Err(bad("trailing bytes"));
    }
    Ok(v)
}

/// Same layout as the request, for the values.
pub fn encode_values(values: &[Vec<u8>], out: &mut Vec<u8>) {
    out.extend_from_slice(&(values.len() as u32).to_le_bytes());
    for v in values {
        put_str(v, out);
    }
}

/// EXEC request payload: `u32 len` + bytes per argument, until the payload ends.
pub fn encode_argv(argv: &[&str], out: &mut Vec<u8>) {
    for a in argv {
        put_str(a.as_bytes(), out);
    }
}

pub fn decode_argv(p: &[u8]) -> Result<Vec<Vec<u8>>, FrameError> {
    let mut at = 0;
    let mut v = Vec::new();
    while at < p.len() {
        v.push(take_str(p, &mut at)?.to_vec());
    }
    Ok(v)
}

/// Final EXEC frame payload: `i32 code` (-1 = killed by a signal).
pub fn encode_exit(code: i32, out: &mut Vec<u8>) {
    out.extend_from_slice(&code.to_le_bytes());
}

pub fn parse_exit(p: &[u8]) -> Result<i32, FrameError> {
    let h: [u8; 4] = p
        .try_into()
        .map_err(|_| bad("exit payload must be 4 bytes"))?;
    Ok(i32::from_le_bytes(h))
}

pub fn encode_stat(mode: u32, size: u64, mtime: i64, out: &mut Vec<u8>) {
    out.extend_from_slice(&mode.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&mtime.to_le_bytes());
}

pub fn parse_stat(p: &[u8]) -> Result<(u32, u64, i64), FrameError> {
    if p.len() != 20 {
        return Err(bad("stat response must be 20 bytes"));
    }
    Ok((
        u32::from_le_bytes(p[0..4].try_into().expect("4")),
        u64::from_le_bytes(p[4..12].try_into().expect("8")),
        i64::from_le_bytes(p[12..20].try_into().expect("8")),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        let s: String = s.split_whitespace().collect();
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    }

    fn frame(kind: u8, id: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        encode_frame(kind, id, payload, &mut out).unwrap();
        out
    }

    #[test]
    fn spec_echo_request() {
        assert_eq!(frame(OP_ECHO, 1, b"hi"), hex("07000000 01 01000000 6869"));
    }

    #[test]
    fn spec_getprop_request() {
        assert_eq!(
            frame(OP_GETPROP, 7, b"ro.build.id"),
            hex("10000000 02 07000000 726f2e6275696c642e6964")
        );
    }

    #[test]
    fn spec_getprop_many_payload() {
        let mut p = Vec::new();
        encode_names(&["a", "bc"], &mut p);
        assert_eq!(p, hex("02000000 01000000 61 02000000 6263"));
        assert_eq!(
            decode_names(&p).unwrap(),
            vec![b"a".to_vec(), b"bc".to_vec()]
        );
    }

    #[test]
    fn spec_exec_payload() {
        let mut p = Vec::new();
        encode_argv(&["true"], &mut p);
        assert_eq!(p, hex("04000000 74727565"));
        assert_eq!(decode_argv(&p).unwrap(), vec![b"true".to_vec()]);
    }

    #[test]
    fn spec_magic_and_hello() {
        let mut wire = Vec::new();
        encode_magic(&mut wire);
        assert_eq!(wire, hex("41324147"));
        let mut hello = Vec::new();
        encode_hello("aarch64-linux-android", [0xab; 32], &mut hello).unwrap();
        assert_eq!(
            hello,
            hex("3c000000 00 00000000 0200
                 abababababababababababababababababababababababababababababababab
                 616172636836342d6c696e75782d616e64726f6964")
        );
        wire.extend_from_slice(&hello);
        let mut d = FrameDecoder::expecting_magic();
        let mut got = Vec::new();
        d.feed(&wire, |f| got.push(f)).unwrap();
        assert_eq!(got.len(), 1);
        let h = parse_hello(&got[0].payload).unwrap();
        assert_eq!(
            (h.version, h.sha256, h.abi.as_str()),
            (2, [0xab; 32], "aarch64-linux-android")
        );
    }

    #[test]
    fn spec_exec_stream_frames() {
        assert_eq!(
            frame(KIND_STDOUT, 4, b"ok"),
            hex("07000000 10 04000000 6f6b")
        );
        assert_eq!(
            frame(KIND_STDERR, 4, b"er"),
            hex("07000000 11 04000000 6572")
        );
        let mut p = Vec::new();
        encode_exit(3, &mut p);
        assert_eq!(
            frame(STATUS_OK, 4, &p),
            hex("09000000 00 04000000 03000000")
        );
        assert_eq!(parse_exit(&p).unwrap(), 3);
        assert!(parse_exit(&[1, 2]).is_err());
    }

    #[test]
    fn magic_mismatch_is_reported_with_what_was_received() {
        let mut d = FrameDecoder::expecting_magic();
        let err = d
            .feed(
                b"/system/bin/sh: /data/local/tmp/x: inaccessible or not found\n",
                |_| {},
            )
            .unwrap_err();
        match err {
            FrameError::BadMagic(got) => assert!(got.starts_with(b"/system/bin/sh")),
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn magic_split_across_reads() {
        let mut d = FrameDecoder::expecting_magic();
        let mut got = Vec::new();
        let mut wire = hex("41324147");
        wire.extend(frame(STATUS_OK, 1, b"x"));
        for b in &wire {
            d.feed(std::slice::from_ref(b), |f| got.push(f)).unwrap();
        }
        assert_eq!(got.len(), 1);
    }

    #[test]
    fn decoder_handles_byte_at_a_time_and_pipelined() {
        let mut wire = hex("07000000 00 01000000 6869");
        wire.extend(hex("06000000 01 03000000 78"));
        let mut d = FrameDecoder::new();
        let mut got = Vec::new();
        for b in &wire {
            d.feed(std::slice::from_ref(b), |f| got.push(f)).unwrap();
        }
        assert_eq!(got.len(), 2);
        assert_eq!(
            (got[0].kind, got[0].id, &got[0].payload[..]),
            (0, 1, &b"hi"[..])
        );
        assert_eq!(
            (got[1].kind, got[1].id, &got[1].payload[..]),
            (1, 3, &b"x"[..])
        );
    }

    #[test]
    fn decoder_rejects_bad_length() {
        let mut d = FrameDecoder::new();
        assert_eq!(
            d.feed(&hex("04000000"), |_| {}),
            Err(FrameError::BadLength(4))
        );
        let mut d = FrameDecoder::new();
        assert_eq!(
            d.feed(&hex("01000001"), |_| {}),
            Err(FrameError::BadLength(0x0100_0001))
        );
    }

    #[test]
    fn encoder_refuses_frames_the_decoder_would_refuse() {
        let big = vec![0u8; MAX_FRAME as usize - 4];
        let mut out = Vec::new();
        assert_eq!(
            encode_frame(OP_ECHO, 1, &big, &mut out),
            Err(FrameError::TooLarge(big.len() + 5))
        );
        assert!(out.is_empty());
        let ok = vec![0u8; MAX_FRAME as usize - 5];
        assert!(encode_frame(OP_ECHO, 1, &ok, &mut out).is_ok());
    }

    #[test]
    fn long_strings_round_trip_without_truncation() {
        // 65535 and 65536 are the u16 boundary: a u16 length would run a different argv.
        for n in [0usize, 1, 65_535, 65_536, 70_000, 1 << 20] {
            let a = "x".repeat(n);
            let mut p = Vec::new();
            encode_argv(&[&a, "tail"], &mut p);
            let v = decode_argv(&p).unwrap();
            assert_eq!(v.len(), 2, "n={n}");
            assert_eq!(v[0].len(), n);
            assert_eq!(v[1], b"tail");
            let mut p = Vec::new();
            encode_names(&[&a], &mut p);
            assert_eq!(decode_names(&p).unwrap()[0].len(), n);
            let mut p = Vec::new();
            encode_values(&[a.clone().into_bytes()], &mut p);
            assert_eq!(decode_names(&p).unwrap()[0].len(), n);
        }
    }

    #[test]
    fn random_argv_round_trips() {
        let mut x = 0x2545_F491_4F6C_DD1Du64;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        for _ in 0..200 {
            let n = (next() % 6) as usize;
            let args: Vec<String> = (0..n)
                .map(|_| {
                    let len = (next() % 200_000) as usize;
                    (0..len)
                        .map(|_| char::from(b'a' + (next() % 26) as u8))
                        .collect()
                })
                .collect();
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            let mut p = Vec::new();
            encode_argv(&refs, &mut p);
            let got = decode_argv(&p).unwrap();
            assert_eq!(
                got,
                args.iter()
                    .map(|a| a.as_bytes().to_vec())
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn malformed_lists_are_rejected() {
        // count claims 4 billion entries, only 4 bytes follow
        assert!(decode_names(&hex("ffffffff 00000000")).is_err());
        // string claims 5 bytes, 1 follows
        assert!(decode_names(&hex("01000000 05000000 61")).is_err());
        // trailing byte
        assert!(decode_names(&hex("00000000 00")).is_err());
        assert!(decode_argv(&hex("05000000 61")).is_err());
        assert!(decode_argv(&hex("01000000 61 02")).is_err());
    }

    #[test]
    fn every_decoder_checks_its_counts_and_lengths() {
        // count says 4 billion, nothing follows (must not pre-allocate either)
        assert!(decode_names(&u32::MAX.to_le_bytes()).is_err());
        // one entry promised, none present
        assert!(decode_names(&hex("01000000")).is_err());
        // two promised, room for one empty string only (count must not exceed bytes left / 4)
        assert!(decode_names(&hex("02000000 00000000")).is_err());
        assert_eq!(
            decode_names(&hex("01000000 00000000")).unwrap(),
            vec![Vec::<u8>::new()]
        );
        // a length of u32::MAX
        assert!(decode_names(&hex("01000000 ffffffff")).is_err());
        assert!(decode_argv(&u32::MAX.to_le_bytes()).is_err());
        assert!(decode_argv(&hex("01000000")).is_err());
        assert!(decode_argv(&hex("00")).is_err());
        // fixed-size payloads: one byte short and one byte long are both refused
        assert!(parse_hello(&[0u8; 33]).is_err());
        assert!(parse_hello(&[0u8; 34]).is_ok());
        assert!(parse_stat(&[0u8; 19]).is_err());
        assert!(parse_stat(&[0u8; 21]).is_err());
        assert!(parse_stat(&[0u8; 20]).is_ok());
        assert!(parse_exit(&[0u8; 3]).is_err());
        assert!(parse_exit(&[0u8; 5]).is_err());
        assert!(parse_exit(&[0u8; 4]).is_ok());
    }

    #[test]
    fn stat_response() {
        let mut p = Vec::new();
        encode_stat(0o100644, 5, -2, &mut p);
        assert_eq!(parse_stat(&p).unwrap(), (0o100644, 5, -2));
    }
}
