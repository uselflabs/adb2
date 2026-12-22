//! `adb2 ui dump` and `adb2 ui release` (issue #73): the resident UI helper
//! ([`adb2_core::agent::ui_helper`]) with the written stock recipe ([`adb2_core::uidump`]) as its
//! fallback. The jar is embedded (`assets/adb2-ui.jar`, built by `android/ui-helper/build.sh`, and
//! compared with its sources in CI) and pushed to the device on demand.
//!
//! Routes (`--via`): `auto` uses a live helper, else starts one inline (a cold start plus a dump is
//! measured against stock in the PR) and leaves it resident for its idle TTL; `agent` is the same
//! without the stock fallback; `stock` runs the recipe through stock adb. `auto` falls back to the
//! recipe, with a `fallback_reason`, when the helper cannot be used: uiautomator.jar missing, API
//! below 30, root adbd, a failed handshake, a helper at its connection limit, a helper error of
//! its own (`other`) or a state directory that cannot be had. A foreign owner of UiAutomation
//! ("already registered": never killed) is not a fallback: stock would be killed by it too, so it
//! is the typed `ui_slot_busy` on every route. The recipe cannot honour `--idle N`
//! (stock's wait is fixed at 1000 ms), so there `auto` fails instead of silently changing meaning.
//!
//! Plain `ui dump` prints the dump's bytes and nothing else, the same bytes as the stock recipe.

use crate::budget::{Budget, EXIT_TIMEOUT};
use crate::json;
use crate::opts::Split;
use crate::route::Via;
use crate::uiact::Action;
use adb2_core::agent::AgentError;
use adb2_core::agent::ui_helper::{
    self, CallError, Miss, OpenError, Origin, StartError, UiSession,
};
use adb2_core::helper;
use adb2_core::transport::{Deadline, Server};
use adb2_core::uidump::{self, RecipeError};
use adb2_core::uifind::{self, Field, Node, Query};
use adb2_proto::smart::Selector;
use adb2_proto::ui::{ERR_ALREADY_REGISTERED, ERR_NO_ROOT, ERR_NOT_IDLE, ERR_OTHER, UiError};
use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// The helper, as built from `android/ui-helper` and checked against it in CI, with the digest
/// `build.rs` made of it.
pub static JAR: &ui_helper::Jar = &ui_helper::Jar {
    bytes: include_bytes!(concat!(env!("OUT_DIR"), "/adb2-ui.jar")),
    sha256: include!(concat!(env!("OUT_DIR"), "/ui_jar_sha256.rs")),
};

#[cfg(test)]
mod jar_digest {
    use sha2::{Digest, Sha256};

    #[test]
    fn the_digest_made_at_build_time_is_that_of_the_embedded_jar() {
        let now: [u8; 32] = Sha256::digest(super::JAR.bytes).into();
        assert_eq!(super::JAR.sha256, now);
        // a copy left behind by a build script that did not rerun
        assert_eq!(super::JAR.bytes, include_bytes!("../assets/adb2-ui.jar"));
    }
}

/// Stock's own wait (`DumpCommand`: `waitForIdle(1000, 10000)`), and so the default.
pub const DEFAULT_IDLE_MS: u32 = 1000;
/// Without `--timeout` a run still ends: a dump waits at most 10 s for idle, a start about 1 s.
const NO_BUDGET: Duration = Duration::from_secs(40);
/// Largest dump the recipe will collect.
const CAP: usize = 16 * 1024 * 1024;

/// Whether a one-shot with no helper running starts one itself before dumping. Decided by the
/// measurement in the PR (cold start plus dump against the stock recipe).
const START_INLINE: bool = true;

/// A failed run: a typed kind for the envelope, the process status of JSON mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fail {
    pub kind: String,
    pub message: String,
    pub status: u8,
}

impl Fail {
    pub(crate) fn new(kind: &'static str, message: impl Into<String>) -> Fail {
        let status = match kind {
            "usage" => 2,
            "timeout" => 30,
            "ui_not_idle" | "ui_no_root" | "ui_slot_busy" | "ui_busy" | "ui_no_match" => 20,
            "ui_ambiguous" | "ui_not_tappable" | "ui_no_focus" | "ui_input_failed" => 20,
            "ui_text_unsupported" => 2,
            _ => 14,
        };
        Fail {
            kind: kind.to_owned(),
            message: message.into(),
            status,
        }
    }

    pub(crate) fn timeout() -> Fail {
        Fail::new("timeout", "timed out")
    }

    pub fn from_ui(e: &UiError) -> Fail {
        let kind = match e.code {
            ERR_NOT_IDLE => "ui_not_idle",
            ERR_NO_ROOT => "ui_no_root",
            ERR_ALREADY_REGISTERED => "ui_slot_busy",
            _ => "ui_unavailable",
        };
        Fail::new(kind, e.message.clone())
    }

    pub fn from_recipe(e: &RecipeError) -> Fail {
        match e {
            RecipeError::NotIdle => Fail::new("ui_not_idle", e.to_string()),
            RecipeError::NoRoot => Fail::new("ui_no_root", e.to_string()),
            RecipeError::SlotBusy(_) => Fail::new("ui_slot_busy", e.to_string()),
            RecipeError::Failed(_) => Fail::new("ui_unavailable", e.to_string()),
        }
    }
}

/// A `ui find` that matched no node: the screen has no such node, a typed answer and not an error
/// of the route (status 20 like the other typed `ui_*` kinds, plain exit 1 as `grep` gives).
pub fn no_match(q: &Query) -> Fail {
    let attr = match q.field {
        Field::Text => "text",
        Field::ResourceId => "resource-id",
        Field::ContentDesc => "content-desc",
    };
    let how = if q.contains { " containing" } else { "" };
    Fail::new(
        "ui_no_match",
        format!("no node has {attr}{how} \"{}\"", q.value),
    )
}

