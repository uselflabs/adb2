//! adb2-agent wire protocol (`docs/agent-protocol.md`). Sans-IO.

pub const PROTOCOL_VERSION: u16 = 1;
/// Largest `len` field the decoder accepts.
pub const MAX_FRAME: u32 = 16 * 1024 * 1024;

pub const KIND_HELLO: u8 = 0x00;
pub const OP_ECHO: u8 = 0x01;
pub const OP_GETPROP: u8 = 0x02;
pub const OP_GETPROP_MANY: u8 = 0x03;
pub const OP_EXEC: u8 = 0x04;
pub const OP_STAT: u8 = 0x05;
pub const OP_READ_FILE: u8 = 0x06;

pub const STATUS_OK: u8 = 0x00;
pub const STATUS_ERR: u8 = 0x01;
pub const STATUS_BAD_REQUEST: u8 = 0x02;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    /// `len` below 5 or above [`MAX_FRAME`].
    BadLength(u32),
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

/// Append `[u32 len][kind][u32 id][payload]`.
pub fn encode_frame(kind: u8, id: u32, payload: &[u8], out: &mut Vec<u8>) {
    out.reserve(9 + payload.len());
    out.extend_from_slice(&(5 + payload.len() as u32).to_le_bytes());
    out.push(kind);
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(payload);
}

/// Incremental frame decoder: feed any chunking, get whole frames.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buf: Vec<u8>,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Call `f` for every complete frame in the bytes seen so far.
    pub fn feed(&mut self, input: &[u8], mut f: impl FnMut(Frame)) -> Result<(), FrameError> {
        self.buf.extend_from_slice(input);
        let mut at = 0;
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

/// HELLO payload: `u16 version` + ABI string.
pub fn parse_hello(p: &[u8]) -> Result<(u16, String), FrameError> {
    if p.len() < 2 {
        return Err(bad("hello too short"));
    }
    Ok((
        u16::from_le_bytes([p[0], p[1]]),
        String::from_utf8_lossy(&p[2..]).into_owned(),
    ))
}

pub fn encode_hello(abi: &str, out: &mut Vec<u8>) {
    let mut p = PROTOCOL_VERSION.to_le_bytes().to_vec();
    p.extend_from_slice(abi.as_bytes());
    encode_frame(KIND_HELLO, 0, &p, out);
}

/// GETPROP_MANY request payload.
pub fn encode_names(names: &[&str], out: &mut Vec<u8>) {
    out.extend_from_slice(&(names.len() as u16).to_le_bytes());
    for n in names {
        out.extend_from_slice(&(n.len() as u16).to_le_bytes());
        out.extend_from_slice(n.as_bytes());
    }
}

fn take_str<'a>(p: &'a [u8], at: &mut usize) -> Result<&'a [u8], FrameError> {
    let h = p.get(*at..*at + 2).ok_or_else(|| bad("truncated length"))?;
    let n = u16::from_le_bytes([h[0], h[1]]) as usize;
    let s = p
        .get(*at + 2..*at + 2 + n)
        .ok_or_else(|| bad("truncated string"))?;
    *at += 2 + n;
    Ok(s)
}

/// Counted list of `u16`-prefixed strings (GETPROP_MANY request and response payloads).
pub fn decode_names(p: &[u8]) -> Result<Vec<Vec<u8>>, FrameError> {
    let h = p.get(..2).ok_or_else(|| bad("truncated count"))?;
    let n = u16::from_le_bytes([h[0], h[1]]) as usize;
    let mut at = 2;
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
    out.extend_from_slice(&(values.len() as u16).to_le_bytes());
    for v in values {
        out.extend_from_slice(&(v.len() as u16).to_le_bytes());
        out.extend_from_slice(v);
    }
}

