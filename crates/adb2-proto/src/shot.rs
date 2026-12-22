//! Screen capture through the UI helper (`android/ui-helper`, ticket #169): one op on the same
//! authenticated session as [`crate::ui`]. Sans-IO.
//!
//! ```text
//! OP_SHOT  payload: empty (the default display)
//!          OK payload:  the PNG, at most MAX_PNG bytes
//!          ERR payload: "<code>\n<message>", code one of unsupported | too_large | capture_failed | other
//! ```
//! The helper answers any other payload with `STATUS_BAD_REQUEST` and `bad_request`.
//! `unsupported` means this device or this frame cannot be reproduced exactly (no display token, a
//! dataspace other than sRGB, an alpha below 255, more than one display, no native library): the
//! host then takes the `screencap` route, as for every other code.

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
    BadRequest,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShotError {
    pub code: ErrorCode,
    /// For an unknown code, the whole error text.
    pub message: String,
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
