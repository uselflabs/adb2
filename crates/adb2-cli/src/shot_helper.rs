//! `screenshot` through the resident helper's capture op (#169): the host records, the foreground
//! attempt, the detached start and the explicit `--via agent` form.
//!
//! The foreground call of the default route only ever talks to a helper the host has a record of,
//! and never starts, pushes, replaces or releases anything. A record is written only after a
//! capture has worked in that helper, so the library check, the load and the token probe of a
//! first capture are never paid by the caller. ADR-0004 rule 4 has a documented exception here
//! (`docs/agents/cli-contract.md`): after a shot, a detached process may start the helper.

use adb2_core::agent::AgentError;
use adb2_core::agent::resident::{HUNG_BACKOFF, StateDir, UNSUPPORTED_BACKOFF};
use adb2_core::agent::shot::{self, CaptureError, ShotLib};
use adb2_core::agent::ui_helper::{self, ConnectError, Miss, OpenError, StartError, UiSession};
use adb2_core::screenshot::check_png;
use adb2_core::transport::{Deadline, Server};
use adb2_proto::shot::ErrorCode;
use adb2_proto::smart::Selector;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

/// Built by `android/ui-helper/build.sh` beside the jar, whose dex holds their digests.
pub static LIBS: &[ShotLib] = &[
    ShotLib {
        abi: "arm64-v8a",
        bytes: include_bytes!(concat!(env!("OUT_DIR"), "/libadb2shot-arm64-v8a.so")),
        sha256: include!(concat!(env!("OUT_DIR"), "/shot_arm64_sha256.rs")),
    },
    ShotLib {
        abi: "x86_64",
        bytes: include_bytes!(concat!(env!("OUT_DIR"), "/libadb2shot-x86_64.so")),
        sha256: include!(concat!(env!("OUT_DIR"), "/shot_x86_64_sha256.rs")),
    },
];

/// Just under the helper's 300 s process TTL (`UiHelper`), so that a helper that idled out
/// normally costs no probe.
const RECORD_TTL: Duration = Duration::from_secs(290);
/// The most the default route gives a recorded helper before it takes today's route.
const ATTEMPT: Duration = Duration::from_secs(3);
/// A device below API 34 stays one until it is updated.
const NEVER_BACKOFF: Duration = Duration::from_secs(24 * 3600);
/// A root adbd, or a helper that answered `unsupported`. Not for good: `adb unroot` undoes the
/// first, and the code also covers what passes, such as an HDR frame or a second display.
const NO_CAPTURE_BACKOFF: Duration = Duration::from_secs(3600);
/// The pause between the shot and the helper's start: its JVM and library load take CPU the
/// next shot would want. A first value: rough emulator trials (exploratory, loaded host) showed a
/// second shot no slower than stock's with 0 as with this delay, so they do not decide it, and
/// no phone has been tried.
pub const START_DELAY: Duration = Duration::from_millis(1500);
/// A steady loop of shots still gets its helper after this long.
pub const START_DELAY_MAX: Duration = Duration::from_secs(10);
/// The detached step after its delay: a start (10 s), a token probe (8 s) and a capture (15 s).
pub const START_STEP: Duration = Duration::from_secs(35);

/// [`START_DELAY`], or `ADB2_BG_START_DELAY_MS` in a debug build (tests).
pub fn start_delay() -> Duration {
    match std::env::var("ADB2_BG_START_DELAY_MS")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        Some(ms) if cfg!(debug_assertions) => Duration::from_millis(ms).min(START_DELAY_MAX),
        _ => START_DELAY,
    }
}

/// Sleep `delay`, and again for as long as `recent(delay)` says a shot ran meanwhile, without
/// going past `max` in all.
pub fn wait_for_quiet(
    delay: Duration,
    max: Duration,
    mut sleep: impl FnMut(Duration),
    mut recent: impl FnMut(Duration) -> bool,
) {
    let mut waited = Duration::ZERO;
    loop {
        sleep(delay);
        waited += delay;
        if !recent(delay) || waited + delay > max {
            return;
        }
    }
}

/// The host's memory of one device's helper. Keyed by the jar too: another adb2 build starts clean.
pub struct Host {
    state: StateDir,
    key: String,
    addr: SocketAddr,
}

impl Host {
    pub fn new(addr: SocketAddr, serial: &str) -> Option<Self> {
        let jar: String = crate::ui::JAR
            .sha256
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Some(Host {
            state: StateDir::from_env()?,
            key: format!("{addr:?}|{serial}|{jar}"),
            addr,
        })
    }

    fn name(&self, what: &str) -> String {
        format!("{what}|{}", self.key)
    }

    fn set(&self, what: &str) {
        self.state.flag(&self.name(what));
    }

    fn unset(&self, what: &str) {
        self.state.unflag(&self.name(what));
    }