/// One plain-mode line of a match: path, centre, bounds, class, resource-id, text, content-desc,
/// tab separated; `\`, tab and newline inside a value are escaped, so a line is always one record.
pub fn plain_line(n: &Node) -> String {
    let esc = |v: &str| {
        v.replace('\\', "\\\\")
            .replace('\t', "\\t")
            .replace('\n', "\\n")
            .replace('\r', "\\r")
    };
    let (cx, cy) = n.bounds.center();
    let path: Vec<String> = n.path.iter().map(u32::to_string).collect();
    format!(
        "{}\t{cx} {cy}\t{},{},{},{}\t{}\t{}\t{}\t{}\n",
        path.join("/"),
        n.bounds.left,
        n.bounds.top,
        n.bounds.right,
        n.bounds.bottom,
        esc(&n.class),
        esc(&n.resource_id),
        esc(&n.text),
        esc(&n.content_desc)
    )
}

/// The `matches` array of a `ui find` envelope or `ui.find` result: one formatter for both.
pub fn matches_json(m: &[Node]) -> String {
    let items: Vec<String> = m.iter().map(|n| node_json(n, true)).collect();
    format!("[{}]", items.join(","))
}

/// One node. Without `words` it has no `text` and no `content_desc`: on the field `ui type` types
/// into, either can hold what was typed there, and the envelope must not repeat that.
pub fn node_json(n: &Node, words: bool) -> String {
    let (cx, cy) = n.bounds.center();
    let path: Vec<String> = n.path.iter().map(u32::to_string).collect();
    let text = if words {
        format!("\"text\":{},", json::string(&n.text))
    } else {
        String::new()
    };
    let desc = if words {
        format!("\"content_desc\":{},", json::string(&n.content_desc))
    } else {
        String::new()
    };
    format!(
        "{{\"path\":[{}],{text}\"resource_id\":{},{desc}\"class\":{},\"package\":{},\"bounds\":[{},{},{},{}],\"center\":[{cx},{cy}],\"clickable\":{},\"enabled\":{},\"focused\":{}}}",
        path.join(","),
        json::string(&n.resource_id),
        json::string(&n.class),
        json::string(&n.package),
        n.bounds.left,
        n.bounds.top,
        n.bounds.right,
        n.bounds.bottom,
        n.clickable,
        n.enabled,
        n.focused
    )
}

/// A failed device selection (`device 'x' not found`, ...) keeps its typed kind and status (10-13)
/// on every route, as on stock's: `None` for any other transport trouble.
pub(crate) fn device_fail(msg: &str) -> Option<Fail> {
    match json::classify_fail(msg.as_bytes()) {
        json::Kind::Server => None,
        k => Some(Fail {
            kind: k.name().to_owned(),
            message: msg.to_owned(),
            status: k.exit(),
        }),
    }
}

/// A helper attempt that did not produce a dump.
#[derive(Debug)]
pub enum HelperFail {
    /// The device answered with a typed error about the screen or the slot (`not_idle`,
    /// `no_root`, `already_registered`): the stock recipe would fail the same way.
    Ui(UiError),
    /// The helper is at its connection limit: nothing was sent. `--via agent` reports it typed
    /// (`ui_busy`); `auto` runs the recipe.
    Busy(String),
    /// The helper route cannot be used now; the recipe may (the text is the `fallback_reason`).
    Unavailable(String),
    /// A typed failure no other route can improve (the device selection failed, or the dump file
    /// came back cut): none is tried.
    Device(Fail),
    Timeout,
}

fn unavailable(why: impl std::fmt::Display) -> HelperFail {
    HelperFail::Unavailable(why.to_string())
}

/// The `--ttl` range: the helper holds the system's only UiAutomation slot while it lives, so
/// neither 0 (it would exit at once) nor days are accepted.
fn parse_ttl(v: &str) -> Option<u64> {
    v.parse().ok().filter(|n| (1..=86_400).contains(n))
}

fn env_ttl_value(v: Option<&str>) -> Result<Option<u64>, String> {
    match v {
        None | Some("") => Ok(None),
        Some(v) => parse_ttl(v).map(Some).ok_or_else(|| {
            format!("ADB2_UI_TTL_SECS='{v}': takes 1..=86400 seconds (the --ttl range)")
        }),
    }
}

/// `ADB2_UI_TTL_SECS`, range-checked like `--ttl`; empty counts as unset. Only the helper routes
/// ask for it (`--via stock` has no TTL to apply). `Ok(None)`: unset.
pub fn env_ttl() -> Result<Option<u64>, String> {
    match std::env::var("ADB2_UI_TTL_SECS") {
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(_) => Err("ADB2_UI_TTL_SECS is not valid text".into()),
        Ok(v) => env_ttl_value(Some(&v)),
    }
}

/// What a helper's own error answer means for the route: `other` is the helper's trouble (no dump
/// file, a failed connect), which stock may not share, so it is `Unavailable`; the others describe
/// the screen or the slot and would fail the same way on stock.
fn call_failure(e: UiError) -> HelperFail {
    if e.code == ERR_OTHER {
        HelperFail::Unavailable(format!("the UI helper failed: {}", e.message))
    } else {
        HelperFail::Ui(e)
    }
}

/// `ui release` could not reach the helper. A full helper is not "no helper": the release did not
/// happen and the slot may still be held.
fn release_failure(e: ui_helper::ConnectError) -> Fail {
    match e {
        ui_helper::ConnectError::Fatal(_) => Fail::timeout(),
        ui_helper::ConnectError::Miss(Miss::Busy) => Fail::new(
            "ui_busy",
            "ui release did not happen: the UI helper has too many open connections (close idle serve sessions and retry)",
        ),
        ui_helper::ConnectError::Miss(Miss::Transport(m)) if device_fail(&m).is_some() => {
            device_fail(&m).expect("checked")
        }
        ui_helper::ConnectError::Miss(m) => Fail::new("ui_unavailable", m.to_string()),
    }
}

