//! The wait frame (#35): what to ask the device, and the one verdict function both routes share.
//! A wait is a list of read-only probe sections ([`crate::helper`]) plus [`Kind::evaluate`], a pure
//! function from the sections of one round to an [`Obs`]. The stock route runs one `adb shell -n`
//! per section per round and sleeps on the host; the native route runs the same section text in a
//! device-side loop ([`loop_script`]) inside one shell-v2 stream, and a [`Watcher`] cuts the stream
//! into rounds and calls the same `evaluate`. No I/O here, so every piece is fixture-tested.

use crate::helper::{self, Section, quote};
use std::io::Write;

/// A field of an [`Obs`], as the envelope prints it.
#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Bool(bool),
    Str(String),
    Int(i64),
    /// Printed with a decimal point (`38.0`), so a temperature never reads as an integer field.
    Float(f64),
    Ints(Vec<i64>),
    Null,
}

/// What one round of probes showed.
#[derive(Debug, Clone, PartialEq)]
pub struct Obs {
    /// The condition holds: the wait ends.
    pub done: bool,
    pub fields: Vec<(&'static str, Val)>,
}

/// What `wait log` looks for. Both strings are validated by [`valid_log_args`] first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogSpec {
    pub regex: String,
    pub tag: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Boot,
    /// Booted, the package manager answers (`pm path android`), and (when set) `/data` has `min_free_mb` available and (with `unlocked`) the
    /// keyguard is not showing. Reports the keyguard either way; never dismisses it.
    Ready {
        min_free_mb: Option<u64>,
        unlocked: bool,
    },
    /// No process of `pkg` (`pkg` or `pkg:service`) is running.
    Gone {
        pkg: String,
    },
    /// The resumed activity is `wanted` (`pkg/pkg.X`, `pkg/.X`) or, for a bare `pkg`, any activity of it.
    Activity {
        wanted: String,
    },
    /// Battery temperature is at or below `max_temp` degrees C.
    Cool {
        max_temp: f64,
    },
    /// `since` is the device clock (`date +%s.%N`) at the start of the wait: older lines never
    /// match.
    Log {
        spec: LogSpec,
        since: String,
    },
}

/// `wait cool` threshold without `--max-temp`, degrees C. [E] chosen on #35, not measured: a
/// phone idling on USB power can read above it (A04 [M]: 36.3 C in the first probe (`dumpsys battery`), 35.6 C in the PR-2 probe, where `cmd battery get temp` and `dumpsys battery` both read 356).
pub const DEFAULT_MAX_TEMP_C: f64 = 35.0;

/// The device clock with a fraction, the form `logcat -T` reads as a time. A bare integer would be
/// a line count to logcat (`logcat --help`: `-T N` is the last N lines), so a fraction is required.
pub const LOG_T0_CMD: &str = "date +%s.%N";

