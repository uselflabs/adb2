//! `uiautomator` through `shell` / `exec-out` while OUR UI helper holds the UiAutomation slot
//! (ticket #73, slice 2). Stock `uiautomator dump` is killed (exit 137) while the helper is
//! connected, so, only when a helper of this host is known to be alive:
//!
//! - the exact forms `uiautomator dump`, `uiautomator dump <abs path>` and `... /dev/tty` are served
//!   by the helper, with stock's stdout, stderr, exit status and file side effect (fixtures:
//!   `crates/adb2-core/tests/fixtures/ui/stock-dump`);
//! - any other mention of `uiautomator` releases our slot first and then runs unchanged.
//!
//! "Known to be alive" is a host-side marker (`<state dir>/ui-live`, one line per adb server:
//! `<addr> <expiry unix secs> <ttl secs>`), written by every helper-served request with the expiry
//! of the helper's ui idle TTL. It is only a hint: a hit is confirmed with a connect-only
//! handshake, a miss costs nothing, and a stale line expires by itself or is dropped at the first
//! "no helper" answer. A command that does not mention `uiautomator` never looks at the marker.

use crate::opts::{self, Split};
use crate::route::Via;
use adb2_core::agent::ui_helper::{CallError, ConnectError, Miss, UiSession};
use adb2_core::transport::{Deadline, Server};
use adb2_proto::ui::ERR_NOT_IDLE;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// Where stock's `dump` writes without a path: `Environment.getLegacyExternalStorageDirectory()`
/// + `window_dump.xml` (`DumpCommand.java`, android-17.0.0_r2); the printed path in the fixtures.
pub const DEFAULT_PATH: &str = "/sdcard/window_dump.xml";

/// The ui idle TTL the helper runs with when nobody asked for another (`UiHelper.ttlMs`).
pub const DEFAULT_TTL_SECS: u64 = 120;
/// The helper's watchdog sleeps up to 1 s past the TTL before it disconnects.
const SLACK_SECS: u64 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Form {
    /// `uiautomator dump` (the default path) or `uiautomator dump <path>`.
    File(String),
    /// `uiautomator dump /dev/tty`.
    Tty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cmd {
    Dump(Form),
    /// Mentions `uiautomator` in any other way.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Pass,
    Serve(Form),
    Release,
}

/// A character that needs no quoting for the device shell and that `exec-out` leaves unquoted
/// (`escape_arg`, `client/commandline.cpp:1819`).
fn plain(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '+' | '-')
}

/// A path whose meaning is the same to the shell, to stock's `File` and to the helper: absolute,
/// plain characters, no `..`, no directory form. Device nodes and `/proc` name the caller's own
/// streams (`/dev/stdout`), which the helper's process does not share, so they are not served.
fn servable_path(p: &str) -> bool {
    p.starts_with('/')
        && !p.ends_with('/')
        && p.chars().all(plain)
        && !p.split('/').any(|c| c == "..")
        && !["/dev/", "/proc/", "/sys/"]
            .iter()
            .any(|d| p.starts_with(d))
}

/// Whether `rest` (the arguments after `shell` / `exec-out`) is a `uiautomator` command, and if
/// so whether it is exactly one of the forms the helper reproduces. The remote command is the
/// arguments joined by single spaces (`shell`, `commandline.cpp:797`); `exec-out` joins the same way
/// but quotes every argument after the first (`:1815-1821`), so a later argument with a character
/// that would be quoted is a different command and is not the exact form.
pub fn classify(word: &str, rest: &[&str]) -> Option<Cmd> {
    if !matches!(word, "shell" | "exec-out") {
        return None;
    }
    let joined = rest.join(" ");
    // loose on purpose: a false hit only costs a release when a helper is alive
    let mentions = joined
        .split(|c: char| !(plain(c)))
        .any(|t| t == "uiautomator" || t.ends_with("/uiautomator"));
    if !mentions {
        return None;
    }
    let quoted_later = word == "exec-out" && rest.iter().skip(1).any(|a| !a.chars().all(plain));
    if quoted_later || rest.first().is_none_or(|a| a.starts_with('-')) {
        return Some(Cmd::Other);
    }
    let words: Vec<&str> = joined.split(' ').collect();
    Some(match words.as_slice() {
        ["uiautomator", "dump"] => Cmd::Dump(Form::File(DEFAULT_PATH.to_owned())),
        ["uiautomator", "dump", "/dev/tty"] => Cmd::Dump(Form::Tty),
        ["uiautomator", "dump", p] if servable_path(p) => Cmd::Dump(Form::File((*p).to_owned())),
        _ => Cmd::Other,
    })
}