fn open_failure(e: OpenError) -> HelperFail {
    match e {
        OpenError::Fatal(AgentError::Timeout) => HelperFail::Timeout,
        OpenError::Start(StartError::Agent(AgentError::Timeout)) => HelperFail::Timeout,
        OpenError::NoHelper => unavailable("no UI helper is running"),
        OpenError::Miss(Miss::Busy) => HelperFail::Busy(Miss::Busy.to_string()),
        OpenError::Miss(Miss::Transport(m)) if device_fail(&m).is_some() => {
            HelperFail::Device(device_fail(&m).expect("checked"))
        }
        e => unavailable(e),
    }
}

/// Dump through the helper. `cache` holds a session between calls (a `serve` keeps it; a one-shot
/// passes a fresh `None`). A helper that vanished between calls (idle TTL, release by someone
/// else) is reconnected or restarted once; a dump only reads, so the retry is safe.
#[allow(clippy::too_many_arguments)]
pub fn helper_dump(
    server: &Server,
    sel: &Selector,
    noted: &Selector,
    cache: &mut Option<UiSession>,
    idle_ms: u32,
    start_ok: bool,
    ttl: Option<u64>,
    dl: Deadline,
) -> Result<(Vec<u8>, &'static str), HelperFail> {
    if std::env::var("ADB2_RESIDENT").as_deref() == Ok("off") {
        return Err(unavailable("ADB2_RESIDENT=off"));
    }
    let Some(state) = crate::resident::state_dir() else {
        return Err(unavailable("no adb2 state directory (set ADB2_STATE_DIR)"));
    };
    let secret = state
        .secret()
        .map_err(|e| unavailable(format!("no host secret: {e}")))?;
    adb2_core::phase::mark("secret_loaded");
    for _ in 0..2 {
        let (mut s, origin) = match cache.take() {
            Some(s) => (s, "warm"),
            None => {
                let (s, o) = ui_helper::open(server, sel, &secret, JAR, start_ok, ttl, dl)
                    .map_err(open_failure)?;
                (s, if o == Origin::Warm { "warm" } else { "started" })
            }
        };
        let note_live = |reported_ms: Option<u32>| {
            // the helper now holds the slot until its ui idle TTL (its own reply says how long, an
            // error answer does not: then the TTL this call asked for): passthrough `uiautomator` must know
            if let Some(m) = crate::resident::state_dir() {
                crate::uipass::marker_note(
                    &crate::uipass::marker_dir(&m.secret_path()),
                    &server.addr().to_string(),
                    &crate::uipass::selector_key(noted),
                    reported_ms.map(|ms| u64::from(ms).div_ceil(1000)).or(ttl),
                    crate::uipass::unix_now(),
                );
            }
        };
        match s.dump(idle_ms, ttl.and_then(|t| u32::try_from(t).ok()), dl) {
            Ok(xml) => {
                note_live(s.slot_ttl_ms());
                *cache = Some(s);
                return Ok((xml, origin));
            }
            Err(CallError::Ui(e)) => {
                // a helper that could not dump has released UiAutomation (`other`) or never had it
                if e.code == ERR_NOT_IDLE || e.code == ERR_NO_ROOT {
                    note_live(s.slot_ttl_ms());
                }
                *cache = Some(s);
                return Err(call_failure(e));
            }
            Err(CallError::Cut) => {
                // final: the helper holds the slot (stock would be killed) and stock would read the
                // same storage; the session is fine, so a serve keeps it
                note_live(s.slot_ttl_ms());
                *cache = Some(s);
                return Err(HelperFail::Device(Fail::new(
                    "ui_unavailable",
                    "the dump is a cut file (no closing </hierarchy>)",
                )));
            }
            Err(CallError::Agent(AgentError::Timeout)) => return Err(HelperFail::Timeout),
            // the helper answered, but not with a document (the dumper swallowed an IOException):
            // asking again gets the same answer
            Err(CallError::Agent(AgentError::Protocol(m))) => return Err(unavailable(m)),
            // the helper went away mid-request (TTL, release): reopen once
            Err(CallError::Agent(_)) => continue,
        }
    }
    Err(unavailable("the helper connection failed twice"))
}

/// `ui release`: release this host's helper. `true`: it was running and is gone; `false`: none was
/// found running at first contact (the slot may still be held by another owner).
fn helper_release_inner(
    server: &Server,
    sel: &Selector,
    cache: &mut Option<UiSession>,
    dl: Deadline,
) -> Result<bool, Fail> {
    let Some(state) = crate::resident::state_dir() else {
        return Err(Fail::new(
            "ui_unavailable",
            "no adb2 state directory (set ADB2_STATE_DIR)",
        ));
    };
    // an existing session is tried first; if it fails, the fresh-connect path below decides (and
    // may still end in an error with the helper alive: busy, timeout, or it never released)
    if let Some(mut s) = cache.take()
        && s.release(dl).is_ok()
    {
        return Ok(true);
    }
    // no secret yet means no helper of ours can exist
    let Ok(secret) = state.secret_existing() else {
        return Ok(false);
    };
    ui_helper::release(server, sel, &secret, dl).map_err(release_failure)
}

pub fn helper_release(
    server: &Server,
    sel: &Selector,
    cache: &mut Option<UiSession>,
    dl: Deadline,
) -> Result<bool, Fail> {
    let r = helper_release_inner(server, sel, cache, dl);
    // gone (or never there): this selector spelling's marker entry is removed, and only that one;
    // an entry another spelling of the same device wrote stays until it expires. A failed release
    // leaves the marker: the helper may still hold the slot.
    if r.is_ok()
        && let Some(m) = crate::resident::state_dir()
    {
        crate::uipass::marker_forget(
            &crate::uipass::marker_dir(&m.secret_path()),
            &server.addr().to_string(),
            &crate::uipass::selector_key(sel),
        );
    }
    r
}

/// A `ui.dump` request of a `serve` session.
#[derive(Debug)]
pub struct DumpReq {
    pub idle_ms: u32,
    pub via: Via,
    pub ttl: Option<u64>,
}