impl Kind {
    /// The `op` of the envelope.
    pub fn name(&self) -> &'static str {
        match self {
            Kind::Boot => "wait boot",
            Kind::Log { .. } => "wait log",
            Kind::Ready { .. } => "ready",
            Kind::Gone { .. } => "wait gone",
            Kind::Activity { .. } => "wait activity",
            Kind::Cool { .. } => "wait cool",
        }
    }

    /// The wait starts before the device is up (just after a reboot), so a device that is not
    /// there yet is "not yet", not a failure.
    pub fn waits_for_device(&self) -> bool {
        matches!(self, Kind::Boot | Kind::Ready { .. })
    }

    /// The reason a timeout is not just a timeout, read off the last complete round: `ready` with a
    /// `--min-free-mb` that is the only condition the device still misses (JSON status 20).
    pub fn timeout_reason(&self, last: &Obs) -> Option<&'static str> {
        let Kind::Ready {
            min_free_mb: Some(min),
            unlocked,
        } = self
        else {
            return None;
        };
        let is = |name: &str, want: bool| {
            last.fields
                .iter()
                .any(|(k, v)| *k == name && *v == Val::Bool(want))
        };
        // free space is named only when it is the one thing left: an agent that frees space and
        // retries must not meet a different blocker (pm down, still locked) next
        let ready_but_space = is("boot_completed", true)
            && is("package_manager", true)
            && (!unlocked || is("keyguard_locked", false));
        let below = last
            .fields
            .iter()
            .any(|(k, v)| *k == "data_free_mb" && matches!(v, Val::Int(n) if (*n as u64) < *min));
        (ready_but_space && below).then_some("data_free_below_min")
    }

    /// Pause between rounds when `--interval-ms` is not given. [E]
    pub fn default_interval_ms(&self) -> u64 {
        match self {
            Kind::Boot => 250,
            Kind::Log { .. } => 500,
            Kind::Ready { .. } => 500,
            Kind::Gone { .. } => 100,
            Kind::Activity { .. } => 250,
            Kind::Cool { .. } => 5_000,
        }
    }

    /// Time budget when neither `--timeout` nor `ADB2_TIMEOUT_MS` is given. [E]
    pub fn default_timeout_ms(&self) -> u64 {
        match self {
            Kind::Boot => 180_000,
            Kind::Log { .. } => 60_000,
            Kind::Ready { .. } => 180_000,
            Kind::Gone { .. } | Kind::Activity { .. } => 30_000,
            Kind::Cool { .. } => 900_000,
        }
    }

    /// The sections of one round, `(name, command)`. The last one ends the round in a native stream.
    pub fn probes(&self) -> Vec<(String, String)> {
        match self {
            Kind::Boot => vec![("boot".into(), "getprop sys.boot_completed".into())],
            Kind::Log { spec, since } => vec![("log".into(), log_poll_cmd(spec, since))],
            Kind::Ready { .. } => vec![
                ("boot".into(), "getprop sys.boot_completed".into()),
                // installs fail late on a device whose package manager is not up yet, though
                // `sys.boot_completed` is already 1
                ("pm".into(), "pm path android".into()),
                ("data_df".into(), "df -k /data".into()),
                (
                    "keyguard".into(),
                    "dumpsys window | grep isKeyguardShowing | head -1".into(),
                ),
            ],
            Kind::Gone { pkg } => vec![("pids".into(), format!("pidof {}", quote(pkg)))],
            Kind::Activity { .. } => vec![(
                "foreground".into(),
                "dumpsys activity activities | grep ResumedActivity | head -2".into(),
            )],
            // `cmd battery get` is a few bytes; `dumpsys battery` is the fallback where the
            // subcommand is missing. The thermal service is read for the report, never the gate.
            Kind::Cool { .. } => vec![
                (
                    "battery".into(),
                    "cmd battery get temp 2>/dev/null || dumpsys battery".into(),
                ),
                ("thermal".into(), "dumpsys thermalservice".into()),
            ],
        }
    }

    /// The sections of one round of the native loop. `wait log` reads the start time from a shell
    /// variable the script set before the loop, where the stock recipe writes the literal.
    pub fn native_probes(&self) -> Vec<(String, String)> {
        match self {
            Kind::Log { spec, .. } => vec![("log".into(), poll_cmd(spec, "\"$t\""))],
            _ => self.probes(),
        }
    }

    /// The verdict of one round. `Err` is a probe that cannot mean "not yet" (logcat itself failed).
    pub fn evaluate(&self, sections: &[Section]) -> Result<Obs, String> {
        let sec = sections
            .first()
            .ok_or_else(|| "no probe section to evaluate".to_owned())?;
        match self {
            Kind::Boot => {
                // a failed or empty `getprop` is a device that is not up yet, not an error
                let done = sec.code == 0 && sec.text().trim() == "1";
                Ok(Obs {
                    done,
                    fields: vec![("boot_completed", Val::Bool(done))],
                })
            }
            Kind::Ready {
                min_free_mb,
                unlocked,
            } => Ok(ready_obs(sections, *min_free_mb, *unlocked)),
            Kind::Gone { .. } => gone_obs(sec),
            Kind::Activity { wanted } => Ok(activity_obs(sec, wanted)),
            Kind::Cool { max_temp } => Ok(cool_obs(sections, *max_temp)),
            Kind::Log { since, .. } => {
                if sec.code != 0 {
                    let out = sec.text();
                    return Err(format!(
                        "logcat exited {}{}",
                        sec.code,
                        if out.is_empty() {
                            String::new()
                        } else {
                            format!(": {out}")
                        }
                    ));
                }
                Ok(log_obs(&sec.stdout, since))
            }
        }
    }
}

fn section<'a>(s: &'a [Section], name: &str) -> Option<&'a Section> {
    s.iter().find(|x| x.name == name && x.code == 0)
}