    fn within(&self, what: &str, window: Duration) -> bool {
        self.state.flagged_within(&self.name(what), window)
    }

    /// A capture has just worked in a helper with our jar. Removed first: rewriting an empty
    /// file need not move its mtime, which is the record's age.
    fn proven(&self) {
        self.unset("shotlive");
        self.set("shotlive");
        self.unset("shothung");
    }

    fn live(&self) -> bool {
        self.within("shotlive", RECORD_TTL)
    }

    fn forget(&self) {
        self.unset("shotlive");
    }

    fn backed_off(&self) -> bool {
        self.within("shotbackoff", UNSUPPORTED_BACKOFF)
            || self.within("shotnever", NEVER_BACKOFF)
            || self.within("shotunsupported", NO_CAPTURE_BACKOFF)
            || self.within("shothung", HUNG_BACKOFF)
    }

    /// Mark that a shot is running or has just run, for [`wait_for_quiet`].
    pub fn note_shot(&self) {
        self.unset("shotlast");
        self.set("shotlast");
    }

    pub fn shot_within(&self, window: Duration) -> bool {
        self.within("shotlast", window)
    }

    /// May the default route leave a helper start behind? A unix host only (native Windows
    /// cannot run the helper), and only where the outcome can be recorded.
    pub fn wants_start(&self) -> bool {
        cfg!(unix)
            && matches!(
                crate::resident::Resident::for_oneshot(),
                crate::resident::Resident::OneShot { start_bg: true }
            )
            && !self.live()
            && !self.backed_off()
            && self.state.writable()
    }
}

/// What the default route's attempt came to.
pub enum Warm {
    /// No record: nothing was sent.
    NoRecord,
    Png(Vec<u8>, u32, u32),
    /// Today's route takes the shot; why the helper did not.
    Failed(String),
}

fn not_used(why: impl std::fmt::Display) -> Warm {
    Warm::Failed(format!("helper capture not used ({why})"))
}

/// The default route: one connection to a recorded helper, bounded so that a hung one leaves
/// the rest of `--timeout` to today's route.
pub fn warm(host: &Host, sel: &Selector, end: Instant) -> Warm {
    if matches!(
        crate::resident::Resident::for_oneshot(),
        crate::resident::Resident::Off
    ) || !host.live()
    {
        return Warm::NoRecord;
    }
    if host.within("shothung", HUNG_BACKOFF) {
        return not_used("it gave no answer on an earlier call; not asked again for a while");
    }
    let Ok(secret) = host.state.secret_existing() else {
        host.forget();
        return Warm::NoRecord;
    };
    let now = Instant::now();
    let budget = ATTEMPT.min(end.saturating_duration_since(now) / 2);
    let by = Deadline::at(now + budget);
    let server = Server::new(host.addr).with_deadline(by);
    // a `--timeout` too short for the whole attempt says nothing about the helper
    let hung = |why: String| {
        if budget == ATTEMPT {
            host.set("shothung");
        }
        not_used(format!("no answer within {} ms: {why}", budget.as_millis()))
    };
    let mut s = match UiSession::connect(&server, sel, &secret, by) {
        Ok(s) => s,
        Err(ConnectError::Fatal(e)) => return hung(e.to_string()),
        Err(ConnectError::Miss(Miss::Other(m))) if m.starts_with("handshake: ") => return hung(m),
        // says nothing about the helper: the record stays
        Err(ConnectError::Miss(m @ (Miss::Busy | Miss::Transport(_)))) => return not_used(m),
        Err(ConnectError::Miss(m)) => {
            host.forget();
            return not_used(m);
        }
    };
    if !s.runs_jar(crate::ui::JAR) {
        host.forget();
        return not_used("the running helper is from another adb2 version");
    }
    match shot::capture(&mut s, by) {
        Ok(png) => match check_png(&png) {
            Ok((w, h)) => {
                host.proven();
                Warm::Png(png, w, h)
            }
            Err(why) => not_used(why),
        },
        Err(CaptureError::Session(e)) if Instant::now() >= now + budget => hung(e.to_string()),
        // any other answer: forgotten, and the detached step proves the helper again (or backs off)
        Err(e) => {
            host.forget();
            not_used(e)
        }
    }
}

