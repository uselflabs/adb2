//! One-shot fast screenshot (#74): `screencap | adb2-agent encode png-fast` in a single
//! `shell,v2` call, with the agent deployed once and reused (content-addressed, [`crate::agent`]).
//!
//! Stock's `exec-out screencap -p` spends ~90% of its time in Skia's quality-100 PNG encode; the
//! raw `screencap` plus a fast lossless encoder gives pixel-identical output sooner
//! (`docs/research/screen-ui.md` section 2 B). Everything here either returns a PNG that passed
//! [`check_png`] or an error saying why it did not; the caller then falls back to stock and never
//! guesses. A screenshot only reads the device, so running stock after a failed attempt is safe.

use crate::agent::{
    AgentError, PushRoute, capture, deploy, device_abi, remote_path, rust_triple_for_abi,
};
use crate::transport::{Deadline, Server};
use adb2_proto::smart::Selector;

/// The device command. No PTY (`shell,v2,raw:`), so the raw frame is not mangled by line
/// discipline. `screencap`'s own exit status is hidden by the pipe: the encoder exits non-zero
/// when the byte count is not `w*h*4` (`adb2_agent::pngenc`), which is what catches it.
pub fn command(agent_path: &str) -> String {
    format!("screencap | {agent_path} encode png-fast")
}

#[derive(Debug)]
pub struct Shot {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// The agent binary was pushed by this call (cold start); false when it was already there.
    pub pushed: bool,
    pub agent_path: String,
}

#[derive(Debug)]
pub enum ShotError {
    /// The device does not advertise `shell_v2`.
    NoShellV2,
    /// No agent for this ABI, cannot deploy, root adbd, or a transport failure on the way.
    Agent(AgentError),
    /// The shell ran, but the pipeline did not end 0: `screencap` failed or was cut short, the
    /// frame is of a format the encoder is not verified for, or the agent cannot execute.
    Encoder { exit: Option<u8>, stderr: String },
    /// Exit 0 but the bytes are not a complete PNG (never expected; checked anyway).
    BadOutput(String),
}

impl std::fmt::Display for ShotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ShotError::NoShellV2 => f.write_str("the device does not advertise shell_v2"),
            ShotError::Agent(e) => write!(f, "{e}"),
            ShotError::Encoder { exit, stderr } => {
                match exit {
                    Some(c) => write!(f, "screencap | encoder exited {c}")?,
                    None => f.write_str("screencap | encoder ended without an exit status")?,
                }
                let s = stderr.trim();
                if s.is_empty() {
                    Ok(())
                } else {
                    write!(f, ": {s}")
                }
            }
            ShotError::BadOutput(m) => write!(f, "the encoder's output is not a PNG: {m}"),
        }
    }
}

/// Capture one screenshot. `bin_for(triple)` returns the agent binary for a Rust target triple.
pub fn capture_png(
    server: &Server,
    sel: &Selector,
    bin_for: &dyn Fn(&str) -> Option<Vec<u8>>,
    deadline: Deadline,
) -> Result<Shot, ShotError> {
    let srv = server.with_deadline(deadline);
    if !srv
        .supports_shell_v2(sel)
        .map_err(AgentError::from)
        .map_err(ShotError::Agent)?
    {
        return Err(ShotError::NoShellV2);
    }
    let abi = device_abi(server, sel, deadline).map_err(ShotError::Agent)?;
    let bin = rust_triple_for_abi(&abi)
        .and_then(bin_for)
        .ok_or_else(|| ShotError::Agent(AgentError::NoBinary(abi.clone())))?;
    let (path, pushed) = deploy(server, sel, &bin, deadline).map_err(ShotError::Agent)?;
    debug_assert_eq!(path, remote_path(&bin));
    let c = capture(
        server,
        sel,
        &command(&path),
        None,
        deadline,
        PushRoute::ShellV2,
    )
    .map_err(ShotError::Agent)?;
    if c.exit != Some(0) {
        return Err(ShotError::Encoder {
            exit: c.exit,
            stderr: String::from_utf8_lossy(&c.stderr).into_owned(),
        });
    }
    let (width, height) = check_png(&c.stdout).map_err(ShotError::BadOutput)?;
    Ok(Shot {
        png: c.stdout,
        width,
        height,
        pushed,
        agent_path: path,
    })
}

const MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
/// The last chunk of every PNG: length 0, type `IEND`, its fixed CRC (PNG spec 11.2.5).
const IEND: &[u8; 12] = b"\0\0\0\0IEND\xaeB`\x82";

/// Signature, an IHDR first, and a closing IEND: a stream cut anywhere fails one of the three.
/// Returns `(width, height)`.
pub fn check_png(b: &[u8]) -> Result<(u32, u32), String> {
    if b.len() < 8 + 25 + IEND.len() || &b[..8] != MAGIC {
        return Err(format!("{} bytes, no PNG signature/header", b.len()));
    }
    if &b[12..16] != b"IHDR" || b[8..12] != 13u32.to_be_bytes() {
        return Err("first chunk is not IHDR".into());
    }
    if !b.ends_with(IEND) {
        return Err("no closing IEND chunk (truncated)".into());
    }
    let w = u32::from_be_bytes(b[16..20].try_into().expect("4 bytes"));
    let h = u32::from_be_bytes(b[20..24].try_into().expect("4 bytes"));
    Ok((w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 1x1 RGBA PNG: signature, IHDR, IDAT, IEND. `check_png` reads structure only, never CRCs,
    /// so this test pins the layout it relies on, not the pixel data.
    const ONE_PX: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    #[test]
    fn a_complete_png_reports_its_size() {
        assert_eq!(check_png(ONE_PX), Ok((1, 1)));
    }

    #[test]
    fn a_cut_or_foreign_stream_is_rejected() {
        for n in [0, 7, 20, ONE_PX.len() - 1, ONE_PX.len() - 12] {
            assert!(check_png(&ONE_PX[..n]).is_err(), "cut at {n}");
        }
        let mut bad = ONE_PX.to_vec();
        bad[0] = 0;
        assert!(check_png(&bad).is_err());
        assert!(check_png(b"error: closed\n").is_err());
    }

    #[test]
    fn the_command_is_screencap_piped_into_the_encoder() {
        assert_eq!(
            command("/data/local/tmp/adb2-agent-0123456789ab"),
            "screencap | /data/local/tmp/adb2-agent-0123456789ab encode png-fast"
        );
    }
}
