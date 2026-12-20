//! JSON mode (ADR-0003): one envelope per invocation on stdout, typed exit codes.
//! The format is documented in `docs/agents/cli-contract.md`.

/// Typed failure kinds of the envelope's `error.kind`, with the process exit code JSON mode uses
/// (PLAN §4, ADR-0003 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    NoDevice,
    DeviceNotFound,
    MultipleDevices,
    Unauthorized,
    Offline,
    Server,
    Protocol,
    Timeout,
    Usage,
    StockAdb,
    /// A signal reached adb2 while a captured stock run was going (exit is 128 + signal).
    Interrupted,
    /// Captured output went past the cap (`ADB2_MAX_OUTPUT_BYTES`, default 64 MiB).
    OutputLimit,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::NoDevice => "no_device",
            Kind::DeviceNotFound => "device_not_found",
            Kind::MultipleDevices => "multiple_devices",
            Kind::Unauthorized => "unauthorized",
            Kind::Offline => "offline",
            Kind::Server => "server",
            Kind::Protocol => "protocol",
            Kind::Timeout => "timeout",
            Kind::Usage => "usage",
            Kind::StockAdb => "stock_adb",
            Kind::Interrupted => "interrupted",
            Kind::OutputLimit => "output_limit",
        }
    }

    /// Process exit code in JSON mode. `server`, `protocol` and `stock_adb` are host-side errors: 14
    /// (ADR-0003 §3, added 2026-12-20).
    pub fn exit(self) -> u8 {
        match self {
            Kind::Usage | Kind::OutputLimit => 2,
            Kind::Interrupted => 130,
            Kind::NoDevice | Kind::DeviceNotFound => 10,
            Kind::MultipleDevices => 11,
            Kind::Unauthorized => 12,
            Kind::Offline => 13,
            Kind::Timeout => 30,
            Kind::Server | Kind::Protocol | Kind::StockAdb => 14,
        }
    }
}

/// Map a server `FAIL` message to a kind (`acquire_one_transport`, `transport.cpp:973-1071` at android-17.0.0_r2).
/// Prefix matches: the unauthorized text continues over several lines.
pub fn classify_fail(msg: &[u8]) -> Kind {
    let has = |p: &str| msg.starts_with(p.as_bytes());
    if has("no devices/emulators found") || has("no emulators found") || has("no devices found") {
        Kind::NoDevice
    } else if (has("device '") && msg.ends_with(b"' not found"))
        || has("no device with transport id")
    {
        Kind::DeviceNotFound
    } else if has("more than one ") {
        Kind::MultipleDevices
    } else if has("device unauthorized") {
        Kind::Unauthorized
    } else if has("device offline")
        || has("device still connecting")
        || has("device still authorizing")
    {
        Kind::Offline
    } else {
        Kind::Server
    }
}

/// Standard base64 with padding (RFC 4648 section 4).
pub fn b64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// A JSON string literal (quotes included) for `s` (RFC 8259 section 7).
pub fn string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The typed kind of a failed stock run, from the last error line stock printed
/// (`adb: <msg>` or `error: <msg>`): the same texts, so the same code as a native failure.
/// `None` for a line that is not one of the device-selection errors.
pub fn classify_stock_stderr(stderr: &[u8]) -> Option<(Kind, String)> {
    let text = String::from_utf8_lossy(stderr);
    text.lines()
        .rev()
        .filter_map(|l| {
            let msg = l
                .strip_prefix("adb: ")
                .or_else(|| l.strip_prefix("error: "))?;
            match classify_fail(msg.as_bytes()) {
                Kind::Server => None,
                k => Some((k, msg.to_owned())),
            }
        })
        .next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fail_texts_of_acquire_one_transport() {
        // transport.cpp (android-17.0.0_r2, fetched from the tag) :979-988 (no match), :1006 :1016
        // :1024 :1032 (ambiguous), :1049-1071 (state).
        let cases: &[(&[u8], Kind)] = &[
            (b"no devices/emulators found", Kind::NoDevice),
            (b"no emulators found", Kind::NoDevice),
            (b"no devices found", Kind::NoDevice),
            (b"device 'nosuch' not found", Kind::DeviceNotFound),
            (b"no device with transport id '7'", Kind::DeviceNotFound),
            (b"more than one device/emulator", Kind::MultipleDevices),
            (b"more than one USB device", Kind::MultipleDevices),
            (b"more than one emulator", Kind::MultipleDevices),
            (b"more than one device with serial abc", Kind::MultipleDevices),
            (
                b"device unauthorized.\nThis adb server's $ADB_VENDOR_KEYS is not set\nTry 'adb kill-server' if that seems wrong.\nOtherwise check for a confirmation dialog on your device.",
                Kind::Unauthorized,
            ),
            (b"device offline", Kind::Offline),
            (b"device still connecting", Kind::Offline),
            (b"device still authorizing", Kind::Offline),
            (b"something new", Kind::Server),
            (b"", Kind::Server),
            (b"\xff\xfe", Kind::Server),
        ];
        for (msg, want) in cases {
            assert_eq!(
                classify_fail(msg),
                *want,
                "{}",
                String::from_utf8_lossy(msg)
            );
        }
    }

    #[test]
    fn exit_codes_follow_plan_section_4() {
        let table = [
            (Kind::NoDevice, "no_device", 10),
            (Kind::DeviceNotFound, "device_not_found", 10),
            (Kind::MultipleDevices, "multiple_devices", 11),
            (Kind::Unauthorized, "unauthorized", 12),
            (Kind::Offline, "offline", 13),
            (Kind::Timeout, "timeout", 30),
            (Kind::Usage, "usage", 2),
            (Kind::Server, "server", 14),
            (Kind::Protocol, "protocol", 14),
            (Kind::StockAdb, "stock_adb", 14),
            (Kind::OutputLimit, "output_limit", 2),
            (Kind::Interrupted, "interrupted", 130),
        ];
        for (k, name, code) in table {
            assert_eq!((k.name(), k.exit()), (name, code));
        }
    }

    #[test]
    fn base64_matches_rfc4648_vectors() {
        // RFC 4648 section 10
        for (i, o) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(b64(i.as_bytes()), o);
        }
        assert_eq!(b64(&[0xff, 0xfe, 0x00]), "//4A");
    }

    #[test]
    fn strings_are_escaped_per_rfc8259() {
        assert_eq!(
            string("a\"b\\c\n\t\r\u{1}\u{7f}é"),
            "\"a\\\"b\\\\c\\n\\t\\r\\u0001\u{7f}é\""
        );
    }
}