/// `live` is asked only for a uiautomator command, and only when `--via stock` is not in force.
pub fn decide(cmd: Option<&Cmd>, via_stock: bool, live: impl FnOnce() -> bool) -> Action {
    let Some(cmd) = cmd else {
        return Action::Pass;
    };
    if via_stock || !live() {
        return Action::Pass;
    }
    match cmd {
        Cmd::Dump(f) => Action::Serve(f.clone()),
        Cmd::Other => Action::Release,
    }
}

/// What stock's run would have produced.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Served {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub code: u8,
}

/// Stock's output for a dump the helper made. `xml`: the dump (only the tty form prints it);
/// `None`: the helper said not idle, which stock reports as an error line and exit status 0
/// (`DumpCommand.java`: the `TimeoutException` branch returns). `shell` keeps stderr apart (shell
/// protocol v2), `exec-out` is a raw `exec:` stream with one channel for both. The message keeps
/// stock's typo. With no controlling terminal (`shell` here never has a pty) stock's write to
/// `/dev/tty` fails inside the dumper and is swallowed, so only the message is left
/// (fixture `shell-tty`); on `exec-out` the XML reaches the stream (fixture `exec-out-tty`).
pub fn compose(word: &str, form: &Form, xml: Option<&[u8]>) -> Served {
    let mut s = Served::default();
    let Some(xml) = xml else {
        let line = b"ERROR: could not get idle state.\n";
        if word == "exec-out" {
            s.stdout.extend_from_slice(line);
        } else {
            s.stderr.extend_from_slice(line);
        }
        return s;
    };
    let shown = match form {
        Form::File(p) => p.as_str(),
        Form::Tty => {
            if word == "exec-out" {
                s.stdout.extend_from_slice(xml);
            }
            "/dev/tty"
        }
    };
    s.stdout
        .extend_from_slice(format!("UI hierchary dumped to: {shown}\n").as_bytes());
    s
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Stock's own wait (`waitForIdle(1000, 10000)`), and so the helper's idle for these forms.
const IDLE_MS: u32 = 1000;
/// Without `--timeout` a run still ends: a dump waits at most 10 s for idle.
const NO_BUDGET: Duration = Duration::from_secs(40);

/// `Some(code)` when the helper served the command (`serve_ok`; JSON mode asks for releases only,
/// its envelope is stock's). `None`: run the command as before, with our slot released first when
/// that was needed. Never starts a helper, and never touches the device unless the marker says a
/// helper of this host may be alive and the command is a `uiautomator` one.
pub fn try_run(split: &Split, serve_ok: bool, started: Instant) -> Option<ExitCode> {
    if split.via == Via::Stock || split.server_mode {
        return None;
    }
    let word = split.args.get(split.command?)?.to_str()?;
    if !matches!(word, "shell" | "exec-out") {
        return None;
    }
    let args: Vec<&str> = split
        .args
        .iter()
        .map(|a| a.to_str())
        .collect::<Option<_>>()?;
    let g = opts::parse_globals(&args, &|k| std::env::var_os(k)).ok()?;
    let addr = g.server.ok()?;
    let addr_s = addr.to_string();
    let cmd = classify(word, g.rest);
    let state = std::cell::OnceCell::new();
    let state = || state.get_or_init(crate::resident::state_dir).clone();
    let marker = || state().map(|s| marker_path(&s.secret_path()));
    let action = decide(cmd.as_ref(), false, || {
        marker().is_some_and(|m| marker_lookup(&m, &addr_s, unix_now()).is_some())
    });
    if action == Action::Pass {
        return None;
    }
    let (state, marker) = (state()?, marker()?);
    let secret = state.secret_existing().ok()?;
    let end = split.timeout_ms.map_or_else(
        || Instant::now() + NO_BUDGET,
        |ms| crate::budget::Budget::new(ms, started).end(),
    );
    let dl = Deadline::at(end);
    let mut session = match UiSession::connect(&Server::new(addr), &g.selector, &secret, dl) {
        Ok(s) => s,
        Err(ConnectError::Miss(Miss::NoSocket(_) | Miss::Gone(_))) => {
            marker_forget(&marker, &addr_s);
            return None;
        }
        Err(_) => return None,
    };
    let release = |mut s: UiSession| {
        crate::via::note("ui-release");
        let _ = s.release(dl);
        marker_forget(&marker, &addr_s);
    };
    let form = match action {
        Action::Serve(f) if serve_ok => f,
        _ => {
            release(session);
            return None;
        }
    };
    let dumped = match &form {
        Form::File(p) => session
            .dump_file(IDLE_MS, p, dl)
            .map(|r| r.map(|()| Vec::new())),
        Form::Tty => Some(session.dump(IDLE_MS, None, dl)),
    };
    let xml = match dumped {
        Some(Ok(xml)) => Some(xml),
        Some(Err(CallError::Ui(e))) if e.code == ERR_NOT_IDLE => None,
        // no root, a helper error of its own, a foreign owner, a timeout: stock decides what the
        // user sees, and it needs the slot free
        _ => {
            release(session);
            return None;
        }
    };
    marker_note(&marker, &addr_s, None, unix_now());
    let out = compose(word, &form, xml.as_deref());
    crate::via::note("ui-helper");
    // a closed or broken pipe ends stock's copy loop silently too
    let _ = std::io::stdout().write_all(&out.stdout);
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().write_all(&out.stderr);
    Some(ExitCode::from(out.code))
}

pub fn marker_path(secret_path: &Path) -> PathBuf {
    secret_path.with_file_name("ui-live")
}

struct Line {
    addr: String,
    expiry: u64,
    ttl: u64,
}

fn read_lines(path: &Path) -> Vec<Line> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|l| {
            let mut f = l.split(' ');
            let line = Line {
                addr: f.next()?.to_owned(),
                expiry: f.next()?.parse().ok()?,
                ttl: f.next()?.parse().ok()?,
            };
            f.next().is_none().then_some(line)
        })
        .collect()
}

