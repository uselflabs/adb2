//! Screen capture through the UI helper (`android/ui-helper`, ticket #169): one op on the same
//! authenticated session as [`crate::ui`]. Sans-IO.
//!
//! ```text
//! OP_SHOT  payload: empty (the default display)
//!          OK payload:  the PNG, at most MAX_PNG bytes
//!          ERR payload: "<code>\n<message>", code one of unsupported | too_large |
//!                       capture_failed | no_library | bad_library | other
//! ```
//! The helper answers any other payload with `STATUS_BAD_REQUEST` and `bad_request`.
//! `unsupported` means this device or this frame cannot be reproduced exactly (no display token, a
//! dataspace other than sRGB, an alpha below 255, more than one display, an ABI or API level with
//! no capture library): the host then takes the `screencap` route.
//!
//! The capture library is not in the helper's jar. The helper loads it from its own directory (the
//! one holding the secret) as [`library_name`], after checking the file and its SHA-256 against the
//! digest built into its dex. Without the file the answer is `no_library` and `<abi> <sha256>`; a
//! file that fails the check is `bad_library`, `<abi> <sha256> <reason>`, and is not loaded. The
//! host pushes that one file (mode 0444, under a temporary name, then renamed into place) and asks
//! again, once; neither answer is remembered by the helper. Any other code: the `screencap` route.

use crate::agent::{MAX_FRAME, STATUS_BAD_REQUEST, STATUS_OK};

/// Non-ui ops of the helper start at 0x30 (ui ops are 0x20..0x2f).
pub const OP_SHOT: u8 = 0x30;
pub const SHOT_REQUEST: &[u8] = &[];
/// The largest PNG a reply can hold: a frame's `len` counts kind and id (5 bytes) and the payload.
pub const MAX_PNG: usize = MAX_FRAME as usize - 5;

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    Unsupported,
    TooLarge,
    CaptureFailed,
    /// The helper's directory has no capture library: push it and ask again.
    NoLibrary,
    /// The file under the library's name must not be loaded: push it again and ask again.
    BadLibrary,
    BadRequest,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShotError {
    pub code: ErrorCode,
    /// For an unknown code, the whole error text.
    pub message: String,
}

impl ShotError {
    /// The ABI and SHA-256 of the library a `no_library` or `bad_library` reply asks for.
    /// The message of both is `<abi> <64 hex digits>`, for `bad_library` followed by the reason.
    /// `None` for every other code, and for an ABI the helper does not ship a library for.
    pub fn wanted_library(&self) -> Option<(&str, [u8; 32])> {
        if !matches!(self.code, ErrorCode::NoLibrary | ErrorCode::BadLibrary) {
            return None;
        }
        let mut words = self.message.split(' ');
        let abi = words
            .next()
            .filter(|a| matches!(*a, "arm64-v8a" | "x86_64"))?;
        let hex = words
            .next()
            .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
        let mut sha256 = [0; 32];
        for (i, byte) in sha256.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
        }
        Some((abi, sha256))
    }
}

/// The file name, in the helper's directory, of the library with this SHA-256.
/// Content-addressed, so a helper of another build asks for its own file.
pub fn library_name(sha256: &[u8; 32]) -> String {
    let hex: String = sha256[..6].iter().map(|b| format!("{b:02x}")).collect();
    format!("libadb2shot-{hex}.so")
}