fn ready_obs(s: &[Section], min_free_mb: Option<u64>, unlocked: bool) -> Obs {
    let booted = section(s, "boot").is_some_and(|b| b.text().trim() == "1");
    let pm = section(s, "pm").is_some_and(|p| p.text().starts_with("package:"));
    let free_kb = section(s, "data_df").and_then(|d| crate::info::free_kb(&d.text()));
    // `isKeyguardShowing=true|false` is a line of `dumpsys window` ([M] A04 and the emulator)
    let locked = section(s, "keyguard").and_then(|k| {
        let t = k.text();
        let v = t.split("isKeyguardShowing=").nth(1)?;
        match v.split_whitespace().next()? {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        }
    });
    let enough = min_free_mb.is_none_or(|m| free_kb.is_some_and(|k| k >= m.saturating_mul(1024)));
    let open = !unlocked || locked == Some(false);
    Obs {
        done: booted && pm && enough && open,
        fields: vec![
            ("boot_completed", Val::Bool(booted)),
            ("package_manager", Val::Bool(pm)),
            (
                "data_free_mb",
                free_kb.map_or(Val::Null, |k| Val::Int((k / 1024) as i64)),
            ),
            (
                "min_free_mb",
                min_free_mb.map_or(Val::Null, |m| Val::Int(m as i64)),
            ),
            ("keyguard_locked", locked.map_or(Val::Null, Val::Bool)),
        ],
    }
}

/// `pidof` prints the pids and exits 0, or prints nothing and exits 1 (toybox, [M] A04 and the
/// emulator). Any other status is not an answer.
fn gone_obs(sec: &Section) -> Result<Obs, String> {
    let text = sec.text();
    let pids: Vec<i64> = text
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<_, _>>()
        .map_err(|_| format!("pidof printed something that is not a pid list: {text}"))?;
    let gone = match sec.code {
        1 if pids.is_empty() => true,
        0 if !pids.is_empty() => false,
        c => return Err(format!("pidof exited {c} with {} pids", pids.len())),
    };
    Ok(Obs {
        done: gone,
        fields: vec![("pids", Val::Ints(pids))],
    })
}

/// `pkg/.X` is `pkg/pkg.X`: the short form `dumpsys` prints when the class is in the package's own
/// namespace and the full form some vendors print for the same component.
pub fn normalize_component(c: &str) -> String {
    match c.split_once('/') {
        Some((pkg, cls)) if cls.starts_with('.') => format!("{pkg}/{pkg}{cls}"),
        _ => c.to_owned(),
    }
}

fn activity_obs(sec: &Section, wanted: &str) -> Obs {
    let wanted = normalize_component(wanted);
    let now = (sec.code == 0)
        .then(|| crate::info::foreground(&sec.text()))
        .flatten()
        .map(|c| normalize_component(&c));
    let done = now.as_deref().is_some_and(|c| {
        if wanted.contains('/') {
            c == wanted
        } else {
            c.split('/').next() == Some(wanted.as_str())
        }
    });
    Obs {
        done,
        fields: vec![
            ("activity", now.map_or(Val::Null, Val::Str)),
            ("wanted", Val::Str(wanted)),
        ],
    }
}

/// Battery temperature in tenths of a degree: the one integer `cmd battery get temp` prints, or
/// the `temperature:` line of `dumpsys battery`.
fn battery_tenths(text: &str) -> Option<i64> {
    let t = text.trim();
    if let Ok(n) = t.parse() {
        return Some(n);
    }
    t.lines()
        .find_map(|l| l.trim().strip_prefix("temperature:"))
        .and_then(|v| v.trim().parse().ok())
}

/// `Thermal Status: N` of `dumpsys thermalservice` (`Temperature.THROTTLING_*`).
fn thermal_status(text: &str) -> Option<i64> {
    text.lines()
        .find_map(|l| l.trim().strip_prefix("Thermal Status:"))
        .and_then(|v| v.trim().parse().ok())
}