fn write_lines(path: &Path, lines: &[Line]) {
    let text: String = lines
        .iter()
        .map(|l| format!("{} {} {}\n", l.addr, l.expiry, l.ttl))
        .collect();
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// The expiry (unix secs) of the line for `addr`, if it has not passed.
pub fn marker_lookup(path: &Path, addr: &str, now: u64) -> Option<u64> {
    read_lines(path)
        .into_iter()
        .find(|l| l.addr == addr && l.expiry >= now)
        .map(|l| l.expiry)
}

/// The helper served a ui request for `addr` at `now`: its slot is held until the ui idle TTL has
/// passed. `ttl` is what the request set; without one the helper keeps the last, so the marker
/// keeps its own (else the default). Best effort: the marker is a hint.
pub fn marker_note(path: &Path, addr: &str, ttl: Option<u64>, now: u64) {
    let mut lines = read_lines(path);
    lines.retain(|l| l.expiry >= now);
    let prev = lines
        .iter()
        .position(|l| l.addr == addr)
        .map(|i| lines.remove(i));
    let ttl = ttl
        .or(prev.as_ref().map(|l| l.ttl))
        .unwrap_or(DEFAULT_TTL_SECS);
    let expiry = now + ttl + SLACK_SECS;
    if prev
        .as_ref()
        .is_some_and(|l| l.expiry == expiry && l.ttl == ttl)
    {
        return;
    }
    lines.push(Line {
        addr: addr.to_owned(),
        expiry,
        ttl,
    });
    write_lines(path, &lines);
}

/// The helper of `addr` is gone (no socket, or released): drop its line.
pub fn marker_forget(path: &Path, addr: &str) {
    let mut lines = read_lines(path);
    let n = lines.len();
    lines.retain(|l| l.addr != addr);
    if lines.len() != n {
        write_lines(path, &lines);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dump(f: Form) -> Option<Cmd> {
        Some(Cmd::Dump(f))
    }
    fn file(p: &str) -> Form {
        Form::File(p.into())
    }

    #[test]
    fn the_exact_dump_forms_are_recognised_for_shell_and_exec_out() {
        for w in ["shell", "exec-out"] {
            assert_eq!(
                classify(w, &["uiautomator", "dump"]),
                dump(file(DEFAULT_PATH))
            );
            assert_eq!(
                classify(w, &["uiautomator", "dump", "/sdcard/x.xml"]),
                dump(file("/sdcard/x.xml"))
            );
            assert_eq!(
                classify(w, &["uiautomator", "dump", "/dev/tty"]),
                dump(Form::Tty)
            );
            // one argument holding the whole command is the same remote command
            assert_eq!(
                classify(w, &["uiautomator dump /sdcard/x.xml"]),
                dump(file("/sdcard/x.xml"))
            );
        }
    }

    #[test]
    fn anything_not_exactly_a_dump_that_mentions_uiautomator_is_other() {
        for rest in [
            vec!["uiautomator", "dump", "--compressed"],
            vec!["uiautomator", "dump", "--windows", "/sdcard/x.xml"],
            vec!["uiautomator", "dump", "/sdcard/x.xml", "--compressed"],
            vec!["uiautomator", "dump", "x.xml"],
            vec!["uiautomator", "dump", "/dev/stdout"],
            vec!["uiautomator", "dump", "/dev/null"],
            vec!["uiautomator", "dump", "/proc/self/fd/1"],
            vec!["uiautomator", "dump", "/sdcard/a b.xml"],
            vec!["uiautomator", "dump", "/sdcard/$HOME.xml"],
            vec!["uiautomator", "dump", "/sdcard/x.xml;", "id"],
            vec!["uiautomator", "dump", "-"],
            vec!["uiautomator", "events"],
            vec!["uiautomator", "runtest", "a.jar"],
            vec!["uiautomator"],
            vec!["/system/bin/uiautomator", "dump"],
            vec![
                "uiautomator",
                "dump",
                "&&",
                "cat",
                "/sdcard/window_dump.xml",
            ],
            vec!["sh", "-c", "uiautomator dump"],
            vec!["-n", "uiautomator", "dump"],
            vec!["uiautomator", "dump", "/sdcard/../data/x.xml"],
        ] {
            assert_eq!(classify("shell", &rest), Some(Cmd::Other), "{rest:?}");
        }
    }

    #[test]
    fn commands_that_do_not_name_uiautomator_are_not_ours() {
        for rest in [
            vec!["ls"],
            vec!["echo", "uiautomatorx"],
            vec!["getprop"],
            vec![],
            vec!["dumpsys", "activity"],
        ] {
            assert_eq!(classify("shell", &rest), None, "{rest:?}");
        }
        assert_eq!(classify("push", &["uiautomator"]), None);
    }

    #[test]
    fn an_exec_out_argument_that_stock_would_quote_is_not_the_exact_form() {
        // `adb exec-out uiautomator "dump /sdcard/x.xml"` sends 'dump /sdcard/x.xml' quoted
        // (client/commandline.cpp:1815-1821): a different remote command
        assert_eq!(
            classify("exec-out", &["uiautomator", "dump /sdcard/x.xml"]),
            Some(Cmd::Other)
        );
        assert_eq!(
            classify("shell", &["uiautomator", "dump /sdcard/x.xml"]),
            dump(file("/sdcard/x.xml"))
        );
    }

    #[test]
    fn route_decisions() {
        let live = || true;
        let dead = || false;
        let d = Cmd::Dump(file("/sdcard/x.xml"));
        assert_eq!(
            decide(Some(&d), false, live),
            Action::Serve(file("/sdcard/x.xml"))
        );
        assert_eq!(
            decide(Some(&Cmd::Dump(Form::Tty)), false, live),
            Action::Serve(Form::Tty)
        );
        assert_eq!(decide(Some(&Cmd::Other), false, live), Action::Release);
        // no live helper: passthrough as before, for every form
        assert_eq!(decide(Some(&d), false, dead), Action::Pass);
        assert_eq!(decide(Some(&Cmd::Other), false, dead), Action::Pass);
        // --via stock is the pure passthrough, even with a helper alive
        assert_eq!(decide(Some(&d), true, live), Action::Pass);
        assert_eq!(decide(Some(&Cmd::Other), true, live), Action::Pass);
        // not a uiautomator command: the marker is never read
        assert_eq!(
            decide(None, false, || panic!("the marker must not be read")),
            Action::Pass
        );
    }

    #[test]
    fn composed_output_matches_the_stock_fixtures() {
        let fx = |n: &str, f: &str| {
            std::fs::read(format!(
                "{}/../adb2-core/tests/fixtures/ui/stock-dump/{n}/{f}",
                env!("CARGO_MANIFEST_DIR")
            ))
            .unwrap()
        };
        let xml = fx("shell-file", "file.xml");
        for n in ["shell", "exec-out"] {
            let s = compose(n, &file("/sdcard/x.xml"), Some(&xml[..]));
            assert_eq!(s.stdout, fx(&format!("{n}-file"), "stdout"), "{n}-file");
            assert_eq!(s.stderr, fx(&format!("{n}-file"), "stderr"));
            assert_eq!(s.code, 0);
            let s = compose(n, &file(DEFAULT_PATH), Some(&xml[..]));
            assert_eq!(s.stdout, fx(&format!("{n}-nopath"), "stdout"), "{n}-nopath");
            // the tty fixtures are separate runs: exec-out's stream carries its own dump
            let tail = b"UI hierchary dumped to: /dev/tty\n";
            let tty_out = fx(&format!("{n}-tty"), "stdout");
            let tty_xml = tty_out.strip_suffix(&tail[..]).unwrap();
            let s = compose(n, &Form::Tty, Some(tty_xml));
            assert_eq!(s.stdout, tty_out, "{n}-tty");
            assert_eq!(s.stderr, fx(&format!("{n}-tty"), "stderr"));
        }
    }

    #[test]
    fn not_idle_is_stocks_error_line_and_status_zero() {
        let want = b"ERROR: could not get idle state.\n".to_vec();
        let s = compose("shell", &file("/sdcard/x.xml"), None);
        assert_eq!((s.stdout, s.stderr, s.code), (vec![], want.clone(), 0));
        // the raw exec: service has one stream for both
        let s = compose("exec-out", &Form::Tty, None);
        assert_eq!((s.stdout, s.stderr, s.code), (want, vec![], 0));
    }

    #[test]
    fn the_marker_is_a_hint_that_expires_and_is_dropped() {
        let dir = std::env::temp_dir().join(format!("adb2-uilive-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = marker_path(&dir.join("secret"));
        assert_eq!(p, dir.join("ui-live"));
        let a = "127.0.0.1:5140";
        assert_eq!(marker_lookup(&p, a, 100), None, "no file");
        marker_note(&p, a, None, 100);
        let until = 100 + DEFAULT_TTL_SECS + SLACK_SECS;
        assert_eq!(marker_lookup(&p, a, 100), Some(until));
        assert_eq!(marker_lookup(&p, a, until + 1), None);
        assert_eq!(
            marker_lookup(&p, "127.0.0.1:5037", 100),
            None,
            "another server"
        );
        // an explicit TTL is remembered by a later request that gives none
        marker_note(&p, a, Some(600), 200);
        marker_note(&p, a, None, 300);
        assert_eq!(marker_lookup(&p, a, 300), Some(300 + 600 + SLACK_SECS));
        marker_note(&p, "127.0.0.1:5141", Some(5), 300);
        marker_forget(&p, a);
        assert_eq!(marker_lookup(&p, a, 300), None);
        assert_eq!(
            marker_lookup(&p, "127.0.0.1:5141", 300),
            Some(300 + 5 + SLACK_SECS)
        );
        // garbage and torn lines are no hit, never a panic
        std::fs::write(&p, "x\n127.0.0.1:5140 abc 1\n127.0.0.1:5140\n").unwrap();
        assert_eq!(marker_lookup(&p, a, 1), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
