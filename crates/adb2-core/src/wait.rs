//! The wait frame (#35): what to ask the device, and the one verdict function both routes share.
//! A wait is a list of read-only probe sections ([`crate::helper`]) plus [`Kind::evaluate`], a pure
//! function from the sections of one round to an [`Obs`]. The stock route runs one `adb shell -n`
//! per section per round and sleeps on the host; the native route runs the same section text in a
//! device-side loop ([`loop_script`]) inside one shell-v2 stream, and a [`Watcher`] cuts the stream
//! into rounds and calls the same `evaluate`. No I/O here, so every piece is fixture-tested.

use crate::helper::{self, Section, quote};
use std::io::Write;

/// A field of an [`Obs`], as the envelope prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Val {
    Bool(bool),
    Str(String),
    Null,
}

/// What one round of probes showed.
#[derive(Debug, Clone, PartialEq, Eq)]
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Boot,
    /// `since` is the device clock (`date +%s.%N`) at the start of the wait: older lines never
    /// match.
    Log {
        spec: LogSpec,
        since: String,
    },
}

/// The device clock with a fraction, the form `logcat -T` reads as a time. A bare integer would be
/// a line count to logcat (`logcat --help`: `-T N` is the last N lines), so a fraction is required.
pub const LOG_T0_CMD: &str = "date +%s.%N";

impl Kind {
    /// The `op` of the envelope.
    pub fn name(&self) -> &'static str {
        match self {
            Kind::Boot => "wait boot",
            Kind::Log { .. } => "wait log",
        }
    }

    /// Pause between rounds when `--interval-ms` is not given. [E]
    pub fn default_interval_ms(&self) -> u64 {
        match self {
            Kind::Boot => 250,
            Kind::Log { .. } => 500,
        }
    }

    /// Time budget when neither `--timeout` nor `ADB2_TIMEOUT_MS` is given. [E]
    pub fn default_timeout_ms(&self) -> u64 {
        match self {
            Kind::Boot => 180_000,
            Kind::Log { .. } => 60_000,
        }
    }

    /// The sections of one round, `(name, command)`. The last one ends the round in a native stream.
    pub fn probes(&self) -> Vec<(String, String)> {
        match self {
            Kind::Boot => vec![("boot".into(), "getprop sys.boot_completed".into())],
            Kind::Log { spec, since } => vec![("log".into(), log_poll_cmd(spec, since))],
        }
    }

    /// The sections of one round of the native loop. `wait log` reads the start time from a shell
    /// variable the script set before the loop, where the stock recipe writes the literal.
    pub fn native_probes(&self) -> Vec<(String, String)> {
        match self {
            Kind::Boot => self.probes(),
            Kind::Log { spec, .. } => vec![("log".into(), poll_cmd(spec, "\"$t\""))],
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
/// polling but sometimes misses new lines on a quiet device (20/56 seen in one session, 22/24 and 12/12 in others [M], docs/research/wait), and
/// leaks a logcat when the host hangs up; a poll loop dies of SIGPIPE on its next write.
pub fn native_script(sentinel: &str, kind: &Kind, rounds: u64, interval_ms: u64) -> String {
    let probes = kind.native_probes();
    let cmds: Vec<(&str, &str)> = probes
        .iter()
        .map(|(n, c)| (n.as_str(), c.as_str()))
        .collect();
    let lp = loop_script(sentinel, &cmds, rounds, interval_ms);
    match kind {
        Kind::Boot => lp,
        Kind::Log { .. } => format!("t=$({LOG_T0_CMD}); echo \"{sentinel} T $t\"; {lp}"),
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
