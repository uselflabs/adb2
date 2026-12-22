//! Host side of the resident helper's capture op (#169, `adb2_proto::shot`): one op on a
//! [`UiSession`], and the push of the one library file a helper may ask for. Nothing here sends a
//! ui op, releases a helper or replaces one.

use super::capture as capture_command;
use super::ui_helper::{
    ConnectError, FRESH_HANDSHAKE, Jar, Miss, OpenError, StartError, UiSession, connect_started,
    device_dir, start,
};
use super::*;
use adb2_proto::shot::{OP_SHOT, SHOT_REQUEST, ShotError, library_name, parse_reply};

/// The capture library for one ABI, with the digest the helper's dex holds for it.
pub struct ShotLib {
    pub abi: &'static str,
    pub bytes: &'static [u8],
    pub sha256: [u8; 32],
}

#[derive(Debug)]
pub enum CaptureError {
    /// The helper answered with a typed error, or with bytes that are no PNG.
    Helper(ShotError),
    /// The connection failed.
    Session(AgentError),
}

impl std::fmt::Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CaptureError::Helper(e) => write!(f, "{}: {}", code_name(e), e.message),
            CaptureError::Session(e) => write!(f, "the helper's connection failed: {e}"),
        }
    }
}

/// The wire token of the code (`adb2_proto::shot`).
fn code_name(e: &ShotError) -> &'static str {
    use adb2_proto::shot::ErrorCode::*;
    match e.code {
        Unsupported => "unsupported",
        TooLarge => "too_large",
        CaptureFailed => "capture_failed",
        NoLibrary => "no_library",
        BadLibrary => "bad_library",
        BadRequest => "bad_request",
        Other => "other",
    }
}

/// One `OP_SHOT` round trip: the PNG, whole.
pub fn capture(s: &mut UiSession, deadline: Deadline) -> Result<Vec<u8>, CaptureError> {
    let session = |e: AgentError| CaptureError::Session(e);
    s.io.set_deadline(Some(deadline));
    let id = s.next_id;
    s.next_id = s.next_id.wrapping_add(1);
    let mut buf = Vec::with_capacity(48);
    s.chan
        .seal(OP_SHOT, id, SHOT_REQUEST, &mut buf)
        .map_err(|e| session(e.into()))?;
    s.io.write_all(&buf).map_err(|e| session(e.into()))?;
    let f = s.recv().map_err(session)?;
    if f.id != id {
        return Err(session(AgentError::Protocol(format!(
            "response id {} for request {id}",
            f.id
        ))));
    }
    let png = parse_reply(f.kind, &f.payload).map_err(CaptureError::Helper)?;
    if let Err(why) = crate::screenshot::check_png(png) {
        return Err(CaptureError::Helper(ShotError {
            code: adb2_proto::shot::ErrorCode::Other,
            message: format!("the reply is not a whole PNG: {why}"),
        }));
    }
    Ok(f.payload)
}

/// [`capture`], pushing the library a `no_library` or `bad_library` answer asks for and asking
/// once more. Only a library of `libs` with exactly the wanted digest is ever pushed.
pub fn capture_pushing(
    s: &mut UiSession,
    server: &Server,
    sel: &Selector,
    secret: &[u8; 32],
    libs: &[ShotLib],
    deadline: Deadline,
) -> Result<Vec<u8>, CaptureError> {
    let first = capture(s, deadline);
    let Err(CaptureError::Helper(e)) = &first else {
        return first;
    };
    let Some((abi, sha256)) = e.wanted_library() else {
        return first;
    };
    let Some(lib) = libs.iter().find(|l| l.abi == abi && l.sha256 == sha256) else {
        return first;
    };
    push_library(server, sel, secret, lib, deadline).map_err(CaptureError::Session)?;
    capture(s, deadline)
}

/// Mode 444, under a temporary name, then renamed into place. The name comes from our digest,
/// never from the reply's text.
fn push_library(
    server: &Server,
    sel: &Selector,
    secret: &[u8; 32],
    lib: &ShotLib,
    deadline: Deadline,
) -> Result<(), AgentError> {
    let path = format!("{}/{}", device_dir(secret), library_name(&lib.sha256));
    let part = format!("{path}.part.{}", unique_suffix());
    let cmd = format!(
        "umask 077; head -c {} > {part} && chmod 444 {part} && mv -f {part} {path} || {{ rm -f {part}; exit 1; }}",
        lib.bytes.len()
    );
    let via = PushRoute::pick(server, sel, deadline)?;
    let r = capture_command(server, sel, &cmd, Some(lib.bytes), deadline, via)?;
    if via == PushRoute::ShellV2 && r.exit != Some(0) {
        return Err(AgentError::Protocol(format!(
            "pushing the capture library failed (exit {:?}): {}",
            r.exit,
            String::from_utf8_lossy(&r.stderr).trim()
        )));
    }
    Ok(())
}

/// `ro.build.version.sdk`; `None` when the answer is not a number.
pub fn sdk_level(
    server: &Server,
    sel: &Selector,
    deadline: Deadline,
) -> Result<Option<u32>, AgentError> {
    let via = PushRoute::pick(server, sel, deadline)?;
    let r = capture_command(
        server,
        sel,
        "getprop ro.build.version.sdk",
        None,
        deadline,
        via,
    )?;
    Ok(String::from_utf8_lossy(&r.stdout).trim().parse().ok())
}

/// Start a helper with `jar` (when `sel` has none listening) and connect to it. One of another jar
/// that wins the name meanwhile is left alone and reported.
pub fn start_and_connect(
    server: &Server,
    sel: &Selector,
    secret: &[u8; 32],
    jar: &Jar,
    deadline: Deadline,
) -> Result<UiSession, OpenError> {
    start(server, sel, secret, jar, None, deadline).map_err(|e| match e {
        StartError::Agent(AgentError::Timeout) => OpenError::Fatal(AgentError::Timeout),
        e => OpenError::Start(e),
    })?;
    let (s, _) = connect_started(Duration::from_millis(50), || {
        UiSession::connect_within(server, sel, secret, deadline, FRESH_HANDSHAKE)
    })?;
    if !s.runs_jar(jar) {
        return Err(OpenError::Miss(Miss::Version(
            "the helper that answered runs another adb2 version".into(),
        )));
    }
    Ok(s)
}

/// Whether a connect failed because nothing of ours is listening.
pub fn nothing_listens(e: &ConnectError) -> bool {
    matches!(e, ConnectError::Miss(Miss::NoSocket(_) | Miss::Gone(_)))
}