impl DumpReq {
    pub fn from_params(p: &serde_json::Value) -> Result<DumpReq, String> {
        let idle_ms = match p.get("idle_ms") {
            None => DEFAULT_IDLE_MS,
            Some(v) => v
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("params.idle_ms must be a non-negative integer (milliseconds)")?,
        };
        let via = match p.get("via").map(|v| v.as_str()) {
            None => Via::Auto,
            Some(Some(v @ ("auto" | "agent" | "stock"))) => Via::parse(v)?,
            Some(_) => return Err("params.via must be \"auto\", \"agent\" or \"stock\"".into()),
        };
        let ttl = match p.get("ttl_secs") {
            None if via == Via::Stock => None,
            None => env_ttl()?,
            Some(v) => Some(
                v.as_u64()
                    .filter(|n| (1..=86_400).contains(n))
                    .ok_or("params.ttl_secs must be 1..=86400")?,
            ),
        };
        if via == Via::Stock && idle_ms != DEFAULT_IDLE_MS {
            return Err(format!(
                "via stock cannot honour idle_ms {idle_ms}: stock's uiautomator waits {DEFAULT_IDLE_MS} ms"
            ));
        }
        Ok(DumpReq { idle_ms, via, ttl })
    }
}

/// A `ui.find` request of a `serve` session: a dump request plus what to look for.
#[derive(Debug)]
pub struct FindReq {
    pub dump: DumpReq,
    pub query: Query,
}

impl FindReq {
    pub fn from_params(p: &serde_json::Value) -> Result<FindReq, String> {
        let mut by = None;
        for (key, field) in [
            ("text", Field::Text),
            ("id", Field::ResourceId),
            ("desc", Field::ContentDesc),
        ] {
            let Some(v) = p.get(key) else { continue };
            let v = v
                .as_str()
                .ok_or_else(|| format!("params.{key} must be a string"))?;
            if v.is_empty() {
                return Err(format!(
                    "params.{key} is empty (it would match every node without one)"
                ));
            }
            if by.replace((field, v.to_owned())).is_some() {
                return Err("ui.find takes exactly one of params.text, id, desc".into());
            }
        }
        let (field, value) =
            by.ok_or("ui.find needs one of params.text, params.id, params.desc")?;
        let contains = match p.get("contains") {
            None => false,
            Some(v) => v.as_bool().ok_or("params.contains must be a boolean")?,
        };
        Ok(FindReq {
            dump: DumpReq::from_params(p)?,
            query: Query {
                field,
                value,
                contains,
            },
        })
    }
}

pub struct DumpReply {
    pub xml: Vec<u8>,
    pub via: &'static str,
    pub helper: Option<&'static str>,
    pub fallback_reason: Option<String>,
}

/// Why a `serve` UI request failed: a typed UI error, or a device error like any other op's.
pub enum OpFail {
    Typed(Fail),
    Dev(crate::rpc::OpErr),
}

enum Sub {
    Dump {
        idle_ms: u32,
        ttl: Option<u64>,
    },
    Find {
        query: Query,
        idle_ms: u32,
        ttl: Option<u64>,
    },
    Release,
    Act {
        action: Action,
        idle_ms: u32,
        ttl: Option<u64>,
    },
}

pub(crate) struct Args {
    sub: Sub,
    pub(crate) via: Via,
    pub(crate) json: bool,
}

/// The subcommand of a `ui` command line, when it is one that acts (`tap`, `type`): those two
/// refuse with `may_have_run`, and nothing about `ui type`'s own words is ever echoed. The first
/// word that names a subcommand decides, past option values and whatever else a slip put in front
/// of it.
fn act_word<'a>(rest: impl IntoIterator<Item = &'a str>) -> Option<&'static str> {
    let mut it = rest.into_iter();
    while let Some(a) = it.next() {
        match a {
            "-s" | "-t" | "--via" | "--idle" | "--ttl" | "--text" | "--id" | "--desc" => {
                it.next();
            }
            "tap" => return Some("tap"),
            "type" => return Some("type"),
            "dump" | "find" | "release" => return None,
            _ => {}
        }
    }
    None
}

/// The refusal of a `ui tap` / `ui type` command line: `None` for any other command. The text may
/// be a password and a forgotten option value makes it one (`--via TEXT`), so for `ui type` the
/// `, got '...'` that the option parsers put last is cut off.
pub fn act_usage(split: &Split, msg: &str) -> Option<ExitCode> {
    let i = split.command?;
    if split.args[i] != "ui" {
        return None;
    }
    let word = act_word(split.args[i + 1..].iter().filter_map(|a| a.to_str()))?;
    let msg = match word {
        "type" => msg.split(", got ").next().unwrap_or(msg),
        _ => msg,
    };
    if split.json {
        return Some(crate::json_run::usage_act(&format!("ui {word}"), msg));
    }
    let _ = writeln!(std::io::stderr(), "adb2: {msg}");
    Some(ExitCode::from(2))
}

