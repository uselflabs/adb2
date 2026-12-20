//! Shell protocol v2 packets (`shell_protocol.h`, `shell_service_protocol.cpp`).

pub const ID_STDIN: u8 = 0;
pub const ID_STDOUT: u8 = 1;
pub const ID_STDERR: u8 = 2;
pub const ID_EXIT: u8 = 3;
pub const ID_CLOSE_STDIN: u8 = 4;
pub const ID_WINDOW_SIZE: u8 = 5;

/// Service string for a non-interactive shell with the v2 protocol
/// (`ShellServiceString`, `client/commandline.cpp:603-621`): `shell,v2[,TERM=<t>],raw:<command>`.
pub fn shell_service(term: Option<&str>, command: &str) -> String {
    match term {
        Some(t) => format!("shell,v2,TERM={t},raw:{command}"),
        None => format!("shell,v2,raw:{command}"),
    }
}

/// Append one packet: `[id][u32 LE len][data]` (`ShellProtocol::Write`, `shell_service_protocol.cpp:56`).
pub fn encode_packet(id: u8, data: &[u8], out: &mut Vec<u8>) {
    out.reserve(5 + data.len());
    out.push(id);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
}

/// STDIN payload per packet we send. Not a protocol limit: `kBufferSize = MAX_PAYLOAD`
/// (`shell_protocol.h:99-101`) and a larger packet is split by the reader
/// (`shell_service_protocol.cpp:45`); stock reads stdin into `data_capacity()`, about 1 MiB
/// (`client/commandline.cpp:518-524`). 64 KiB keeps each write small enough to bound a stalled
/// write by the deadline.
pub const MAX_STDIN_PACKET: usize = 64 * 1024;

/// Append `data` as STDIN packets of at most [`MAX_STDIN_PACKET`] bytes each.
pub fn encode_stdin(data: &[u8], out: &mut Vec<u8>) {
    for c in data.chunks(MAX_STDIN_PACKET) {
        encode_packet(ID_STDIN, c, out);
    }
}

/// Capture-style consumer of a shell v2 stream: stdout bytes go to the caller's buffer, stderr is
/// kept up to a cap, and the exit packet's code is remembered.
#[derive(Debug)]
pub struct Demux {
    dec: Decoder,
    stderr: Vec<u8>,
    stderr_cap: usize,
    exit: Option<u8>,
}

impl Demux {
    pub fn new(stderr_cap: usize) -> Self {
        Self {
            dec: Decoder::new(),
            stderr: Vec::new(),
            stderr_cap,
            exit: None,
        }
    }

    /// Feed bytes from the device; STDOUT payloads are appended to `stdout`.
    pub fn feed(&mut self, input: &[u8], stdout: &mut Vec<u8>) {
        let (stderr, cap, exit) = (&mut self.stderr, self.stderr_cap, &mut self.exit);
        self.dec.feed(input, |id, data| match id {
            ID_STDOUT => stdout.extend_from_slice(data),
            ID_STDERR => {
                let room = cap.saturating_sub(stderr.len());
                stderr.extend_from_slice(&data[..data.len().min(room)]);
            }
            ID_EXIT => {
                if let Some(&b) = data.first() {
                    *exit = Some(b);
                }
            }
            _ => {}
        });
    }

    pub fn stderr(&self) -> &[u8] {
        &self.stderr
    }

    /// The device command's exit code, once its exit packet has arrived.
    pub fn exit(&self) -> Option<u8> {
        self.exit
    }

    pub fn is_mid_packet(&self) -> bool {
        self.dec.is_mid_packet()
    }
}

#[derive(Debug)]
enum State {
    Header { buf: [u8; 5], have: usize },
    Body { id: u8, left: u32 },
}

/// Incremental packet decoder. Payloads are delivered as fragments, so a huge or slow packet
/// is never buffered whole (stock splits the same way, `shell_service_protocol.cpp:43-45`).
#[derive(Debug)]
pub struct Decoder {
    state: State,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    pub fn new() -> Self {
        Self {
            state: State::Header {
                buf: [0; 5],
                have: 0,
            },
        }
    }

