//! Requests of the UI helper (`android/ui-helper`), a resident `app_process` that connects
//! UiAutomation on its first request and answers over the resident agent's authenticated session
//! (`crate::auth`, same handshake and per-frame MAC). Sans-IO.
//!
//! ```text
//! OP_UI_DUMP     payload: u32le idle_ms [, u32le ttl_secs]
//!                                              -> OK: the dump's XML bytes, as `uiautomator dump` writes them.
//!                                                 ttl_secs (optional) sets the ui idle TTL from now on.
//! OP_UI_DUMP_FILE payload: u32le idle_ms, then the UTF-8 path (absolute, no control characters)
//!                                              -> OK (empty): the helper wrote the dump to that path with the
//!                                                 platform's own dumper, as `uiautomator dump <path>` does.
//! OK payload of 0x20 and 0x22: u32le slot_ttl_ms, then the body (0x20: the XML; 0x22: empty).
//!                slot_ttl_ms is how long the helper keeps UiAutomation connected after this
//!                reply unless another ui request comes (its ui idle TTL): the time during which
//!                stock `uiautomator` is killed; a client's marker expiry is the reply's end + this + 2 s slack.
//!                The 0x21 reply and every ERR payload carry no TTL.
//! OP_UI_RELEASE  payload: empty                -> the helper disconnects UiAutomation and stops
//!                                                 accepting, then OK (empty), then exits
//! ERR payload:   "<code>\n<message>"           code is one of the `ERR_*` tokens below
//! ```
//! A helper at its connection limit sends [`BUSY`] instead of the greeting and closes.
//! Op codes start at 0x20 so they can never be mistaken for an agent op (0x01..0x07).

pub const OP_UI_DUMP: u8 = 0x20;
pub const OP_UI_RELEASE: u8 = 0x21;
pub const OP_UI_DUMP_FILE: u8 = 0x22;

/// Longest path of a [`OP_UI_DUMP_FILE`] request (the helper refuses more).
pub const MAX_DUMP_PATH: usize = 4096;

/// `idle_ms`, then `path`; `None` when the helper would refuse it (relative, empty, too long, a
/// control character).
pub fn dump_file_payload(idle_ms: u32, path: &str) -> Option<Vec<u8>> {
    if !path.starts_with('/') || path.len() > MAX_DUMP_PATH || path.chars().any(|c| c.is_control())
    {
        return None;
    }
    let mut b = idle_ms.to_le_bytes().to_vec();
    b.extend_from_slice(path.as_bytes());
    Some(b)
}

/// UiAutomation could not be connected because another client owns the slot
/// (`UiAutomationManager.java:127-130` "already registered!", android-17.0.0_r2).
pub const ERR_ALREADY_REGISTERED: &str = "already_registered";
/// The active window had no root node after the helper's retry window.
pub const ERR_NO_ROOT: &str = "no_root";
/// No accessibility event gap of `idle_ms` within the global timeout: stock's "could not get idle state".
pub const ERR_NOT_IDLE: &str = "not_idle";
/// A `dump_file` target the helper cannot reproduce faithfully (a link, a device node, a
/// directory, a parent that resolves into /proc, /dev or /sys): the client releases and runs stock.
pub const ERR_NOT_SERVABLE: &str = "not_servable";
/// Anything else (`message` carries the original code, if any).
pub const ERR_OTHER: &str = "other";
const KNOWN: [&str; 4] = [
    ERR_ALREADY_REGISTERED,
    ERR_NO_ROOT,
    ERR_NOT_IDLE,
    ERR_NOT_SERVABLE,
];

/// What a helper at its connection limit sends in place of the auth greeting (`A2AL`), before any
/// handshake byte: "full". Unauthenticated, so it proves nothing about the peer, and nothing has
/// been sent to it: a client reads it as busy, never as a squatter (`--via agent` and a release
/// report it, `auto` runs the stock route).
pub const BUSY: &[u8; 4] = b"A2BY";

/// The ok payload of a dump op: `(slot_ttl_ms, body)`.
pub fn split_ok(p: &[u8]) -> Option<(u32, &[u8])> {
    let (t, body) = p.split_at_checked(4)?;
    Some((u32::from_le_bytes(t.try_into().ok()?), body))
}

/// `idle_ms` followed by the ui idle TTL the helper should apply from now on.
pub fn dump_payload_ttl(idle_ms: u32, ttl_secs: u32) -> [u8; 8] {
    let mut b = [0u8; 8];
    b[..4].copy_from_slice(&idle_ms.to_le_bytes());
    b[4..].copy_from_slice(&ttl_secs.to_le_bytes());
    b
}