/// The detached step: connect to a live helper or start one, capture once (pushing the library
/// if asked), and only then write the record. The PNG is dropped here: never stored or logged.
/// A helper of another jar is left alone, as someone may be using its UiAutomation slot.
pub fn prove(host: &Host, sel: &Selector, end: Instant) {
    if host.live() || host.backed_off() {
        return;
    }
    let Ok(secret) = host.state.secret() else {
        return;
    };
    let by = Deadline::at(end);
    let server = Server::new(host.addr).with_deadline(by);
    let jar = crate::ui::JAR;
    let session = match UiSession::connect(&server, sel, &secret, by) {
        Ok(s) if s.runs_jar(jar) => Ok(s),
        Ok(_) => Err("shotbackoff"),
        // the server or the device went away: nothing to remember
        Err(ConnectError::Miss(Miss::Transport(_))) => return,
        Err(e) if shot::nothing_listens(&e) => {
            match shot::sdk_level(&server, sel, by) {
                // checked before the start: the start script accepts API 30, the capture does not
                Ok(Some(sdk)) if sdk < 34 => Err("shotnever"),
                Ok(Some(_)) => {
                    shot::start_and_connect(&server, sel, &secret, jar, by).map_err(|e| match e {
                        OpenError::Start(StartError::Unsupported(_)) => "shotunsupported",
                        _ => "shotbackoff",
                    })
                }
                Ok(None) => Err("shotbackoff"),
                Err(_) => return,
            }
        }
        Err(_) => Err("shotbackoff"),
    };
    let done = session.and_then(|mut s| {
        shot::capture_pushing(&mut s, &server, sel, &secret, LIBS, by).map_err(|e| match e {
            CaptureError::Helper(h) if h.code == ErrorCode::Unsupported => "shotunsupported",
            _ => "shotbackoff",
        })
    });
    match done {
        Ok(_) => host.proven(),
        Err(flag) => host.set(flag),
    }
}

/// Why `--via agent` failed.
pub enum ExplicitError {
    /// The adb server's own refusal (no such device, several devices).
    Device(Vec<u8>),
    Timeout,
    Other(String),
}

/// `--via agent screenshot`: use the helper, starting it and pushing the library as needed, and
/// never another route.
pub fn explicit(
    addr: SocketAddr,
    sel: &Selector,
    host: Option<&Host>,
    end: Instant,
) -> Result<(Vec<u8>, u32, u32), ExplicitError> {
    let by = Deadline::at(end);
    let server = Server::new(addr).with_deadline(by);
    let fail = |m: String| {
        if Instant::now() >= end {
            ExplicitError::Timeout
        } else {
            ExplicitError::Other(m)
        }
    };
    if let Err(adb2_core::transport::Error::Fail(m)) = server.serialno(sel) {
        return Err(ExplicitError::Device(m));
    }
    let state = StateDir::from_env()
        .ok_or_else(|| fail("no adb2 state directory (set ADB2_STATE_DIR)".into()))?;
    let secret = state
        .secret()
        .map_err(|e| fail(format!("the adb2 state directory: {e}")))?;
    let (mut s, _) = ui_helper::open(&server, sel, &secret, crate::ui::JAR, true, None, by)
        .map_err(|e| match e {
            OpenError::Fatal(AgentError::Timeout)
            | OpenError::Start(StartError::Agent(AgentError::Timeout)) => ExplicitError::Timeout,
            e => fail(e.to_string()),
        })?;
    let png =
        shot::capture_pushing(&mut s, &server, sel, &secret, LIBS, by).map_err(|e| match &e {
            CaptureError::Helper(h) if h.code == ErrorCode::Unsupported => {
                ExplicitError::Other(format!("the helper cannot capture here: {e}"))
            }
            _ => fail(format!("the helper's capture failed: {e}")),
        })?;
    let (w, h) = check_png(&png).map_err(fail)?;
    if let Some(host) = host {
        host.proven();
    }
    Ok((png, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    /// Read at run time, not with `include_bytes!`: a test binary left over after a file was put
    /// back with an older mtime (`cp -p`), which neither cargo nor rustc notices, then differs.
    #[test]
    fn the_embedded_jar_and_libraries_are_the_files_in_assets() {
        let asset = |name: &str| {
            std::fs::read(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("assets")
                    .join(name),
            )
            .unwrap()
        };
        let jar = crate::ui::JAR;
        let mut all = vec![("adb2-ui.jar".to_owned(), jar.bytes, jar.sha256)];
        for l in LIBS {
            all.push((format!("libadb2shot-{}.so", l.abi), l.bytes, l.sha256));
        }
        for (name, bytes, sha256) in all {
            assert_eq!(bytes, asset(&name), "{name}");
            let now: [u8; 32] = Sha256::digest(bytes).into();
            assert_eq!(sha256, now, "{name}");
        }
    }

    #[test]
    fn a_steady_loop_of_shots_delays_the_start_but_not_for_ever() {
        let ms = Duration::from_millis;
        let waits = |recent_for: usize| {
            let (mut slept, mut asked) = (0, 0);
            wait_for_quiet(
                ms(100),
                ms(1000),
                |_| slept += 1,
                |_| {
                    asked += 1;
                    asked <= recent_for
                },
            );
            slept
        };
        assert_eq!(waits(0), 1);
        assert_eq!(waits(3), 4);
        assert_eq!(waits(1000), 10);
    }
}