/// The hottest skin sensor, by `mType=3` (`Temperature.TYPE_SKIN`), never by name: vendors name
/// it differently. Only the live HAL block counts: the cached block above it can be older
/// ([M] A04: cached 40.0, live 38.0), and AOSP prints the live one only while the HAL is ready
/// (`ThermalManagerService.java:999-1007`, android-17.0.0_r2), so without it the answer is null.
/// A non-finite value is no reading: `Temperature.getValue()` "could be NaN" (`Temperature.java:149`).
fn skin_c(text: &str) -> Option<f64> {
    let at = text.find("Current temperatures from HAL:")?;
    let live = &text[at..];
    let live = live.split("Current cooling devices").next().unwrap_or(live);
    live.lines()
        .filter(|l| l.contains("Temperature{") && l.contains("mType=3,"))
        .filter_map(|l| {
            l.split("mValue=")
                .nth(1)?
                .split(',')
                .next()?
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
        })
        .fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| m.max(v))))
}

fn cool_obs(s: &[Section], max_temp: f64) -> Obs {
    let battery = section(s, "battery").and_then(|b| battery_tenths(&b.text()));
    let thermal = section(s, "thermal").map(|t| t.text());
    // an unreadable temperature is a round that did not pass; `last` shows the null
    let battery_c = battery.map(|t| t as f64 / 10.0);
    Obs {
        done: battery_c.is_some_and(|c| c <= max_temp),
        fields: vec![
            ("battery_c", battery_c.map_or(Val::Null, Val::Float)),
            (
                "skin_c",
                thermal
                    .as_deref()
                    .and_then(skin_c)
                    .map_or(Val::Null, Val::Float),
            ),
            (
                "thermal_status",
                thermal
                    .as_deref()
                    .and_then(thermal_status)
                    .map_or(Val::Null, Val::Int),
            ),
            ("max_temp", Val::Float(max_temp)),
        ],
    }
}

/// The first log line in `out`, as fields. logcat prints `--------- beginning of <buffer>`
/// separators even with `-m`/`-e` ([M] A04), which are not log lines.
fn log_obs(out: &[u8], since: &str) -> Obs {
    let text = String::from_utf8_lossy(out);
    let since = ("since", Val::Str(since.to_owned()));
    let Some(line) = text
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .find(|l| !l.is_empty() && !l.starts_with("--------- "))
    else {
        return Obs {
            done: false,
            fields: vec![since],
        };
    };
    let (tag, message) = match threadtime(line) {
        Some((t, m)) => (Val::Str(t.to_owned()), Val::Str(m.to_owned())),
        None => (Val::Null, Val::Null),
    };
    Obs {
        done: true,
        fields: vec![
            ("line", Val::Str(line.to_owned())),
            ("tag", tag),
            ("message", message),
            since,
        ],
    }
}

/// `MM-DD HH:MM:SS.mmm PID TID L TAG: MESSAGE` (logcat's `threadtime`, the default): the tag with
/// its padding removed, and the message. `None` for any other shape.
fn threadtime(line: &str) -> Option<(&str, &str)> {
    let mut rest = line;
    for _ in 0..5 {
        rest = rest.trim_start();
        let end = rest.find(char::is_whitespace)?;
        rest = &rest[end..];
    }
    let rest = rest.trim_start();
    let at = rest.find(": ")?;
    Some((rest[..at].trim_end(), &rest[at + 2..]))
}

/// Rounds a device loop runs: enough for `timeout_ms`, plus one, so the loop always ends by
/// itself even if the host is gone (the host's own deadline normally fires first).
pub fn rounds_for(timeout_ms: u64, interval_ms: u64) -> u64 {
    timeout_ms.div_ceil(interval_ms.max(1)) + 1
}

/// `sleep` argument for a millisecond count: toybox and mksh `sleep` take a decimal.
fn secs(ms: u64) -> String {
    format!("{}.{:03}", ms / 1000, ms % 1000)
}

/// [`helper::script`] repeated `rounds` times with `interval_ms` between rounds. Every round
/// writes to stdout, so a loop whose reader is gone dies of SIGPIPE on its next round.
pub fn loop_script(sentinel: &str, cmds: &[(&str, &str)], rounds: u64, interval_ms: u64) -> String {
    format!(
        "i=0; while [ $i -lt {rounds} ]; do {}i=$((i+1)); sleep {}; done",
        helper::script(sentinel, cmds),
        secs(interval_ms)
    )
}