/// `(idle_ms, ttl_secs)` of a dump request: the four-byte or the eight-byte form.
pub fn parse_dump_request(p: &[u8]) -> Option<(u32, Option<u32>)> {
    match p.len() {
        4 => Some((u32::from_le_bytes(p.try_into().ok()?), None)),
        8 => Some((
            u32::from_le_bytes(p[..4].try_into().ok()?),
            Some(u32::from_le_bytes(p[4..].try_into().ok()?)),
        )),
        _ => None,
    }
}

pub fn dump_payload(idle_ms: u32) -> [u8; 4] {
    idle_ms.to_le_bytes()
}

/// `None` unless the payload is exactly the four bytes of [`dump_payload`].
pub fn parse_dump_payload(p: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(p.try_into().ok()?))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiError {
    /// One of the `ERR_*` tokens.
    pub code: &'static str,
    pub message: String,
}

/// Decode an ERR payload. A code this version does not know is not lost: it becomes `other` and
/// stays in the message.
pub fn parse_error(p: &[u8]) -> UiError {
    let text = String::from_utf8_lossy(p);
    if let Some((code, msg)) = text.split_once('\n') {
        if let Some(k) = KNOWN.iter().find(|k| **k == code) {
            return UiError {
                code: k,
                message: msg.to_owned(),
            };
        }
        return UiError {
            code: ERR_OTHER,
            message: format!("{code}: {msg}"),
        };
    }
    UiError {
        code: ERR_OTHER,
        message: text.into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{Frame, STATUS_ERR, STATUS_OK};
    use crate::auth::{Client, Server, ServerHello};

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    }
    fn arr<const N: usize>(s: &str) -> [u8; N] {
        unhex(s).try_into().unwrap()
    }

    #[test]
    fn a_dump_reply_leads_with_the_slot_ttl() {
        // 120000 ms = c0 d4 01 00, then the body
        let p = [0xc0, 0xd4, 0x01, 0x00, b'<', b'x'];
        assert_eq!(split_ok(&p), Some((120_000, &b"<x"[..])));
        assert_eq!(split_ok(&p[..4]), Some((120_000, &b""[..])));
        assert_eq!(split_ok(&p[..3]), None);
    }

    #[test]
    fn a_not_servable_error_is_a_known_code() {
        let e = parse_error(b"not_servable\nthe target is not a plain file path");
        assert_eq!(e.code, ERR_NOT_SERVABLE);
    }

    #[test]
    fn dump_file_payload_is_idle_then_the_path() {
        // 1000 ms = e8 03 00 00 little endian, then "/sdcard/x.xml" in ASCII
        assert_eq!(
            dump_file_payload(1000, "/sdcard/x.xml").unwrap(),
            unhex("e8030000")
                .into_iter()
                .chain(*b"/sdcard/x.xml")
                .collect::<Vec<u8>>()
        );
        assert_eq!(OP_UI_DUMP_FILE, 0x22);
        for bad in ["", "x.xml", "/a\nb", "/a\0b"] {
            assert!(dump_file_payload(1, bad).is_none(), "{bad:?}");
        }
        assert!(dump_file_payload(1, &format!("/{}", "a".repeat(MAX_DUMP_PATH))).is_none());
    }

    // Literals: python3 hmac/struct, bench/probes/resident-agent/vectors.py ("ui helper" block).
    const SECRET: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    const NS: &str = "a0a1a2a3a4a5a6a7a8a9aaabacadaeaf";
    const NC: &str = "b0b1b2b3b4b5b6b7b8b9babbbcbdbebf";
    const GREETING: &str = "4132414c0100a0a1a2a3a4a5a6a7a8a9aaabacadaeaf";
    const SERVER: &str = "5c000200cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc24303132333435363738396162636465663031323334353637383961626364656630313233147838365f36342d6c696e75782d616e64726f69643e922f67520b4d74fd9ca0a3a1ef67bbb22a3fa7d398e92a221a4f2985376d64";
    const REQ_DUMP: &str = "090000002001000000e8030000dbf28a0d429e61486848a5bbdfc752ba63b6892022f8ade6baa80e0857f388b7";
    const REQ_RELEASE: &str =
        "050000002102000000f17c591668c6f026b44b1ad67d12e3ce0652957e1b313e8783ea6733e58b2564";
    const RESP_OK: &str = "3300000000010000003c3f786d6c2076657273696f6e3d27312e30273f3e3c68696572617263687920726f746174696f6e3d2230222f3e835d7ce3363b718f5449003854bab1c730d1a84d5952642e1dc8ff363139f306";
    const RESP_ERR: &str = "2f00000001020000006e6f5f726f6f740a746865206163746976652077696e646f7720686173206e6f20726f6f74206e6f646521fb0e67956504a0b867dc31766f7c3f4349a73fb38025249492de9ab23a4557";

    fn client_channel() -> crate::auth::Channel {
        let mut c = Client::new(arr(SECRET), arr(NC));
        let mut out = Vec::new();
        c.feed(&unhex(GREETING), &mut out).unwrap();
        c.feed(&unhex(SERVER), &mut out).unwrap().unwrap().1.channel
    }

    #[test]
    fn a_dump_request_seals_to_the_independent_vector_and_release_follows_it() {
        let mut ch = client_channel();
        let mut wire = Vec::new();
        ch.seal(OP_UI_DUMP, 1, &dump_payload(1000), &mut wire)
            .unwrap();
        assert_eq!(wire, unhex(REQ_DUMP));
        let mut wire = Vec::new();
        ch.seal(OP_UI_RELEASE, 2, &[], &mut wire).unwrap();
        assert_eq!(wire, unhex(REQ_RELEASE));
    }

    const REQ_DUMP_TTL: &str = "0d0000002003000000e8030000580200004fc4ae4157a977ce8a2eddab507e0b3da92f869b7a74cb7e5223e645177e95bc";

    #[test]
    fn a_dump_may_carry_the_ui_ttl_and_the_helper_reads_both_fields() {
        let mut ch = client_channel();
        let mut wire = Vec::new();
        ch.seal(OP_UI_DUMP, 1, &dump_payload(1000), &mut wire)
            .unwrap();
        wire.clear();
        ch.seal(OP_UI_RELEASE, 2, &[], &mut wire).unwrap();
        wire.clear();
        ch.seal(OP_UI_DUMP, 3, &dump_payload_ttl(1000, 600), &mut wire)
            .unwrap();
        assert_eq!(wire, unhex(REQ_DUMP_TTL));
        assert_eq!(parse_dump_request(&dump_payload(7)), Some((7, None)));
        assert_eq!(
            parse_dump_request(&dump_payload_ttl(7, 9)),
            Some((7, Some(9)))
        );
        assert_eq!(parse_dump_request(&[0; 5]), None);
        assert_eq!(parse_dump_request(&[]), None);
    }

    #[test]
    fn a_full_helper_answers_with_a_marker_that_is_not_a_greeting() {
        // python3 b"A2BY", vectors.py ui_busy; the greeting starts with b"A2AL"
        assert_eq!(BUSY, &unhex("41324259")[..]);
        assert_ne!(&BUSY[..], &unhex(GREETING)[..4]);
    }

    #[test]
    fn the_helper_side_opens_a_dump_request_and_reads_its_idle() {
        let hello = ServerHello {
            version: 2,
            sha256: [0xcc; 32],
            boot_id: "0123456789abcdef0123456789abcdef0123".into(),
            abi: "x86_64-linux-android".into(),
        };
        let mut s = Server::new(arr(SECRET), arr(NS), &hello);
        let mut out = Vec::new();
        let mut ch = s
            .feed(
                &unhex(&format!(
                    "{NC}3b64222a1d382dea14b067d1a33adfc1149b79ca3ddff15da432f09e0b9d008e"
                )),
                &mut out,
            )
            .unwrap()
            .unwrap()
            .channel;
        let mut got = Vec::new();
        ch.feed(&unhex(REQ_DUMP), |f| got.push(f)).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].kind, OP_UI_DUMP);
        assert_eq!(parse_dump_payload(&got[0].payload), Some(1000));
        assert_eq!(parse_dump_payload(&[1, 2, 3]), None);
    }

    #[test]
    fn replies_decode_to_xml_or_a_typed_error() {
        let mut ch = client_channel();
        let mut got: Vec<Frame> = Vec::new();
        ch.feed(&unhex(RESP_OK), |f| got.push(f)).unwrap();
        ch.feed(&unhex(RESP_ERR), |f| got.push(f)).unwrap();
        assert_eq!(got[0].kind, STATUS_OK);
        assert_eq!(&got[0].payload[..5], b"<?xml");
        assert_eq!(got[1].kind, STATUS_ERR);
        let e = parse_error(&got[1].payload);
        assert_eq!(e.code, ERR_NO_ROOT);
        assert_eq!(e.message, "the active window has no root node");
    }

    #[test]
    fn an_error_without_a_known_code_is_kept_whole_as_other() {
        let e = parse_error(b"boom");
        assert_eq!(e.code, ERR_OTHER);
        assert_eq!(e.message, "boom");
        let e = parse_error(b"weird_code\nmsg");
        assert_eq!(e.code, ERR_OTHER);
        assert_eq!(e.message, "weird_code: msg");
        assert_eq!(parse_error(b"not_idle\nx").code, ERR_NOT_IDLE);
        assert_eq!(
            parse_error(b"already_registered\nx").code,
            ERR_ALREADY_REGISTERED
        );
    }
}