    /// Feed bytes; `f(id, fragment)` runs for every fragment, once with an empty fragment for a
    /// zero-length packet.
    pub fn feed(&mut self, mut input: &[u8], mut f: impl FnMut(u8, &[u8])) {
        while !input.is_empty() {
            match &mut self.state {
                State::Header { buf, have } => {
                    let n = (5 - *have).min(input.len());
                    buf[*have..*have + n].copy_from_slice(&input[..n]);
                    *have += n;
                    input = &input[n..];
                    if *have == 5 {
                        let id = buf[0];
                        let left = u32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]);
                        if left == 0 {
                            f(id, &[]);
                            self.state = State::Header {
                                buf: [0; 5],
                                have: 0,
                            };
                        } else {
                            self.state = State::Body { id, left };
                        }
                    }
                }
                State::Body { id, left } => {
                    let n = (*left as usize).min(input.len());
                    f(*id, &input[..n]);
                    input = &input[n..];
                    *left -= n as u32;
                    if *left == 0 {
                        self.state = State::Header {
                            buf: [0; 5],
                            have: 0,
                        };
                    }
                }
            }
        }
    }

    /// True if the stream stopped in the middle of a packet.
    pub fn is_mid_packet(&self) -> bool {
        match &self.state {
            State::Header { have, .. } => *have != 0,
            State::Body { .. } => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Packet bytes are the tail of capture conn3.s2c / conn3.c2s (stock adb 1.0.41, shell
    // 'echo out; echo err >&2; exit 7'), see bench/probes/captures/README.md (a/conn3).
    const WIRE: &[u8] = b"\x01\x04\0\0\0out\n\x02\x04\0\0\0err\n\x03\x01\0\0\0\x07";

    fn collect(chunks: &[&[u8]]) -> (Vec<(u8, Vec<u8>)>, bool) {
        let mut d = Decoder::new();
        let mut v: Vec<(u8, Vec<u8>)> = Vec::new();
        for c in chunks {
            d.feed(c, |id, data| v.push((id, data.to_vec())));
        }
        (v, d.is_mid_packet())
    }

    #[test]
    fn decodes_stdout_stderr_exit_from_capture() {
        let (v, mid) = collect(&[WIRE]);
        assert_eq!(
            v,
            vec![
                (ID_STDOUT, b"out\n".to_vec()),
                (ID_STDERR, b"err\n".to_vec()),
                (ID_EXIT, vec![7]),
            ]
        );
        assert!(!mid);
    }

    #[test]
    fn decodes_the_same_when_split_at_every_byte() {
        let chunks: Vec<&[u8]> = WIRE.chunks(1).collect();
        let (v, mid) = collect(&chunks);
        let mut merged: Vec<(u8, Vec<u8>)> = Vec::new();
        for (id, d) in v {
            match merged.last_mut() {
                Some((lid, ld)) if *lid == id && id != ID_EXIT => ld.extend(d),
                _ => merged.push((id, d)),
            }
        }
        assert_eq!(
            merged,
            vec![
                (ID_STDOUT, b"out\n".to_vec()),
                (ID_STDERR, b"err\n".to_vec()),
                (ID_EXIT, vec![7]),
            ]
        );
        assert!(!mid);
    }

    #[test]
    fn zero_length_packet_is_reported_once() {
        let (v, mid) = collect(&[b"\x01\0\0\0\0"]);
        assert_eq!(v, vec![(ID_STDOUT, vec![])]);
        assert!(!mid);
    }

    #[test]
    fn truncated_stream_is_mid_packet() {
        let (v, mid) = collect(&[b"\x01\x04\0\0\0ou"]);
        assert_eq!(v, vec![(ID_STDOUT, b"ou".to_vec())]);
        assert!(mid);
        let (_, mid) = collect(&[b"\x01\x04\0"]);
        assert!(mid);
    }

    #[test]
    fn length_is_u32_little_endian() {
        // 0x00000102 = 258 bytes
        let mut wire = vec![ID_STDOUT, 0x02, 0x01, 0, 0];
        wire.extend(std::iter::repeat_n(b'a', 258));
        wire.extend_from_slice(b"\x03\x01\0\0\0\x00");
        let (v, _) = collect(&[&wire]);
        let total: usize = v
            .iter()
            .filter(|(i, _)| *i == ID_STDOUT)
            .map(|(_, d)| d.len())
            .sum();
        assert_eq!(total, 258);
        assert_eq!(v.last().unwrap(), &(ID_EXIT, vec![0]));
    }

    #[test]
    fn unknown_ids_are_passed_through_not_fatal() {
        let (v, _) = collect(&[b"\x09\x01\0\0\0z\x03\x01\0\0\0\x01"]);
        assert_eq!(v, vec![(9, b"z".to_vec()), (ID_EXIT, vec![1])]);
    }

    #[test]
    fn close_stdin_packet_is_five_bytes() {
        // capture conn3.c2s tail: 04 00 00 00 00
        let mut out = Vec::new();
        encode_packet(ID_CLOSE_STDIN, &[], &mut out);
        assert_eq!(out, b"\x04\0\0\0\0");
    }

    #[test]
    fn stdin_packet_header() {
        // shell_protocol.h kIdStdin = 0, 4-byte LE length (ShellProtocol::Write)
        let mut out = Vec::new();
        encode_packet(ID_STDIN, b"hi\n", &mut out);
        assert_eq!(out, b"\0\x03\0\0\0hi\n");
    }

    #[test]
    fn service_string_matches_capture() {
        // capture conn3.c2s (TERM=xterm) and conn13.c2s (TERM=xterm-256color); without TERM
        // (`env -u TERM`, capture a/conn3.c2s)
        assert_eq!(
            shell_service(Some("xterm"), "true"),
            "shell,v2,TERM=xterm,raw:true"
        );
        assert_eq!(
            shell_service(None, "echo out; echo err >&2; exit 7"),
            "shell,v2,raw:echo out; echo err >&2; exit 7"
        );
    }

    // ---- Demux: the capture-style consumer used for adb2's internal byte streams ----

    #[test]
    fn demux_separates_stdout_stderr_and_exit_from_capture() {
        let mut d = Demux::new(1024);
        let mut out = Vec::new();
        d.feed(WIRE, &mut out);
        assert_eq!(
            out,
            b"out
"
        );
        assert_eq!(
            d.stderr(),
            b"err
"
        );
        assert_eq!(d.exit(), Some(7));
        assert!(!d.is_mid_packet());
    }

    #[test]
    fn demux_is_split_invariant_and_caps_stderr() {
        let mut d = Demux::new(2);
        let mut out = Vec::new();
        for b in WIRE.chunks(1) {
            d.feed(b, &mut out);
        }
        assert_eq!(
            out,
            b"out
"
        );
        assert_eq!(d.stderr(), b"er"); // capped: the rest is read and dropped
        assert_eq!(d.exit(), Some(7));
    }

    #[test]
    fn demux_has_no_exit_until_the_exit_packet() {
        let mut d = Demux::new(16);
        let mut out = Vec::new();
        d.feed(b"\x01\x01\0\0\0a", &mut out);
        assert_eq!((out.as_slice(), d.exit()), (&b"a"[..], None));
    }

    #[test]
    fn stdin_chunks_frames_large_writes_and_ends_with_close_stdin() {
        // shell_protocol.h: kIdStdin=0 / kIdCloseStdin=4, 4-byte LE length; max packet 64 KiB
        let data = vec![7u8; 70_000];
        let mut wire = Vec::new();
        encode_stdin(&data, &mut wire);
        assert_eq!(&wire[..5], b"\0\0\0\x01\0"); // 65536 = 0x00010000
        assert_eq!(wire.len(), 70_000 + 2 * 5);
        let mut tail = Vec::new();
        encode_packet(ID_CLOSE_STDIN, &[], &mut tail);
        assert_eq!(tail, b"\x04\0\0\0\0");
    }

    #[test]
    fn demux_edge_cases() {
        let mut d = Demux::new(16);
        let mut out = Vec::new();
        // zero-length stdout, unknown id, zero-length exit: nothing recorded
        d.feed(b"\x01\0\0\0\0\x09\x01\0\0\0z\x03\0\0\0\0", &mut out);
        assert!(out.is_empty() && d.exit().is_none() && d.stderr().is_empty());
        // a header split across reads, then a real exit
        d.feed(b"\x03\x01", &mut out);
        assert!(d.is_mid_packet());
        d.feed(b"\0\0\0\x05", &mut out);
        assert_eq!(d.exit(), Some(5));
        assert!(!d.is_mid_packet());
    }
}