/// The PNG of an `OP_SHOT` reply frame (`status` is its kind byte).
pub fn parse_reply(status: u8, payload: &[u8]) -> Result<&[u8], ShotError> {
    if status == STATUS_OK {
        if payload.starts_with(PNG_SIGNATURE) {
            return Ok(payload);
        }
        return Err(ShotError {
            code: ErrorCode::Other,
            message: format!("the reply of {} bytes is not a PNG", payload.len()),
        });
    }
    let text = String::from_utf8_lossy(payload);
    let known = text.split_once('\n').and_then(|(c, m)| {
        let code = match c {
            "unsupported" => ErrorCode::Unsupported,
            "too_large" => ErrorCode::TooLarge,
            "capture_failed" => ErrorCode::CaptureFailed,
            "no_library" => ErrorCode::NoLibrary,
            "bad_library" => ErrorCode::BadLibrary,
            "bad_request" if status == STATUS_BAD_REQUEST => ErrorCode::BadRequest,
            "other" => ErrorCode::Other,
            _ => return None,
        };
        Some(ShotError {
            code,
            message: m.to_string(),
        })
    });
    Err(known.unwrap_or_else(|| ShotError {
        code: ErrorCode::Other,
        message: text.into_owned(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The PNG signature (PNG specification section 5.2) and the start of an IHDR chunk.
    const PNG_HEAD: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR";

    #[test]
    fn op_and_request_are_outside_the_ui_and_agent_ranges() {
        assert_eq!(OP_SHOT, 0x30);
        assert_eq!(SHOT_REQUEST, b"");
    }

    #[test]
    fn an_ok_reply_is_the_png_bytes() {
        assert_eq!(parse_reply(0, PNG_HEAD), Ok(PNG_HEAD));
    }

    #[test]
    fn an_ok_reply_that_is_not_a_png_is_an_error_not_a_file() {
        for body in [&b""[..], b"\x89PN", b"GIF89a.."] {
            let e = parse_reply(0, body).unwrap_err();
            assert_eq!(e.code, ErrorCode::Other, "{body:?}");
        }
    }

    #[test]
    fn typed_errors_split_into_code_and_message() {
        for (bytes, code, msg) in [
            (
                &b"unsupported\nno display token"[..],
                ErrorCode::Unsupported,
                "no display token",
            ),
            (
                b"too_large\n17000000 bytes",
                ErrorCode::TooLarge,
                "17000000 bytes",
            ),
            (b"capture_failed\nx\ny", ErrorCode::CaptureFailed, "x\ny"),
            (b"other\nboom", ErrorCode::Other, "boom"),
            (b"brand_new\nz", ErrorCode::Other, "brand_new\nz"),
            (b"no newline", ErrorCode::Other, "no newline"),
        ] {
            let e = parse_reply(1, bytes).unwrap_err();
            assert_eq!((e.code, e.message.as_str()), (code, msg));
        }
    }

    /// SHA-256 of the three bytes "abc" (FIPS 180-2 appendix B.1), as 64 hex digits and as bytes.
    const ABC_HEX: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    const ABC: [u8; 32] = [
        0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22,
        0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00,
        0x15, 0xad,
    ];

    #[test]
    fn a_missing_or_bad_library_names_the_one_file_to_push() {
        let e = parse_reply(1, format!("no_library\narm64-v8a {ABC_HEX}").as_bytes()).unwrap_err();
        assert_eq!(e.code, ErrorCode::NoLibrary);
        assert_eq!(e.wanted_library(), Some(("arm64-v8a", ABC)));

        let text = format!("bad_library\nx86_64 {ABC_HEX} is writable by group or others");
        let e = parse_reply(1, text.as_bytes()).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadLibrary);
        assert_eq!(e.wanted_library(), Some(("x86_64", ABC)));
    }

    #[test]
    fn only_a_library_error_with_a_whole_digest_asks_for_a_file() {
        for body in [
            &b"no_library\narm64-v8a"[..],
            b"no_library\narm64-v8a ba7816",
            b"no_library\n",
            b"unsupported\nno native library for armeabi-v7a",
        ] {
            let e = parse_reply(1, body).unwrap_err();
            assert_eq!(e.wanted_library(), None, "{body:?}");
        }
        // the digest names a file the host will write: nothing but hex may reach it
        let e = parse_reply(1, format!("no_library\n../x {ABC_HEX}").as_bytes()).unwrap_err();
        assert_eq!(e.wanted_library(), None, "an ABI the host has no file for");
    }

    #[test]
    fn the_library_is_named_by_its_content() {
        assert_eq!(library_name(&ABC), "libadb2shot-ba7816bf8f01.so");
    }

    #[test]
    fn a_bad_request_status_keeps_its_meaning() {
        let e = parse_reply(2, b"bad_request\nunknown op 48").unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest);
        assert_eq!(e.message, "unknown op 48");
    }

    #[test]
    fn the_largest_png_fills_a_frame_exactly() {
        // frame `len` counts kind (1) + id (4) + payload, and is at most 16 MiB
        assert_eq!(MAX_PNG, 16_777_211);
    }
}
