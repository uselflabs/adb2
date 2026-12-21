//! One-shot fast screenshot (#74): `screencap | adb2-agent encode png-fast` in a single
//! `shell,v2` call, with the agent deployed once and reused (content-addressed, [`crate::agent`]).
//!
//! Stock's `exec-out screencap -p` spends ~90% of its time in Skia's quality-100 PNG encode; the
//! raw `screencap` plus a fast lossless encoder gives pixel-identical output sooner
//! (`docs/research/screen-ui.md` section 2 B). Everything here either returns a PNG that passed
//! [`check_png`] or an error saying why it did not; the caller then falls back to stock and never
//! guesses. A screenshot only reads the device, so running stock after a failed attempt is safe.

use crate::agent::{
    AgentError, PushRoute, SUPPORTED_ABIS, capture, deploy_tracked, device_abi, exec_capture,
    remote_path, rust_triple_for_abi,
};
use crate::transport::{Deadline, Server};
use adb2_proto::smart::Selector;

/// Exit statuses of [`warm_command`] that are its own. The encoder uses 2, 3, 4 and 64, the shell
/// 126/127; these cannot be mistaken for them.
const EXIT_MISSING: u8 = 97;
const EXIT_ROOT: u8 = 98;

/// The one device command of a warm shot: no PTY (`shell,v2,raw:`), so the raw frame is not mangled.
///
/// It folds the agent's presence and identity check into the capture, so a warm shot is a single
/// device round trip (an ABI query and a `sha256sum` check each cost one more on USB). The agent
/// path is content-addressed (`adb2-agent-<12 hex of sha256>`), written only by [`deploy`]
/// (temporary file, `chmod`, atomic `mv`, then verified by hash), so a file at that name is that
/// content unless someone with the shell uid or root rewrote it. What the command checks is what
/// can still go wrong after a verified deploy: the owner is the running user (`-O`: a file planted
/// by another uid is not used), the file is executable, and its size is the binary's (truncation,
/// an older build under the same name). The same-uid caller is outside the threat model, as for
/// [`crate::agent::AgentSession::open`], which does not bind the running process to a hashed file
/// either. A root adbd never runs anything (the same fail-closed `id -u` guard as
/// [`crate::agent::agent_cmd`]). `screencap`'s own status is hidden by the pipe; the encoder's
/// non-zero exit on a wrong byte count is what catches it.
///
/// `candidates` is `(device path, byte size)` per agent binary the host has, likeliest ABI first.
/// A miss prints a line on stderr and exits [`EXIT_MISSING`]; the caller goes to the cold path.
pub fn warm_command(candidates: &[(String, usize)]) -> String {
    let mut c = String::from(
        "[ \"$(id -u 2>/dev/null || echo 0)\" = 0 ] && { echo 'adb2: adbd is root' >&2; exit 98; }; ",
    );
    for (i, (p, n)) in candidates.iter().enumerate() {
        c.push_str(if i == 0 { "if " } else { "elif " });
        c.push_str(&format!(
            "[ -O {p} ] && [ -x {p} ] && [ \"$(stat -c %s {p} 2>/dev/null)\" = {n} ]; then screencap | {p} encode png-fast; exit $?; "
        ));
    }
    if candidates.is_empty() {
        c.push_str("echo 'adb2: agent missing' >&2; exit 97");
    } else {
        c.push_str("else echo 'adb2: agent missing' >&2; exit 97; fi");
    }
    c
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
    /// The agent is not on the device or is not the file that was deployed (size, owner): nothing
    /// was captured. `install_agent`, then try again, or use stock. Not for 126/127, which is
    /// [`ShotError::AgentExec`].
    AgentMissing { exit: u8, stderr: String },
    /// The agent file is on the device with the right size and owner, but the shell could not run
    /// it (126/127: `noexec` mount, wrong loader). Installing it again cannot help.
    AgentExec { exit: u8, stderr: String },
    /// The shell ran, but the pipeline did not end 0: `screencap` failed or was cut short, or the
    /// frame is of a format the encoder is not verified for.
    Encoder { exit: Option<u8>, stderr: String },
    /// Exit 0 but the bytes are not a complete PNG (never expected; checked anyway).
    BadOutput(String),
}