fn parse(split: &Split, rest: &[String]) -> Result<Args, String> {
    let usage = "usage: ui dump [--idle MS] [--ttl SECS]  |  ui find (--text T | --id ID | --desc D) [--contains] [--idle MS] [--ttl SECS]  |  ui tap (--text T | --id ID | --desc D) [--contains] [--idle MS] [--ttl SECS]  |  ui type [--idle MS] [--ttl SECS] [--] TEXT  |  ui release   (--via auto|agent|stock and --json are global options, also accepted here)";
    let mut it = rest.iter();
    let sub = it.next().map(String::as_str);
    let typing = act_word(rest.iter().map(String::as_str)) == Some("type");
    // a mistyped subcommand may be followed by a password: it is named and nothing after it is
    if !typing && !matches!(sub, Some("dump" | "find" | "tap" | "release") | None) {
        return Err(match sub {
            Some(s) if !s.starts_with('-') => format!("unknown ui subcommand '{s}'. {usage}"),
            _ => format!("ui: options go after the subcommand. {usage}"),
        });
    }
    let mut idle: Option<u32> = None;
    let mut ttl: Option<u64> = None;
    let mut via = split.via;
    let mut json = split.json;
    let mut local_via = None;
    let mut by: Option<(Field, String)> = None;
    let mut contains = false;
    if typing && sub != Some("type") {
        return Err(format!("ui type: options go after `type`. {usage}"));
    }
    let mut text: Vec<String> = Vec::new();
    // a bad option value in a message, which for `ui type` may be the password
    let quoted = |v: &str| {
        if typing {
            String::new()
        } else {
            format!("'{v}' ")
        }
    };
    let mut it = it.peekable();
    while let Some(a) = it.next() {
        // the text may be a password: nothing about `ui type`'s own words is ever echoed
        if typing && a == "--" {
            text.extend(it.by_ref().cloned());
            break;
        }
        if typing && !a.starts_with("--") {
            text.push(a.clone());
            continue;
        }
        let (name, inline) = match a.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n, Some(v.to_owned())),
            _ => (a.as_str(), None),
        };
        let mut val = |what: &str| -> Result<String, String> {
            match inline.clone().or_else(|| it.next().cloned()) {
                Some(v) => Ok(v),
                None => Err(format!("{name} needs {what}")),
            }
        };
        match name {
            "--json" => json = true,
            "--text" | "--id" | "--desc" if matches!(sub, Some("find" | "tap")) => {
                let field = match name {
                    "--text" => Field::Text,
                    "--id" => Field::ResourceId,
                    _ => Field::ContentDesc,
                };
                let v = val("a value")?;
                if v.is_empty() {
                    return Err(format!(
                        "{name}: the value is empty (it would match every node without one)"
                    ));
                }
                if by.replace((field, v)).is_some() {
                    let sub = sub.unwrap_or_default();
                    return Err(format!(
                        "ui {sub} takes exactly one of --text, --id, --desc, once"
                    ));
                }
            }
            "--contains" if matches!(sub, Some("find" | "tap")) => contains = true,
            "--idle" if matches!(sub, Some("dump" | "find" | "tap" | "type")) => {
                let v = val("a number of milliseconds")?;
                idle = Some(
                    v.parse()
                        .map_err(|_| format!("--idle: {}is not a number", quoted(&v)))?,
                );
            }
            "--ttl" if matches!(sub, Some("dump" | "find" | "tap" | "type")) => {
                let v = val("a number of seconds")?;
                v.parse::<u64>()
                    .map_err(|_| format!("--ttl: {}is not a number", quoted(&v)))?;
                ttl = Some(parse_ttl(&v).ok_or("--ttl takes 1..=86400 seconds")?);
            }
            "--via" => {
                let v = val("auto, agent or stock")?;
                local_via = Some(Via::parse(&v)?);
            }
            _ if typing => {
                return Err(format!(
                    "ui type: unknown option (put TEXT after `--`). {usage}"
                ));
            }
            _ => return Err(format!("unexpected '{a}'. {usage}")),
        }
    }
    if let Some(v) = local_via {
        if split.via != Via::Auto && split.via != v {
            return Err("--via is given twice with different values".into());
        }
        via = v;
    }
    if via == Via::Native {
        return Err(
            "--via native: 'ui' has no native path (accepts --via auto|agent|stock)".into(),
        );
    }
    let sub = match sub {
        Some("tap") => {
            let Some((field, value)) = by else {
                return Err(format!("ui tap needs --text, --id or --desc. {usage}"));
            };
            let query = Query {
                field,
                value,
                contains,
            };
            let (idle_ms, ttl) = act_wait(idle, ttl, via)?;
            Sub::Act {
                action: Action::Tap(query),
                idle_ms,
                ttl,
            }
        }
        Some("type") => {
            let Ok([text]) = <[String; 1]>::try_from(text) else {
                return Err(format!(
                    "ui type takes exactly one TEXT (quote it). {usage}"
                ));
            };
            let (idle_ms, ttl) = act_wait(idle, ttl, via)?;
            Sub::Act {
                action: Action::Type(text),
                idle_ms,
                ttl,
            }
        }
        Some("dump") => {
            let idle_ms = idle.unwrap_or(DEFAULT_IDLE_MS);
            if via == Via::Stock && idle_ms != DEFAULT_IDLE_MS {
                return Err(format!(
                    "--via stock cannot honour --idle {idle_ms}: stock's uiautomator waits {DEFAULT_IDLE_MS} ms (use the helper route)"
                ));
            }
            let ttl = match (ttl, via) {
                (Some(t), _) => Some(t),
                (None, Via::Stock) => None,
                (None, _) => env_ttl()?,
            };
            Sub::Dump { idle_ms, ttl }
        }
        Some("find") => {
            let Some((field, value)) = by else {
                return Err(format!("ui find needs --text, --id or --desc. {usage}"));
            };
            let idle_ms = idle.unwrap_or(DEFAULT_IDLE_MS);
            if via == Via::Stock && idle_ms != DEFAULT_IDLE_MS {
                return Err(format!(
                    "--via stock cannot honour --idle {idle_ms}: stock's uiautomator waits {DEFAULT_IDLE_MS} ms (use the helper route)"
                ));
            }
            let ttl = match (ttl, via) {
                (Some(t), _) => Some(t),
                (None, Via::Stock) => None,
                (None, _) => env_ttl()?,
            };
            Sub::Find {
                query: Query {
                    field,
                    value,
                    contains,
                },
                idle_ms,
                ttl,
            }
        }
        Some("release") => Sub::Release,
        _ => return Err(usage.into()),
    };
    Ok(Args { sub, via, json })
}

fn act_wait(idle: Option<u32>, ttl: Option<u64>, via: Via) -> Result<(u32, Option<u64>), String> {
    let idle_ms = idle.unwrap_or(DEFAULT_IDLE_MS);
    if via == Via::Stock && idle_ms != DEFAULT_IDLE_MS {
        return Err(format!(
            "the stock recipe cannot honour --idle {idle_ms}: stock's uiautomator waits {DEFAULT_IDLE_MS} ms (use --via agent)"
        ));
    }
    let ttl = match (ttl, via) {
        (Some(t), _) => Some(t),
        (None, Via::Stock) => None,
        (None, _) => env_ttl()?,
    };
    Ok((idle_ms, ttl))
}