/// Cuts a native loop stream into rounds as the bytes arrive, evaluates each round, and refuses
/// further bytes once one is done: with `stop_on_write_error` that ends the shell session, which
/// is how the host stops waiting without waiting for the device loop to finish.
pub struct Watcher {
    sentinel: String,
    kind: Kind,
    names: Vec<String>,
    end_marker: Vec<u8>,
    buf: Vec<u8>,
    rounds: usize,
    last: Option<Obs>,
    verdict: Option<Obs>,
    error: Option<String>,
    /// Exit status of the probe whose failure is `error` (logcat's own).
    failed_exit: Option<i32>,
    /// `wait log`: the stream starts with `<sentinel> T <start time>`, not yet read.
    need_start: bool,
}

/// More than this unparsed is not a round of ours (the probes print a few lines).
const MAX_ROUND: usize = 4 * 1024 * 1024;

impl Watcher {
    pub fn new(sentinel: &str, kind: Kind) -> Self {
        let names: Vec<String> = kind.native_probes().into_iter().map(|p| p.0).collect();
        let end_marker =
            format!("{sentinel} E {} ", names.last().map_or("", String::as_str)).into_bytes();
        let need_start = matches!(kind, Kind::Log { .. });
        Watcher {
            sentinel: sentinel.to_owned(),
            kind,
            names,
            end_marker,
            buf: Vec::new(),
            rounds: 0,
            last: None,
            verdict: None,
            error: None,
            failed_exit: None,
            need_start,
        }
    }

    /// Complete rounds seen, the deciding one included.
    pub fn rounds(&self) -> usize {
        self.rounds
    }

    pub fn verdict(&self) -> Option<&Obs> {
        self.verdict.as_ref()
    }

    /// The observation of the last complete round.
    pub fn last(&self) -> Option<&Obs> {
        self.last.as_ref()
    }

    /// Why the stream could not be read as rounds, or a probe failed (logcat's own error).
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Exit status of the failed probe behind [`Watcher::error`], when it had one.
    pub fn failed_exit(&self) -> Option<i32> {
        self.failed_exit
    }

    /// Reads `<sentinel> T <time>` (the start time the device took) off the front of a `wait log`
    /// stream. `Ok(false)`: the line is not complete yet.
    fn take_start(&mut self) -> Result<bool, String> {
        let Some(nl) = self.buf.iter().position(|&b| b == b'\n') else {
            return Ok(false);
        };
        let line = String::from_utf8_lossy(&self.buf[..nl])
            .trim_end_matches('\r')
            .to_owned();
        let head = format!("{} T ", self.sentinel);
        let since = line
            .strip_prefix(head.as_str())
            .ok_or("no start line in the device output (script did not run)")?;
        let since = checked_since(since)?;
        if let Kind::Log { since: s, .. } = &mut self.kind {
            *s = since;
        }
        self.buf.drain(..=nl);
        self.need_start = false;
        Ok(true)
    }

    fn take_rounds(&mut self) -> Result<(), String> {
        if self.need_start && !self.take_start()? {
            return Ok(());
        }
        while let Some(at) = self
            .buf
            .windows(self.end_marker.len())
            .position(|w| w == self.end_marker.as_slice())
        {
            let Some(eol) = self.buf[at..].iter().position(|&b| b == b'\n') else {
                return Ok(()); // the exit status of the last section is still on its way
            };
            let round: Vec<u8> = self.buf.drain(..=at + eol).collect();
            let names: Vec<&str> = self.names.iter().map(String::as_str).collect();
            let sections = helper::parse_sections(&self.sentinel, &round, &names)?;
            self.rounds += 1;
            let obs = self.kind.evaluate(&sections).inspect_err(|_| {
                self.failed_exit = sections.first().map(|s| s.code);
            })?;
            let done = obs.done;
            self.last = Some(obs.clone());
            if done {
                self.verdict = Some(obs);
                return Ok(());
            }
        }
        if self.buf.len() > MAX_ROUND {
            return Err("a round of device output went past the cap".into());
        }
        Ok(())
    }
}