impl std::fmt::Display for ShotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ShotError::NoShellV2 => f.write_str("the device does not advertise shell_v2"),
            ShotError::Agent(e) => write!(f, "{e}"),
            ShotError::AgentMissing { exit, stderr } => {
                write!(
                    f,
                    "the agent is not usable on the device (exit {exit}): {}",
                    stderr.trim()
                )
            }
            ShotError::AgentExec { exit, stderr } => write!(
                f,
                "the agent is on the device but cannot be executed (exit {exit}): {}",
                stderr.trim()
            ),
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

/// The agent binaries the host has, one per supported ABI (likeliest first).
pub fn load_bins(bin_for: &dyn Fn(&str) -> Option<Vec<u8>>) -> Vec<Vec<u8>> {
    SUPPORTED_ABIS
        .iter()
        .filter_map(|abi| rust_triple_for_abi(abi))
        .filter_map(bin_for)
        .collect()
}

/// Put the agent on the device: the ABI query, then [`deploy`] (verify by hash, push when needed).
/// Returns its path and whether a push happened.
pub fn install_agent(
    server: &Server,
    sel: &Selector,
    bin_for: &dyn Fn(&str) -> Option<Vec<u8>>,
    deadline: Deadline,
) -> Result<(String, bool), AgentError> {
    install_agent_tracked(
        server,
        sel,
        bin_for,
        deadline,
        &std::sync::atomic::AtomicBool::new(false),
    )
}

/// [`install_agent`]; `push_started` is set when the push command is about to be sent (see
/// [`crate::agent::deploy_tracked`]).
pub fn install_agent_tracked(
    server: &Server,
    sel: &Selector,
    bin_for: &dyn Fn(&str) -> Option<Vec<u8>>,
    deadline: Deadline,
    push_started: &std::sync::atomic::AtomicBool,
) -> Result<(String, bool), AgentError> {
    let abi = device_abi(server, sel, deadline)?;
    let bin = rust_triple_for_abi(&abi)
        .and_then(bin_for)
        .ok_or_else(|| AgentError::NoBinary(abi.clone()))?;
    deploy_tracked(server, sel, &bin, deadline, None, push_started)
}

/// Run the installed agent once (`encode png-fast` on an empty stdin, which it rejects with its
/// own non-zero status): proves the shell can execute it, which the hash check of [`deploy`]
/// cannot. [`ShotError::AgentExec`] when it cannot.
pub fn verify_agent_runs(
    server: &Server,
    sel: &Selector,
    path: &str,
    deadline: Deadline,
) -> Result<(), ShotError> {
    let c = capture(
        server,
        sel,
        &format!("{path} encode png-fast </dev/null"),
        None,
        deadline,
        PushRoute::ShellV2,
    )
    .map_err(ShotError::Agent)?;
    match c.exit {
        Some(exit @ (126 | 127)) => Err(ShotError::AgentExec {
            exit,
            stderr: String::from_utf8_lossy(&c.stderr).into_owned(),
        }),
        Some(_) => Ok(()),
        None => Err(ShotError::Encoder {
            exit: None,
            stderr: String::from_utf8_lossy(&c.stderr).into_owned(),
        }),
    }
}

/// After an install that did not finish (the run's deadline, a lost connection): remove the
/// temporary files this process's [`deploy`] may have left (`adb2-agent-<hash>.part.<pid>.*`), so
/// nothing of a cut-off push stays on the device. Best effort, bounded by `deadline`; the final
/// `mv` of a push is atomic, so the agent file itself is never half written.
pub fn remove_own_parts(server: &Server, sel: &Selector, deadline: Deadline) {
    let cmd = format!(
        "rm -f /data/local/tmp/adb2-agent-*.part.{}.*",
        std::process::id()
    );
    let _ = exec_capture(server, sel, &cmd, None, deadline);
}

