//! Smart-socket codec: the client <-> adb server protocol (`host:` / `host-serial:` services,
//! OKAY/FAIL replies, the `host:tport` transport id).

/// Largest payload `SendProtocolString` accepts: `MAX_PAYLOAD - 4`
/// (`adb_io.cpp:37`, `MAX_PAYLOAD` = 1 MiB at `adb.h:35`). The 4 hex digits of the length prefix
/// can only express 0xFFFF, so we refuse anything above that (stock would send a malformed prefix).
pub const MAX_REQUEST: usize = 0xFFFF;

/// How the client picks a device (`client/adb_client.cpp:80-100` for the switch service,
/// `format_host_command` at `:411-428` for host queries).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selector {
    Serial(String),
    TransportId(u64),
    Usb,
    Local,
    Any,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Okay,
    Fail(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplyError {
    /// The 4 status bytes were neither `OKAY` nor `FAIL`.
    BadStatus([u8; 4]),
    /// The 4-byte FAIL length was not 4 hex digits.
    BadLength([u8; 4]),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestTooLong(pub usize);

/// `{len:04x}{payload}` (`SendProtocolString`, `adb_io.cpp:35-46`).
pub fn encode_request(payload: &[u8], out: &mut Vec<u8>) -> Result<(), RequestTooLong> {
    if payload.len() > MAX_REQUEST {
        return Err(RequestTooLong(payload.len()));
    }
    out.reserve(4 + payload.len());
    out.extend_from_slice(format!("{:04x}", payload.len()).as_bytes());
    out.extend_from_slice(payload);
    Ok(())
}

/// Service that switches the connection to a device, and whether the server then sends the
/// 8-byte transport id (`switch_socket_transport`, `client/adb_client.cpp:75-132`).
pub fn switch_service(sel: &Selector) -> (String, bool) {
    match sel {
        Selector::TransportId(id) => (format!("host:transport-id:{id}"), false),
        Selector::Serial(s) => (format!("host:tport:serial:{s}"), true),
        Selector::Usb => ("host:tport:usb".into(), true),
        Selector::Local => ("host:tport:local".into(), true),
        Selector::Any => ("host:tport:any".into(), true),
    }
}

/// Host query addressed to the selected device (`format_host_command`, `adb_client.cpp:411-428`).
pub fn host_query(sel: &Selector, query: &str) -> String {
    match sel {
        Selector::TransportId(id) => format!("host-transport-id:{id}:{query}"),
        Selector::Serial(s) => format!("host-serial:{s}:{query}"),
        Selector::Usb => format!("host-usb:{query}"),
        Selector::Local => format!("host-local:{query}"),
        Selector::Any => format!("host:{query}"),
    }
}

/// Incremental decoder for `{len:04x}{bytes}` (`ReadProtocolString`, `adb_io.cpp:48-64`).
#[derive(Debug)]
pub struct LenDecoder {
    buf: [u8; 4],
    have: usize,
    msg: Vec<u8>,
    left: Option<usize>,
}

impl Default for LenDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl LenDecoder {
    pub fn new() -> Self {
        Self {
            buf: [0; 4],
            have: 0,
            msg: Vec::new(),
            left: None,
        }
    }

    /// Returns how many bytes were consumed and the string once complete.
    pub fn feed(&mut self, input: &[u8]) -> Result<(usize, Option<Vec<u8>>), ReplyError> {
        let mut used = 0;
        if self.left.is_none() {
            used += fill(&mut self.buf, &mut self.have, input);
            if self.have < 4 {
                return Ok((used, None));
            }
            let len = std::str::from_utf8(&self.buf[..])
                .ok()
                .and_then(|s| usize::from_str_radix(s, 16).ok())
                .ok_or(ReplyError::BadLength(self.buf))?;
            self.msg = Vec::with_capacity(len);
            self.left = Some(len);
        }
        let left = self.left.as_mut().expect("set above");
        let rest = &input[used..];
        let n = (*left).min(rest.len());
        self.msg.extend_from_slice(&rest[..n]);
        *left -= n;
        used += n;
        if *left > 0 {
            return Ok((used, None));
        }
        Ok((used, Some(std::mem::take(&mut self.msg))))
    }
}

#[derive(Debug)]
enum ReplyState {
    Status { buf: [u8; 4], have: usize },
    Fail(LenDecoder),
    Done,
}

/// Incremental OKAY / FAIL<len><msg> decoder (`adb_status`, `adb_client.cpp:134-153`).
#[derive(Debug)]
pub struct ReplyDecoder {
    state: ReplyState,
}

impl Default for ReplyDecoder {
    fn default() -> Self {
        Self::new()
    }
}

fn fill<const N: usize>(buf: &mut [u8; N], have: &mut usize, input: &[u8]) -> usize {
    let n = (N - *have).min(input.len());
    buf[*have..*have + n].copy_from_slice(&input[..n]);
    *have += n;
    n
}

impl ReplyDecoder {
    pub fn new() -> Self {
        Self {
            state: ReplyState::Status {
                buf: [0; 4],
                have: 0,
            },
        }
    }

    /// Feed bytes; returns how many were consumed and the reply once complete. Bytes after the
    /// reply (for example the transport id) are left unconsumed.
    pub fn feed(&mut self, input: &[u8]) -> Result<(usize, Option<Reply>), ReplyError> {
        let mut used = 0;
        loop {
            let rest = &input[used..];
            match &mut self.state {
                ReplyState::Status { buf, have } => {
                    used += fill(buf, have, rest);
                    if *have < 4 {
                        return Ok((used, None));
                    }
                    match &buf[..] {
                        b"OKAY" => {
                            self.state = ReplyState::Done;
                            return Ok((used, Some(Reply::Okay)));
                        }
                        b"FAIL" => self.state = ReplyState::Fail(LenDecoder::new()),
                        _ => return Err(ReplyError::BadStatus(*buf)),
                    }
                }
                ReplyState::Fail(len) => {
                    let (n, msg) = len.feed(rest)?;
                    used += n;
                    return match msg {
                        None => Ok((used, None)),
                        Some(m) => {
                            self.state = ReplyState::Done;
                            Ok((used, Some(Reply::Fail(m))))
                        }
                    };
                }
                ReplyState::Done => return Ok((used, None)),
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TportReply {
    /// OKAY; the id is `Some` when the request was `host:tport:` (8 bytes LE follow).
    Okay(Option<u64>),
    Fail(Vec<u8>),
}

/// Incremental decoder for the reply to a switch-transport request.
#[derive(Debug)]
pub struct TportDecoder {
    reply: ReplyDecoder,
    expect_id: bool,
    okay: bool,
    id: [u8; 8],
    have: usize,
}

impl TportDecoder {
    pub fn new(expect_id: bool) -> Self {
        Self {
            reply: ReplyDecoder::new(),
            expect_id,
            okay: false,
            id: [0; 8],
            have: 0,
        }
    }

    pub fn feed(&mut self, input: &[u8]) -> Result<(usize, Option<TportReply>), ReplyError> {
        let mut used = 0;
        if !self.okay {
            let (n, r) = self.reply.feed(input)?;
            used += n;
            match r {
                None => return Ok((used, None)),
                Some(Reply::Fail(m)) => return Ok((used, Some(TportReply::Fail(m)))),
                Some(Reply::Okay) => {
                    self.okay = true;
                    if !self.expect_id {
                        return Ok((used, Some(TportReply::Okay(None))));
                    }
                }
            }
        }
        used += fill(&mut self.id, &mut self.have, &input[used..]);
        if self.have < 8 {
            return Ok((used, None));
        }
        Ok((
            used,
            Some(TportReply::Okay(Some(u64::from_le_bytes(self.id)))),
        ))
    }
}

/// `true` if the comma-separated feature list (reply of `…:features`) names `feature`.
pub fn has_feature(list: &[u8], feature: &str) -> bool {
    list.split(|&b| b == b',').any(|f| f == feature.as_bytes())
}

/// `host:devices` / `host:devices-l` (`client/commandline.cpp:1750-1766`: `"host:%s%s"` with
/// argv[0] = `devices` and `-l` as the list option, which is why the long form is `devices-l`).
pub fn devices_service(long: bool) -> &'static str {
    if long {
        "host:devices-l"
    } else {
        "host:devices"
    }
}

/// One line of a `host:devices` / `host:devices-l` reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceEntry {
    pub serial: String,
    pub state: String,
    /// Unprefixed word of the long form (the USB device path, for example `usb:1-1`).
    pub devpath: Option<String>,
    pub product: Option<String>,
    pub model: Option<String>,
    pub device: Option<String>,
    pub transport_id: Option<u64>,
}

const NO_SERIAL: &str = "(no serial number)";

/// Parse the server's device list (`append_transport`, `transport.cpp:1478-1505` at
/// android-17.0.0_r2). Short form: `serial\tstate`. Long form: `%-22s %s` then optional devpath,
/// `product:`, `model:`, `device:` and always ` transport_id:<n>`. Blank lines are skipped.
pub fn parse_devices(text: &str) -> Vec<DeviceEntry> {
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let entry = |serial: &str, state: &str| DeviceEntry {
            serial: serial.to_owned(),
            state: state.to_owned(),
            devpath: None,
            product: None,
            model: None,
            device: None,
            transport_id: None,
        };
        if let Some((serial, state)) = line.split_once('\t') {
            out.push(entry(serial, state.trim()));
            continue;
        }
        let (serial, rest) = match line.strip_prefix(NO_SERIAL) {
            Some(r) => (NO_SERIAL, r),
            None => match line.split_once(' ') {
                Some((s, r)) => (s, r),
                None => (line, ""),
            },
        };
        // Right to left: the state may contain spaces (kCsNoPerm), the tail is fixed.
        let mut rest = rest.trim();
        let mut e = entry(serial, "");
        if let Some((head, id)) = rest.rsplit_once(" transport_id:") {
            e.transport_id = id.parse().ok();
            rest = head;
        }
        for (key, slot) in [
            ("device:", &mut e.device),
            ("model:", &mut e.model),
            ("product:", &mut e.product),
        ] {
            if let Some((head, v)) = rest.rsplit_once(' ')
                && let Some(v) = v.strip_prefix(key)
            {
                *slot = Some(v.to_owned());
                rest = head.trim_end();
            }
        }
        if let Some((head, last)) = rest.rsplit_once(' ')
            && last.starts_with("usb:")
        {
            e.devpath = Some(last.to_owned());
            rest = head.trim_end();
        }
        e.state = rest.to_owned();
        out.push(e);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Bytes below are a capture of stock adb 1.0.41 / platform-tools 37.0.0 talking to a stock
    // server (bench/probes/capture_stock.py, 2026-12-20), cross-checked against the cited source.

    fn enc(p: &str) -> Vec<u8> {
        let mut v = Vec::new();
        encode_request(p.as_bytes(), &mut v).unwrap();
        v
    }

    #[test]
    fn request_prefix_is_four_lowercase_hex_digits() {
        // capture conn1.c2s; adb_io.cpp:44 StringPrintf("%04x")
        assert_eq!(enc("host:version"), b"000chost:version");
        // capture conn3.c2s
        assert_eq!(
            enc("host:tport:serial:emulator-5572"),
            b"001fhost:tport:serial:emulator-5572"
        );
        assert_eq!(enc("host:transport-id:1"), b"0013host:transport-id:1");
    }

    #[test]
    fn request_longer_than_ffff_is_refused() {
        let big = vec![b'x'; 0x10000];
        let mut v = Vec::new();
        assert_eq!(encode_request(&big, &mut v), Err(RequestTooLong(0x10000)));
        assert!(v.is_empty());
        assert!(encode_request(&big[..0xFFFF], &mut v).is_ok());
        assert_eq!(&v[..4], b"ffff");
    }

    #[test]
    fn switch_services_match_stock() {
        // client/adb_client.cpp:86-98, captures conn3/conn8/conn13/conn16
        let s = |sel| switch_service(&sel);
        assert_eq!(
            s(Selector::Serial("emulator-5572".into())),
            ("host:tport:serial:emulator-5572".into(), true)
        );
        assert_eq!(s(Selector::Any), ("host:tport:any".into(), true));
        assert_eq!(s(Selector::Local), ("host:tport:local".into(), true));
        assert_eq!(s(Selector::Usb), ("host:tport:usb".into(), true));
        // -t: legacy service, no id in the reply (adb_client.cpp:83-87 read_transport = false)
        assert_eq!(
            s(Selector::TransportId(1)),
            ("host:transport-id:1".into(), false)
        );
    }

    #[test]
    fn host_queries_match_stock() {
        // client/adb_client.cpp:411-428; capture conn2.c2s for the serial form
        let q = |sel| host_query(&sel, "features");
        assert_eq!(
            q(Selector::Serial("emulator-5572".into())),
            "host-serial:emulator-5572:features"
        );
        assert_eq!(q(Selector::TransportId(1)), "host-transport-id:1:features");
        assert_eq!(q(Selector::Usb), "host-usb:features");
        assert_eq!(q(Selector::Local), "host-local:features");
        assert_eq!(q(Selector::Any), "host:features");
    }

    #[test]
    fn okay_reply_leaves_following_bytes_unconsumed() {
        let mut d = ReplyDecoder::new();
        assert_eq!(d.feed(b"OKAY00040029"), Ok((4, Some(Reply::Okay))));
    }

    #[test]
    fn fail_reply_with_message_split_at_every_byte() {
        // capture conn5.s2c
        let wire = b"FAIL0017device 'nope' not found";
        let mut d = ReplyDecoder::new();
        let mut got = None;
        for b in wire {
            let (n, r) = d.feed(std::slice::from_ref(b)).unwrap();
            assert_eq!(n, 1);
            if r.is_some() {
                got = r;
            }
        }
        assert_eq!(got, Some(Reply::Fail(b"device 'nope' not found".to_vec())));
    }

    #[test]
    fn garbage_status_is_an_error() {
        let mut d = ReplyDecoder::new();
        assert_eq!(d.feed(b"WHAT"), Err(ReplyError::BadStatus(*b"WHAT")));
        let mut d = ReplyDecoder::new();
        assert_eq!(d.feed(b"FAILzzzz"), Err(ReplyError::BadLength(*b"zzzz")));
    }

    #[test]
    fn tport_reply_is_okay_plus_eight_le_bytes() {
        // capture conn3.s2c: OKAY then 01 00 00 00 00 00 00 00, then (next layer) OKAY of the service
        let wire = b"OKAY\x01\0\0\0\0\0\0\0OKAY";
        let mut d = TportDecoder::new(true);
        assert_eq!(d.feed(wire), Ok((12, Some(TportReply::Okay(Some(1))))));
        // a larger id, byte order check
        let mut d = TportDecoder::new(true);
        assert_eq!(
            d.feed(b"OKAY\x02\x01\0\0\0\0\0\x80"),
            Ok((12, Some(TportReply::Okay(Some(0x8000_0000_0000_0102)))))
        );
    }

    #[test]
    fn tport_reply_partial_reads() {
        let wire = b"OKAY\x01\0\0\0\0\0\0\0";
        let mut d = TportDecoder::new(true);
        let mut total = 0;
        let mut got = None;
        for chunk in wire.chunks(3) {
            let (n, r) = d.feed(chunk).unwrap();
            total += n;
            if r.is_some() {
                got = r;
            }
        }
        assert_eq!((total, got), (12, Some(TportReply::Okay(Some(1)))));
    }

    #[test]
    fn transport_id_service_reply_has_no_id() {
        // capture conn8.s2c: `OKAY` straight into the next service's OKAY
        let mut d = TportDecoder::new(false);
        assert_eq!(d.feed(b"OKAYOKAY"), Ok((4, Some(TportReply::Okay(None)))));
    }

    #[test]
    fn tport_fail_carries_message() {
        let mut d = TportDecoder::new(true);
        assert_eq!(
            d.feed(b"FAIL0010no devices found"),
            Ok((24, Some(TportReply::Fail(b"no devices found".to_vec()))))
        );
    }

    #[test]
    fn length_prefixed_string_after_okay() {
        // capture a/conn2.s2c: OKAY then `012b` + 299 bytes of feature list (head and tail checked)
        let mut d = LenDecoder::new();
        assert_eq!(d.feed(b"0003cmdXYZ"), Ok((7, Some(b"cmd".to_vec()))));
        // ReadProtocolString, adb_io.cpp:48-64: strtoul(hex) bytes follow; split at every byte
        let wire = b"000bshell_v2,ab";
        let mut d = LenDecoder::new();
        let mut got = None;
        for b in wire.iter() {
            if let (_, Some(m)) = d.feed(std::slice::from_ref(b)).unwrap() {
                got = Some(m);
            }
        }
        assert_eq!(got, Some(b"shell_v2,ab".to_vec()));
        let mut d = LenDecoder::new();
        assert_eq!(d.feed(b"0000"), Ok((4, Some(Vec::new()))));
    }

    #[test]
    fn feature_list_membership_is_exact() {
        // head of the capture conn2.s2c payload
        let l = b"shell_v2,cmd,stat_v2,sendrecv_v2_zstd";
        assert!(has_feature(l, "shell_v2"));
        assert!(has_feature(l, "sendrecv_v2_zstd"));
        assert!(!has_feature(l, "shell"));
        assert!(!has_feature(l, "sendrecv_v2"));
        assert!(!has_feature(b"", "shell_v2"));
    }

    // captures c (`adb devices`) and d (`adb devices -l`), bench/probes/captures/{c,d}/conn2.*
    const DEVICES_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/c/conn2.c2s");
    const DEVICES_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/c/conn2.s2c");
    const DEVICES_L_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/d/conn2.c2s");
    const DEVICES_L_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/d/conn2.s2c");

    #[test]
    fn devices_services_match_the_captures() {
        assert_eq!(enc(devices_service(false)), DEVICES_C2S);
        assert_eq!(enc(devices_service(true)), DEVICES_L_C2S);
    }

    fn payload(capture: &[u8]) -> String {
        // OKAY + {len:04x} + text
        let mut d = LenDecoder::new();
        let (_, m) = d.feed(&capture[4..]).unwrap();
        String::from_utf8(m.unwrap()).unwrap()
    }

    #[test]
    fn parses_short_listing_capture() {
        let l = parse_devices(&payload(DEVICES_S2C));
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].serial, "emulator-5568");
        assert_eq!(l[0].state, "device");
        assert_eq!(l[1].serial, "emulator-5574");
        assert_eq!(l[1].transport_id, None);
        assert_eq!(l[1].product, None);
    }

    #[test]
    fn parses_long_listing_capture() {
        let l = parse_devices(&payload(DEVICES_L_S2C));
        assert_eq!(l.len(), 2);
        assert_eq!(
            l[1],
            DeviceEntry {
                serial: "emulator-5574".into(),
                state: "device".into(),
                devpath: None,
                product: Some("sdk_gphone64_arm64".into()),
                model: Some("sdk_gphone64_arm64".into()),
                device: Some("emu64a".into()),
                transport_id: Some(2),
            }
        );
        assert_eq!(l[0].transport_id, Some(1));
    }

    #[test]
    fn long_listing_variants() {
        // transport.cpp:1478-1505 (`%-22s %s`, optional devpath/product/model/device, id last)
        let t = "0123456789ABCDEF       unauthorized usb:1-1 transport_id:3\n\
                 (no serial number)     offline transport_id:4\n\
                 192.168.1.5:5555       device product:p model:Pixel_9 device:d transport_id:12\n";
        let l = parse_devices(t);
        assert_eq!(l.len(), 3);
        assert_eq!(l[0].serial, "0123456789ABCDEF");
        assert_eq!(l[0].state, "unauthorized");
        assert_eq!(l[0].devpath.as_deref(), Some("usb:1-1"));
        assert_eq!(l[0].transport_id, Some(3));
        assert_eq!(l[1].serial, "(no serial number)");
        assert_eq!(l[1].state, "offline");
        assert_eq!(l[1].transport_id, Some(4));
        assert_eq!(l[2].serial, "192.168.1.5:5555");
        assert_eq!(l[2].model.as_deref(), Some("Pixel_9"));
        assert_eq!(l[2].transport_id, Some(12));
    }

    #[test]
    fn short_listing_variants_and_empty() {
        // transport.cpp:1484-1488 (`serial\tstate`)
        let l = parse_devices("(no serial number)\toffline\nabc\tdevice\n");
        assert_eq!(l[0].serial, "(no serial number)");
        assert_eq!(l[0].state, "offline");
        assert_eq!(l[1].serial, "abc");
        assert!(parse_devices("").is_empty());
    }

    #[test]
    fn long_listing_state_with_spaces_is_parsed_from_the_right() {
        // kCsNoPerm prints UsbNoPermissionsShortHelpText() as the state (adb.cpp:158-159), which has
        // spaces; the tail (devpath, product:, model:, device:, transport_id:) is parsed first.
        let t = "0123456789ABCDEF       no permissions (user in plugdev group; are your udev rules wrong?); see [https://developer.android.com/r/studio-ui/device-permission-help] usb:1-1 product:p model:M device:d transport_id:5\n";
        let l = parse_devices(t);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].serial, "0123456789ABCDEF");
        assert_eq!(
            l[0].state,
            "no permissions (user in plugdev group; are your udev rules wrong?); see [https://developer.android.com/r/studio-ui/device-permission-help]"
        );
        assert_eq!(l[0].devpath.as_deref(), Some("usb:1-1"));
        assert_eq!(l[0].product.as_deref(), Some("p"));
        assert_eq!(l[0].model.as_deref(), Some("M"));
        assert_eq!(l[0].device.as_deref(), Some("d"));
        assert_eq!(l[0].transport_id, Some(5));
    }
}