/// `Some(code)` when the command is `ui ...`. Under the name `adb` it never is.
pub fn try_run(
    split: &Split,
    argv0: Option<&std::ffi::OsStr>,
    started: Instant,
) -> Option<ExitCode> {
    if crate::opts::invoked_as_adb(argv0) || split.word()? != "ui" {
        return None;
    }
    let fail_usage = |m: &str| act_usage(split, m).or_else(|| Some(usage(split, m)));
    if split.server_mode {
        return fail_usage("'ui' does not take the global 'server' / 'fork-server' word");
    }
    let (addr, sel, positional) = match crate::serve::parse_for(split, "ui") {
        Ok(x) => x,
        Err(crate::serve::Usage(m)) => return fail_usage(&m),
    };
    let args = match parse(split, &positional) {
        Ok(a) => a,
        Err(m) => {
            let op = match positional.first().map(String::as_str) {
                Some(w @ ("dump" | "find" | "release" | "tap" | "type")) => format!("ui {w}"),
                _ => "ui".to_owned(),
            };
            return act_usage(split, &m).or_else(|| Some(usage_op(split, &op, &m)));
        }
    };
    let budget = split.timeout_ms.map(|ms| Budget::new(ms, started));
    let end = budget.map_or_else(|| Instant::now() + NO_BUDGET, |b| b.end());
    let run = Run {
        split,
        args: &args,
        server: Server::new(addr),
        named: sel.clone(),
        sel,
        end,
        dl: Deadline::at(end),
        started,
    };
    Some(run.go())
}

fn usage(split: &Split, msg: &str) -> ExitCode {
    usage_op(split, "ui", msg)
}

fn usage_op(split: &Split, op: &str, msg: &str) -> ExitCode {
    if split.json {
        return crate::json_run::usage_op(split, op, msg);
    }
    let _ = writeln!(std::io::stderr(), "adb2: {msg}");
    ExitCode::from(2)
}

pub(crate) struct Run<'a> {
    pub(crate) split: &'a Split,
    pub(crate) args: &'a Args,
    pub(crate) server: Server,
    pub(crate) sel: Selector,
    /// The selector as the command gave it: what the envelope and the helper note go by when
    /// `sel` is a resolved transport id.
    named: Selector,
    pub(crate) end: Instant,
    pub(crate) dl: Deadline,
    started: Instant,
}

/// What a successful dump says about how it was made.
pub(crate) struct Dumped {
    pub(crate) xml: Vec<u8>,
    pub(crate) via: &'static str,
    /// `warm` (a helper was running) or `started` (this call started it); agent route only.
    pub(crate) helper: Option<&'static str>,
    pub(crate) reason: Option<String>,
}