/// A warm shot: one `shell,v2` call that checks the agent and captures ([`warm_command`]).
/// [`ShotError::AgentMissing`] when the agent has to be installed first.
pub fn capture_warm(
    server: &Server,
    sel: &Selector,
    bins: &[Vec<u8>],
    deadline: Deadline,
) -> Result<Shot, ShotError> {
    if bins.is_empty() {
        return Err(ShotError::Agent(AgentError::NoBinary(
            "no adb2-agent file".into(),
        )));
    }
    // `host:features` is answered by the adb server from what the device announced: no device I/O
    let srv = server.with_deadline(deadline);
    if !srv
        .supports_shell_v2(sel)
        .map_err(AgentError::from)
        .map_err(ShotError::Agent)?
    {
        return Err(ShotError::NoShellV2);
    }
    let cands: Vec<(String, usize)> = bins.iter().map(|b| (remote_path(b), b.len())).collect();
    let c = capture(
        server,
        sel,
        &warm_command(&cands),
        None,
        deadline,
        PushRoute::ShellV2,
    )
    .map_err(ShotError::Agent)?;
    let stderr = String::from_utf8_lossy(&c.stderr).into_owned();
    match c.exit {
        Some(0) => {}
        Some(exit @ (126 | 127)) => return Err(ShotError::AgentExec { exit, stderr }),
        Some(exit @ EXIT_MISSING) => return Err(ShotError::AgentMissing { exit, stderr }),
        Some(EXIT_ROOT) => {
            return Err(ShotError::Agent(AgentError::Unsupported(
                "adbd runs as root".into(),
            )));
        }
        exit => return Err(ShotError::Encoder { exit, stderr }),
    }
    let (width, height) = check_png(&c.stdout).map_err(ShotError::BadOutput)?;
    Ok(Shot {
        png: c.stdout,
        width,
        height,
        pushed: false,
        agent_path: String::new(),
    })
}

/// A shot that installs the agent first when it is missing (the `--via native` route, which may
/// not use stock): [`capture_warm`], on a miss [`install_agent`], then once more. A second miss is
/// an encoder error (the agent was verified by hash and still reports "missing"). An agent that is
/// there but cannot be executed (126/127) is [`ShotError::AgentExec`] at either step, with no
/// install in between. A cut-off install leaves a temporary file; the caller removes it with
/// [`remove_own_parts`].
pub fn capture_png(
    server: &Server,
    sel: &Selector,
    bin_for: &dyn Fn(&str) -> Option<Vec<u8>>,
    deadline: Deadline,
) -> Result<Shot, ShotError> {
    capture_png_tracked(
        server,
        sel,
        bin_for,
        deadline,
        deadline,
        &std::sync::atomic::AtomicBool::new(false),
    )
}

/// [`capture_png`] with a shorter `install_deadline` for the install alone (the caller keeps a
/// reserve to clean up after a push the deadline cut off; a shot with nothing to install uses the
/// whole `deadline`). `push_started` is set when a push is about to be sent, so a caller that gets
/// an error knows whether a temporary file may need removing.
pub fn capture_png_tracked(
    server: &Server,
    sel: &Selector,
    bin_for: &dyn Fn(&str) -> Option<Vec<u8>>,
    deadline: Deadline,
    install_deadline: Deadline,
    push_started: &std::sync::atomic::AtomicBool,
) -> Result<Shot, ShotError> {
    let bins = load_bins(bin_for);
    match capture_warm(server, sel, &bins, deadline) {
        Err(ShotError::AgentMissing { .. }) => {}
        r => return r,
    }
    let (path, pushed) =
        install_agent_tracked(server, sel, bin_for, install_deadline, push_started)
            .map_err(ShotError::Agent)?;
    match capture_warm(server, sel, &bins, deadline) {
        Ok(mut s) => {
            s.pushed = pushed;
            s.agent_path = path;
            Ok(s)
        }
        Err(ShotError::AgentMissing { exit, stderr }) => Err(ShotError::Encoder {
            exit: Some(exit),
            stderr,
        }),
        e => e,
    }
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
    fn the_warm_command_checks_owner_mode_and_size_before_it_runs_the_agent() {
        let c = warm_command(&[("/d/a1".into(), 10), ("/d/a2".into(), 20)]);
        assert!(c.contains("[ -O /d/a1 ] && [ -x /d/a1 ] && [ \"$(stat -c %s /d/a1 2>/dev/null)\" = 10 ]; then screencap | /d/a1 encode png-fast; exit $?; "));
        assert!(c.contains("elif [ -O /d/a2 ]"));
        assert!(
            c.starts_with("[ \"$(id -u"),
            "the root guard comes first: {c}"
        );
        assert!(c.ends_with("exit 97; fi"));
    }
}