impl Write for Watcher {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if self.verdict.is_some() || self.error.is_some() {
            return Err(std::io::Error::other("wait is over"));
        }
        self.buf.extend_from_slice(b);
        if let Err(e) = self.take_rounds() {
            self.error = Some(e);
        }
        if self.verdict.is_some() || self.error.is_some() {
            // the chunk was consumed; the next write (or the pump's own stop) ends the stream
            return Err(std::io::Error::other("wait is over"));
        }
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// ---- wait log ----

/// The regex is any text without NUL or a line break; the tag is `[A-Za-z0-9_.:-]+` without a
/// leading `-` (it would read as a logcat option), and not `adbd` (see [`tag_args`]). The regex
/// dialect is logcat's own (ECMAScript).
pub fn valid_log_args(regex: &str, tag: Option<&str>) -> Result<(), String> {
    if regex.is_empty() || regex.bytes().any(|b| b == 0 || b == b'\n' || b == b'\r') {
        return Err("the regex must be non-empty text without NUL or a line break".into());
    }
    if let Some(t) = tag
        && t.split(':').next() == Some("adbd")
    {
        return Err(
            "--tag adbd is refused: adbd logs every service request, so a wait on its tag would match its own polls"
                .into(),
        );
    }
    if let Some(t) = tag
        && (t.is_empty()
            || t.starts_with('-')
            || !t
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b)))
    {
        return Err(format!(
            "--tag '{t}' must be letters, digits and _ . : - (no leading -)"
        ));
    }
    Ok(())
}

/// A start time `-T` reads as a time: digits, a dot, digits.
fn valid_since(t: &str) -> bool {
    let Some((a, b)) = t.split_once('.') else {
        return false;
    };
    !a.is_empty() && !b.is_empty() && a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit())
}

/// `R=$(printf '\x..'); ` with every byte of the regex written as a hex escape. adbd logs every
/// service string at I level (`adbd service requested '...'`, [M] on the emulator and a Samsung
/// A04), so a regex whose text is in the command line matches adbd's own line at once. Escaped,
/// the text is not in the line; and no byte of the regex can be shell syntax either.
fn regex_var(regex: &str) -> String {
    let esc: String = regex.bytes().map(|b| format!("\\x{b:02x}")).collect();
    format!("R=$(printf {}); ", quote(&esc))
}

/// `-s TAG` for a tagged wait. Untagged, `adbd:S` silences adbd's own lines: it logs every service
/// string it is asked to run (`adbd service requested '...'`, [M]), and each stock poll is one such
/// request, so a regex like `printf` or `logcat`, or one that matches adbd's own wording, would end
/// the wait on the poll's own log line. Both routes carry the same text. A tagged wait is already
/// limited to its tag, and `adbd` itself is refused by [`valid_log_args`] for the same reason.
fn tag_args(spec: &LogSpec) -> String {
    match spec.tag.as_deref() {
        Some(t) => format!(" -s {}", quote(t)),
        None => " adbd:S".to_owned(),
    }
}

/// One poll of the stock recipe: lines since `since`, the first match, no waiting (`-d`).
pub fn log_poll_cmd(spec: &LogSpec, since: &str) -> String {
    poll_cmd(spec, &quote(since))
}

fn poll_cmd(spec: &LogSpec, since_expr: &str) -> String {
    format!(
        "{}logcat -d -T {since_expr}{} -e \"$R\" -m 1",
        regex_var(&spec.regex),
        tag_args(spec)
    )
}

/// The native recipe for any kind: [`loop_script`] of the kind's probes. `wait log` first takes the
/// device clock into `$t` and prints it behind a start marker (the [`Watcher`] reads it), then
/// polls `logcat -d -T "$t"` each round. A blocking `logcat -T <time> -e RE -m 1` would need no
/// polling but sometimes misses new lines on a quiet device (20/56 seen in one session, 22/24 and 12/12 in others, 5/6 on the A04 [M], docs/research/wait), and
/// leaks a logcat when the host hangs up; a poll loop dies of SIGPIPE on its next write.
pub fn native_script(sentinel: &str, kind: &Kind, rounds: u64, interval_ms: u64) -> String {
    let probes = kind.native_probes();
    let cmds: Vec<(&str, &str)> = probes
        .iter()
        .map(|(n, c)| (n.as_str(), c.as_str()))
        .collect();
    let lp = loop_script(sentinel, &cmds, rounds, interval_ms);
    match kind {
        Kind::Log { .. } => format!("t=$({LOG_T0_CMD}); echo \"{sentinel} T $t\"; {lp}"),
        _ => lp,
    }
}

/// Validate a start time the stock recipe read from the device before it goes back into a command.
pub fn checked_since(t: &str) -> Result<String, String> {
    let t = t.trim();
    if valid_since(t) {
        Ok(t.to_owned())
    } else {
        Err(format!(
            "the device clock read '{t}', not seconds.nanoseconds"
        ))
    }
}