impl Run<'_> {
    /// This run held to transport id `id`, when there is one.
    pub(crate) fn at(&self, id: Option<u64>) -> Run<'_> {
        Run {
            split: self.split,
            args: self.args,
            server: self.server.clone(),
            sel: id.map_or_else(|| self.sel.clone(), Selector::TransportId),
            named: self.named.clone(),
            end: self.end,
            dl: self.dl,
            started: self.started,
        }
    }

    fn go(&self) -> ExitCode {
        match self.args.sub {
            Sub::Release => self.release(),
            Sub::Act {
                ref action,
                idle_ms,
                ttl,
            } => self.act(action, idle_ms, ttl),
            Sub::Dump { idle_ms, ttl } => match self.dump(idle_ms, ttl) {
                Ok(d) => self.print_dump(&d, idle_ms),
                Err((f, via, reason)) => self.print_fail("ui dump", &f, via, reason.as_deref()),
            },
            Sub::Find {
                ref query,
                idle_ms,
                ttl,
            } => match self.dump(idle_ms, ttl) {
                Ok(d) => self.print_find(&d, query, idle_ms),
                Err((f, via, reason)) => self.print_fail("ui find", &f, via, reason.as_deref()),
            },
        }
    }

    pub(crate) fn dump(
        &self,
        idle_ms: u32,
        ttl: Option<u64>,
    ) -> Result<Dumped, (Fail, Option<&'static str>, Option<String>)> {
        match self.args.via {
            Via::Stock => self
                .stock()
                .map(|xml| Dumped {
                    xml,
                    via: "stock-adb",
                    helper: None,
                    reason: Some("--via stock".into()),
                })
                .map_err(|f| (f, Some("stock-adb"), Some("--via stock".into()))),
            via => {
                let mut cache = None;
                let r = helper_dump(
                    &self.server,
                    &self.sel,
                    &self.named,
                    &mut cache,
                    idle_ms,
                    START_INLINE,
                    ttl,
                    self.dl,
                );
                // the connection is dropped here: the helper stays up for its TTL
                let r = match r {
                    Err(HelperFail::Busy(w)) if via == Via::Agent => {
                        return Err((
                            Fail::new("ui_busy", format!("--via agent: {w}")),
                            Some("agent"),
                            None,
                        ));
                    }
                    Err(HelperFail::Busy(w)) => Err(HelperFail::Unavailable(w)),
                    r => r,
                };
                match r {
                    Ok((xml, origin)) => Ok(Dumped {
                        xml,
                        via: "agent",
                        helper: Some(origin),
                        reason: None,
                    }),
                    Err(HelperFail::Ui(e)) => Err((Fail::from_ui(&e), Some("agent"), None)),
                    Err(HelperFail::Timeout) => Err((Fail::timeout(), Some("agent"), None)),
                    Err(HelperFail::Device(f)) => Err((f, Some("agent"), None)),
                    Err(HelperFail::Busy(_)) => unreachable!("mapped above"),
                    Err(HelperFail::Unavailable(why)) if via == Via::Agent => Err((
                        Fail::new("ui_unavailable", format!("--via agent: {why}")),
                        Some("agent"),
                        None,
                    )),
                    Err(HelperFail::Unavailable(why)) if idle_ms != DEFAULT_IDLE_MS => Err((
                        Fail::new(
                            "ui_unavailable",
                            format!(
                                "the helper cannot be used ({why}) and the stock recipe cannot honour --idle {idle_ms}"
                            ),
                        ),
                        None,
                        None,
                    )),
                    Err(HelperFail::Unavailable(why)) => {
                        let reason = format!("{why}; ran the stock recipe");
                        self.stock()
                            .map(|xml| Dumped {
                                xml,
                                via: "stock-adb",
                                helper: None,
                                reason: Some(reason.clone()),
                            })
                            .map_err(|f| (f, Some("stock-adb"), Some(reason)))
                    }
                }
            }
        }
    }

    /// `adb <globals> shell -n SCRIPT` for the device this command resolved. A device option may
    /// stand after `ui`, where stock's own global parser would not see it, so it is put in front.
    pub(crate) fn stock_shell(&self, script: &str) -> Vec<OsString> {
        let mut args = self.split.args[..self.split.command.unwrap_or(0)].to_vec();
        let leading: Vec<_> = args.iter().map(|a| a.to_string_lossy()).collect();
        let leading: Vec<&str> = leading.iter().map(|a| &**a).collect();
        // a resolved id is added even after `-d` / `-e`: stock selects by id first
        // (`adb_client.cpp:83-87`, android-17.0.0_r2)
        if self.sel != self.named || !crate::serve::names_a_device(&leading) {
            args.extend(
                crate::serve::selector_tokens(&self.sel)
                    .into_iter()
                    .map(OsString::from),
            );
        }
        args.extend(["shell".into(), "-n".into(), script.into()]);
        args
    }

    /// The recipe through stock adb: one `adb shell -n` call, both commands in it.
    fn stock(&self) -> Result<Vec<u8>, Fail> {
        let sentinel = crate::helpers::sentinel();
        let script = uidump::recipe_script(&sentinel);
        let args = self.stock_shell(&script);
        #[cfg(any(unix, windows))]
        {
            let c = crate::passthrough::run_captured(&args, CAP, Some(self.end))
                .map_err(|e| Fail::new("stock_adb", e.message))?;
            if c.timed_out {
                return Err(Fail::timeout());
            }
            if c.over_cap {
                return Err(Fail::new(
                    "output_limit",
                    "the dump is larger than the output cap",
                ));
            }
            if let Some(n) = c.died_of.or(c.signal) {
                return Err(Fail::new(
                    "stock_adb",
                    format!("stock adb was stopped by signal {n}"),
                ));
            }
            match helper::parse_sections(&sentinel, &c.stdout, &uidump::SECTION_NAMES) {
                Ok(sections) => uidump::parse_recipe(&sections).map_err(|e| Fail::from_recipe(&e)),
                Err(m) => {
                    let err = String::from_utf8_lossy(&c.stderr).trim().to_owned();
                    // a stock failure of the device selection keeps its typed kind, and says it
                    // in stock's own words (as the helper route does), not as a cut recipe
                    let (kind, status, msg) = match json::classify_stock_stderr(err.as_bytes()) {
                        Some((k, text)) => (k.name(), k.exit(), text),
                        None => ("stock_adb", 14, format!("{m}: {err}")),
                    };
                    let mut f = Fail::new("stock_adb", msg);
                    f.kind = kind.to_owned();
                    f.status = status;
                    Err(f)
                }
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = args;
            Err(Fail::new(
                "stock_adb",
                "passthrough is not supported on this platform",
            ))
        }
    }

    fn release(&self) -> ExitCode {
        let mut cache = None;
        let r = helper_release(&self.server, &self.sel, &mut cache, self.dl);
        match r {
            Ok(released) => {
                if self.args.json {
                    let mut s = self.head("ui release", true, Some("agent"), None);
                    s.push_str(&format!(",\"released\":{released}"));
                    return self.tail(s, 0);
                }
                ExitCode::SUCCESS
            }
            Err(f) => self.print_fail("ui release", &f, Some("agent"), None),
        }
    }

    pub(crate) fn head(
        &self,
        op: &str,
        ok: bool,
        via: Option<&str>,
        reason: Option<&str>,
    ) -> String {
        let mut s = format!("{{\"schema\":1,\"op\":{},\"ok\":{ok}", json::string(op));
        if let Some(v) = via {
            s.push_str(&format!(",\"via\":{}", json::string(v)));
        }
        if let Some(r) = reason {
            s.push_str(&format!(",\"fallback_reason\":{}", json::string(r)));
        }
        // from the selector both phases use, so the envelope cannot name another device
        if let Selector::Serial(serial) = &self.sel {
            s.push_str(&format!(",\"serial\":{}", json::string(serial)));
        }
        s
    }

    pub(crate) fn tail(&self, mut s: String, status: u8) -> ExitCode {
        s.push_str(&format!(
            ",\"status\":{status},\"duration_ms\":{}}}\n",
            self.started.elapsed().as_millis()
        ));
        let _ = std::io::stdout().write_all(s.as_bytes());
        ExitCode::from(status)
    }

    fn print_dump(&self, d: &Dumped, idle_ms: u32) -> ExitCode {
        crate::via::note(d.via);
        if !self.args.json {
            let mut out = std::io::stdout().lock();
            let _ = out.write_all(&d.xml);
            let _ = out.flush();
            adb2_core::phase::mark("output_done");
            return ExitCode::SUCCESS;
        }
        let mut s = self.head("ui dump", true, Some(d.via), d.reason.as_deref());
        if let Some(h) = d.helper {
            s.push_str(&format!(",\"helper\":{}", json::string(h)));
        }
        s.push_str(&format!(",\"idle_ms\":{idle_ms},\"bytes\":{}", d.xml.len()));
        match std::str::from_utf8(&d.xml) {
            Ok(t) => s.push_str(&format!(",\"xml\":{}", json::string(t))),
            Err(_) => s.push_str(&format!(
                ",\"xml_b64\":{}",
                json::string(&json::b64(&d.xml))
            )),
        }
        self.tail(s, 0)
    }

    fn print_find(&self, d: &Dumped, q: &Query, idle_ms: u32) -> ExitCode {
        let found = match uifind::find(&d.xml, q) {
            Ok(m) if m.is_empty() => Err(no_match(q)),
            Ok(m) => Ok(m),
            Err(e) => Err(Fail::new("ui_unavailable", e.to_string())),
        };
        if !self.args.json {
            return match found {
                Ok(m) => {
                    crate::via::note(d.via);
                    let mut out = std::io::stdout().lock();
                    for n in &m {
                        let _ = out.write_all(plain_line(n).as_bytes());
                    }
                    let _ = out.flush();
                    ExitCode::SUCCESS
                }
                Err(f) => self.print_fail("ui find", &f, Some(d.via), d.reason.as_deref()),
            };
        }
        crate::via::note(d.via);
        let (ok, matches, status) = match &found {
            Ok(m) => (true, m.as_slice(), 0),
            Err(f) if f.kind == "ui_no_match" => (false, &[][..], f.status),
            Err(f) => return self.print_fail("ui find", f, Some(d.via), d.reason.as_deref()),
        };
        let mut s = self.head("ui find", ok, Some(d.via), d.reason.as_deref());
        if let Some(h) = d.helper {
            s.push_str(&format!(",\"helper\":{}", json::string(h)));
        }
        s.push_str(&format!(
            ",\"idle_ms\":{idle_ms},\"query\":{{\"by\":{},\"value\":{},\"contains\":{}}},\"count\":{},\"matches\":{}",
            json::string(q.field.name()),
            json::string(&q.value),
            q.contains,
            matches.len(),
            matches_json(matches)
        ));
        if let Err(f) = &found {
            s.push_str(&format!(
                ",\"error\":{{\"kind\":{},\"message\":{}}}",
                json::string(&f.kind),
                json::string(&f.message)
            ));
        }
        self.tail(s, status)
    }

    pub(crate) fn print_fail(
        &self,
        op: &str,
        f: &Fail,
        via: Option<&str>,
        reason: Option<&str>,
    ) -> ExitCode {
        if let Some(v) = via {
            crate::via::note(v);
        }
        if self.args.json {
            let mut s = self.head(op, false, via, reason);
            s.push_str(&format!(
                ",\"error\":{{\"kind\":{},\"message\":{}}}",
                json::string(&f.kind),
                json::string(&f.message)
            ));
            return self.tail(s, f.status);
        }
        let _ = writeln!(std::io::stderr(), "adb2: {op}: {}", f.message);
        match f.kind.as_str() {
            "timeout" => ExitCode::from(EXIT_TIMEOUT),
            "usage" | "ui_text_unsupported" => ExitCode::from(2),
            _ => ExitCode::from(1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ui(code: &str) -> Fail {
        Fail::from_ui(&adb2_proto::ui::parse_error(
            format!("{code}\nm").as_bytes(),
        ))
    }

    #[test]
    fn the_same_device_state_has_one_typed_error_on_both_routes() {
        // helper route (frame codes) against stock route (recipe errors)
        assert_eq!(
            ui("no_root").kind,
            Fail::from_recipe(&RecipeError::NoRoot).kind
        );
        assert_eq!(
            ui("not_idle").kind,
            Fail::from_recipe(&RecipeError::NotIdle).kind
        );
        // a foreign owner: the helper's own `already_registered`, stock's killed uiautomator
        let held = Fail::from_recipe(&RecipeError::SlotBusy(137));
        assert_eq!(
            (
                ui("already_registered").kind,
                ui("already_registered").status
            ),
            (held.kind, held.status)
        );
    }

    #[test]
    fn only_device_selection_failures_keep_their_status() {
        assert_eq!(
            device_fail("device 'x' not found").map(|f| f.status),
            Some(10)
        );
        assert_eq!(
            device_fail("more than one device/emulator").map(|f| f.status),
            Some(11)
        );
        assert!(device_fail("protocol fault (couldn't read status)").is_none());
    }

    #[test]
    fn a_helper_error_that_stock_would_not_share_is_not_typed() {
        // `other` is the helper's own trouble (no dump file, a failed connect): auto may run stock
        for code in ["other", "weird_code"] {
            let e = adb2_proto::ui::parse_error(format!("{code}\nboom").as_bytes());
            assert!(matches!(call_failure(e), HelperFail::Unavailable(m) if m.contains("boom")));
        }
        for code in ["not_idle", "no_root", "already_registered"] {
            let e = adb2_proto::ui::parse_error(format!("{code}\nx").as_bytes());
            assert!(matches!(call_failure(e), HelperFail::Ui(_)), "{code}");
        }
    }

    #[test]
    fn a_full_helper_is_busy_and_a_release_to_it_did_not_happen() {
        let b = open_failure(OpenError::Miss(Miss::Busy));
        assert!(matches!(b, HelperFail::Busy(_)));
        let f = release_failure(ui_helper::ConnectError::Miss(Miss::Busy));
        assert_eq!((f.kind.as_str(), f.status), ("ui_busy", 20));
        assert!(f.message.contains("did not happen"), "{}", f.message);
    }

    #[test]
    fn the_ttl_variable_text_rules() {
        assert_eq!(env_ttl_value(None), Ok(None));
        assert_eq!(env_ttl_value(Some("")), Ok(None));
        assert_eq!(env_ttl_value(Some("30")), Ok(Some(30)));
        for bad in ["0", " 5", "86401", "x"] {
            assert!(env_ttl_value(Some(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn ttl_range_is_the_flags() {
        assert_eq!(parse_ttl("1"), Some(1));
        assert_eq!(parse_ttl("86400"), Some(86_400));
        for bad in ["0", "86401", "-1", "x", ""] {
            assert_eq!(parse_ttl(bad), None, "{bad}");
        }
    }
}