/// EXEC request payload: `u16`-prefixed args until the payload ends.
pub fn encode_argv(argv: &[&str], out: &mut Vec<u8>) {
    for a in argv {
        out.extend_from_slice(&(a.len() as u16).to_le_bytes());
        out.extend_from_slice(a.as_bytes());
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

/// EXEC response payload: `i32 code`, `u32 stdout_len`, stdout, stderr (the rest).
pub fn parse_exec(p: &[u8]) -> Result<ExecOutput, FrameError> {
    let h = p.get(..8).ok_or_else(|| bad("exec response too short"))?;
    let code = i32::from_le_bytes([h[0], h[1], h[2], h[3]]);
    let n = u32::from_le_bytes([h[4], h[5], h[6], h[7]]) as usize;
    let out = p
        .get(8..8 + n)
        .ok_or_else(|| bad("exec stdout truncated"))?;
    Ok(ExecOutput {
        code,
        stdout: out.to_vec(),
        stderr: p[8 + n..].to_vec(),
    })
}

pub fn encode_exec(code: i32, stdout: &[u8], stderr: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(&code.to_le_bytes());
    out.extend_from_slice(&(stdout.len() as u32).to_le_bytes());
    out.extend_from_slice(stdout);
    out.extend_from_slice(stderr);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecOutput {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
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

    #[test]
    fn spec_echo_request() {
        let mut out = Vec::new();
        encode_frame(OP_ECHO, 1, b"hi", &mut out);
        assert_eq!(out, hex("07000000 01 01000000 6869"));
    }

    #[test]
    fn spec_getprop_request() {
        let mut out = Vec::new();
        encode_frame(OP_GETPROP, 7, b"ro.build.id", &mut out);
        assert_eq!(out, hex("10000000 02 07000000 726f2e6275696c642e6964"));
    }

    #[test]
    fn spec_getprop_many_payload() {
        let mut p = Vec::new();
        encode_names(&["a", "bc"], &mut p);
        assert_eq!(p, hex("0200 0100 61 0200 6263"));
        assert_eq!(
            decode_names(&p).unwrap(),
            vec![b"a".to_vec(), b"bc".to_vec()]
        );
    }

    #[test]
    fn spec_exec_payload() {
        let mut p = Vec::new();
        encode_argv(&["true"], &mut p);
        assert_eq!(p, hex("0400 74727565"));
        assert_eq!(decode_argv(&p).unwrap(), vec![b"true".to_vec()]);
    }

    #[test]
    fn spec_hello() {
        let f = hex("1c000000 00 00000000 0100 616172636836342d6c696e75782d616e64726f6964");
        let mut d = FrameDecoder::new();
        let mut got = Vec::new();
        d.feed(&f, |fr| got.push(fr)).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].kind, KIND_HELLO);
        assert_eq!(
            parse_hello(&got[0].payload).unwrap(),
            (1, "aarch64-linux-android".to_string())
        );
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
    fn spec_exec_response_frame() {
        let mut p = Vec::new();
        encode_exec(0, b"ok", b"er", &mut p);
        let mut out = Vec::new();
        encode_frame(STATUS_OK, 4, &p, &mut out);
        assert_eq!(out, hex("11000000 00 04000000 00000000 02000000 6f6b 6572"));
    }

    #[test]
    fn exec_and_stat_responses() {
        assert_eq!(
            parse_exec(&hex("00000000 02000000 6f6b 6572")).unwrap(),
            ExecOutput {
                code: 0,
                stdout: b"ok".to_vec(),
                stderr: b"er".to_vec()
            }
        );
        assert_eq!(
            parse_exec(&hex("ffffffff 00000000")).unwrap(),
            ExecOutput {
                code: -1,
                stdout: vec![],
                stderr: vec![]
            }
        );
        assert!(parse_exec(&hex("00000000 05000000 6f6b")).is_err());
        let mut p = Vec::new();
        encode_stat(0o100644, 5, -2, &mut p);
        assert_eq!(parse_stat(&p).unwrap(), (0o100644, 5, -2));
        assert!(decode_names(&hex("0100 0500 61")).is_err());
    }
}
