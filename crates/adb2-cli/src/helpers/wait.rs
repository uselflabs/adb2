//! `adb2 wait boot`, `wait log <RE> [--tag T]` (issue #35, PR 1) and `ready`, `wait gone`,
//! `wait activity`, `wait cool` (PR 2): read-only waits that end
//! on a device condition and report how long that took. Both routes feed one verdict function
//! ([`adb2_core::wait`]): the stock route polls with one `adb shell -n` per probe and sleeps on the
//! host; the native route runs the same probe text in a device-side loop inside one shell-v2
//! stream, for `wait log` too (a blocking `logcat -T <time>` saw 20/56, 22/24 and 12/12 of the new lines in three
//! emulator sessions and 5/6 on the A04 phone [M], see `docs/research/wait/emulator-probe.txt`). A wait is read-only, so nothing here
//! is retried after the service request went out: a native timeout or a cut stream is final, never
//! handed to stock and never reopened (`wait boot` and `ready` before the device exists are the
//! exception: the server answered FAIL before any service request, so nothing ran).
//!
//! The default route is read from the `wait` row of [`crate::route::TABLE`] (the `ready` row for
//! `ready`): it stays stock until a saved benchmark flips the row. `--via native` always runs the one-stream path.

use super::{Failed, LimitedBuf, native_failure, sentinel};
use crate::budget::{Budget, EXIT_TIMEOUT};
use crate::json::{self, Kind};
use crate::opts::{self, Plan, Split};
use crate::route::{Route, Via};
use adb2_core::ops::{Io, Op, Shell, ShellRequest};
use adb2_core::transport::{Error, Server};
use adb2_core::wait::{self as core, LogSpec, Obs, Val};
use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;
use std::time::{Duration, Instant};

pub(crate) const USAGE: &str = "usage: wait boot | wait log <regex> [--tag TAG] | wait gone <package[:process]> | wait activity <pkg[/activity]> | wait cool [--max-temp C]  (each takes [--interval-ms N]);  ready [--boot] [--min-free-mb N] [--unlocked] [--interval-ms N]";
/// Lowest `--interval-ms`: below this the stock route would spend its time spawning `adb`.
const MIN_INTERVAL_MS: u64 = 50;
const MAX_INTERVAL_MS: u64 = 3_600_000;
/// Setup retry while the device is absent: the server's own `wait-for-*` period
/// (`services.cpp:210-258` at android-17.0.0_r2).
const ABSENT_RETRY: Duration = Duration::from_millis(100);

/// Which wait, as parsed from the command line or an RPC request.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Which {
    Boot,
    Log(LogSpec),
    Ready {
        min_free_mb: Option<u64>,
        unlocked: bool,
    },
    Gone(String),
    Activity(String),
    Cool(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Params {
    pub which: Which,
    pub interval_ms: Option<u64>,
}

fn interval(v: &str) -> Result<u64, String> {
    let n: u64 = v
        .parse()
        .map_err(|_| format!("--interval-ms takes a number of milliseconds, got '{v}'"))?;
    if !(MIN_INTERVAL_MS..=MAX_INTERVAL_MS).contains(&n) {
        return Err(format!(
            "--interval-ms must be {MIN_INTERVAL_MS}..{MAX_INTERVAL_MS}, got {n}"
        ));
    }
    Ok(n)
}

/// `pkg` or `pkg:process`, as `pidof` takes it. No shell syntax can pass.
fn valid_package(p: &str) -> bool {
    let (pkg, proc_) = p.split_once(':').map_or((p, None), |(a, b)| (a, Some(b)));
    let ok = |t: &str, extra: &[u8]| {
        !t.is_empty()
            && t.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || extra.contains(&b))
    };
    ok(pkg, b".") && proc_.is_none_or(|q| ok(q, b""))
}

/// `pkg`, `pkg/.Activity` or `pkg/com.x.Activity` (an inner class may carry `$`).
fn valid_activity(a: &str) -> bool {
    let ok = |t: &str| {
        !t.is_empty()
            && t.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.$".contains(&b))
    };
    match a.split_once('/') {
        Some((p, c)) => ok(p) && ok(c) && !c.contains('/'),
        None => ok(a),
    }
}

/// The words of `wait ...` (subcommand first) or of `ready ...` (`rest[0]` is `"ready"`). An unknown
/// option is a usage error that says where global options go.
pub(crate) fn parse(rest: &[&str]) -> Result<Params, String> {
    let Some((sub, args)) = rest.split_first() else {
        return Err(USAGE.into());
    };
    let label = if *sub == "ready" {
        "ready".to_owned()
    } else {
        format!("wait {sub}")
    };
    let (mut tag, mut iv, mut pos) = (None, None, Vec::new());
    let (mut max_temp, mut min_free, mut unlocked) = (None, None, false);
    let mut it = args.iter();
    let mut only_positional = false;
    while let Some(&a) = it.next() {
        if only_positional || !a.starts_with('-') || a == "-" {
            pos.push(a);
            continue;
        }
        let mut value = |name: &str, inline: Option<&str>| -> Result<String, String> {
            inline
                .map(str::to_owned)
                .or_else(|| it.next().map(|v| (*v).to_owned()))
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match a.split_once('=').map_or((a, None), |(k, v)| (k, Some(v))) {
            ("--", None) => only_positional = true,
            ("--interval-ms", v) => iv = Some(interval(&value("--interval-ms", v)?)?),
            ("--tag", v) if *sub == "log" => tag = Some(value("--tag", v)?),
            ("--max-temp", v) if *sub == "cool" => {
                let t = value("--max-temp", v)?;
                let c: f64 = t.parse().map_err(|_| {
                    format!("--max-temp takes degrees Celsius, a number, got '{t}'")
                })?;
                if !(0.0..=100.0).contains(&c) {
                    return Err(format!("--max-temp must be 0..100 degrees C, got {t}"));
                }
                max_temp = Some(c);
            }
            ("--min-free-mb", v) if *sub == "ready" => {
                let t = value("--min-free-mb", v)?;
                // the envelope's `min_free_mb` is an i64
                min_free = Some(
                    t.parse::<u64>()
                        .ok()
                        .filter(|m| i64::try_from(*m).is_ok())
                        .ok_or_else(|| {
                            format!("--min-free-mb takes a number of megabytes, got '{t}'")
                        })?,
                );
            }
            ("--unlocked", None) if *sub == "ready" => unlocked = true,
            // the default spelled out: `ready` always includes the boot flag
            ("--boot", None) if *sub == "ready" => {}
            _ => {
                return Err(format!(
                    "{label}: unknown option '{a}' (global options such as --timeout go before `{}`). {USAGE}",
                    if *sub == "ready" { "ready" } else { "wait" }
                ));
            }
        }
    }
    let one = |what: &str| -> Result<&str, String> {
        match pos.as_slice() {
            [v] => Ok(v),
            _ => Err(format!("{label} takes {what}. {USAGE}")),
        }
    };
    let which = match *sub {
        "boot" => match pos.as_slice() {
            [] => Which::Boot,
            [a, ..] => return Err(format!("wait boot takes no arguments, got '{a}'")),
        },
        "log" => match pos.as_slice() {
            [re] => {
                core::valid_log_args(re, tag.as_deref())?;
                Which::Log(LogSpec {
                    regex: (*re).to_owned(),
                    tag,
                })
            }
            _ => return Err(format!("wait log takes one regex. {USAGE}")),
        },
        "gone" => {
            let p = one("one package")?;
            if !valid_package(p) {
                return Err(format!(
                    "wait gone: '{p}' is not a package name (letters, digits, _ and . with an optional :process)"
                ));
            }
            Which::Gone(p.to_owned())
        }
        "activity" => {
            let a = one("one activity")?;
            if !valid_activity(a) {
                return Err(format!(
                    "wait activity: '{a}' is not pkg or pkg/Activity (letters, digits, _ . $)"
                ));
            }
            Which::Activity(a.to_owned())
        }
        "cool" => match pos.as_slice() {
            [] => Which::Cool(max_temp.unwrap_or(core::DEFAULT_MAX_TEMP_C)),
            [a, ..] => return Err(format!("wait cool takes no arguments, got '{a}'")),
        },
        "ready" => match pos.as_slice() {
            [] => Which::Ready {
                min_free_mb: min_free,
                unlocked,
            },
            [a, ..] => return Err(format!("ready takes no arguments, got '{a}'")),
        },
        other => return Err(format!("wait: unknown subcommand '{other}'. {USAGE}")),
    };
    Ok(Params {
        which,
        interval_ms: iv,
    })
}

/// A finished wait that did not meet its condition.
pub(crate) struct Stopped {
    pub f: Failed,
    pub polls: usize,
    pub last: Option<Obs>,
    pub waited_ms: u128,
    /// `wait log`: logcat itself exited with this status (JSON status 20).
    pub exit_code: Option<i32>,
}

impl Stopped {
    fn of(f: Failed) -> Self {
        Stopped {
            f,
            polls: 0,
            last: None,
            waited_ms: 0,
            exit_code: None,
        }
    }
}

pub(crate) struct Met {
    pub obs: Obs,
    pub via: &'static str,
    pub transport_id: Option<u64>,
    pub polls: usize,
    pub waited_ms: u128,
}

pub(crate) struct Wait<'a> {
    pub split: &'a Split,
    pub params: Params,
    pub budget: Budget,
    pub explicit_budget: bool,
    pub interval_ms: u64,
    pub started: Instant,
}

/// Runs `wait ...` and returns its exit code; `rest` are the words after `wait`.
pub(super) fn try_run(split: &Split, rest: &[&str], started: Instant) -> ExitCode {
    let params = match parse(rest) {
        Ok(p) => p,
        Err(m) => return super::usage(split, &m),
    };
    if split.via == Via::Agent {
        return super::usage(
            split,
            &format!(
                "--via agent: '{}' has no agent path (accepts --via auto|native|stock)",
                if matches!(params.which, Which::Ready { .. }) {
                    "ready"
                } else {
                    "wait"
                }
            ),
        );
    }
    let w = Wait::new(split, params, started);
    w.go()
}

fn probe_kind(which: &Which, since: &str) -> core::Kind {
    match which {
        Which::Boot => core::Kind::Boot,
        Which::Ready {
            min_free_mb,
            unlocked,
        } => core::Kind::Ready {
            min_free_mb: *min_free_mb,
            unlocked: *unlocked,
        },
        Which::Gone(p) => core::Kind::Gone { pkg: p.clone() },
        Which::Activity(a) => core::Kind::Activity { wanted: a.clone() },
        Which::Cool(c) => core::Kind::Cool { max_temp: *c },
        Which::Log(spec) => core::Kind::Log {
            spec: spec.clone(),
            since: since.to_owned(),
        },
    }
}

/// The route of the `wait` row (the `ready` row for `ready`): what `--via auto` does.
fn default_route(row: &str) -> Route {
    crate::route::TABLE
        .iter()
        .find(|e| e.name == row)
        .map_or(Route::Stock, |e| e.route)
}

impl<'a> Wait<'a> {
    pub(crate) fn new(split: &'a Split, params: Params, started: Instant) -> Self {
        let kind = probe_kind(&params.which, "");
        let timeout_ms = split
            .timeout_ms
            .unwrap_or_else(|| kind.default_timeout_ms());
        let interval_ms = params
            .interval_ms
            .unwrap_or_else(|| kind.default_interval_ms());
        Wait {
            split,
            budget: Budget::new(timeout_ms, started),
            explicit_budget: split.timeout_ms.is_some(),
            interval_ms,
            params,
            started,
        }
    }

    fn name(&self) -> &'static str {
        probe_kind(&self.params.which, "").name()
    }

    /// The `route::TABLE` row this wait is listed under.
    fn row(&self) -> &'static str {
        if matches!(self.params.which, Which::Ready { .. }) {
            "ready"
        } else {
            "wait"
        }
    }

    /// Only `wait boot` and `ready` can start before the device exists.
    fn waits_for_device(&self) -> bool {
        probe_kind(&self.params.which, "").waits_for_device()
    }

    fn go(&self) -> ExitCode {
        let (res, reason, ran) = match (self.split.via, default_route(self.row())) {
            (Via::Native, _) => (self.native(), None, "native"),
            (Via::Stock, _) => (self.stock(), Some("--via stock".to_owned()), "stock-adb"),
            (_, Route::Native) => match self.native() {
                Err(s) if s.f.handoff => {
                    let why = format!(
                        "native path failed before anything ran on the device ({}); ran the stock recipe",
                        s.f.message
                    );
                    (self.stock(), Some(why), "stock-adb")
                }
                r => (r, None, "native"),
            },
            (_, _) => (
                self.stock(),
                Some(format!(
                    "default for {} is the stock poll recipe; --via native runs one shell-v2 stream",
                    self.row()
                )),
                "stock-adb",
            ),
        };
        let reason = reason.as_deref();
        match res {
            Ok(m) => {
                crate::via::note(m.via);
                self.render_ok(&m, reason)
            }
            Err(s) => {
                crate::via::note(ran);
                self.render_fail(&s, reason, ran)
            }
        }
    }

    pub(crate) fn timeout_message(&self) -> String {
        let mut m = self.budget.message();
        if !self.explicit_budget {
            m.push_str(&format!(
                " ({} default; --timeout MS changes it)",
                self.name()
            ));
        }
        m
    }

    fn timed_out(&self, polls: usize, last: Option<Obs>, waited: Instant) -> Stopped {
        Stopped {
            f: Failed::new(Kind::Timeout, self.timeout_message()),
            polls,
            last,
            waited_ms: waited.elapsed().as_millis(),
            exit_code: None,
        }
    }

    // ---- stock: one `adb shell -n` per probe per round ----

    #[cfg(any(unix, windows))]
    fn stock(&self) -> Result<Met, Stopped> {
        use super::stock_call;
        let prefix: Vec<OsString> = self.split.args[..self.split.command.unwrap_or(0)].to_vec();
        let first = Instant::now();
        let mut since = String::new();
        if matches!(self.params.which, Which::Log(_)) {
            let t0 = stock_call(&prefix, "t0", core::LOG_T0_CMD, Some(self.budget))
                .map_err(|f| self.stock_stopped(f, 0, None, first))?;
            since = core::checked_since(&t0.text())
                .map_err(|m| Stopped::of(Failed::new(Kind::Protocol, m)))?;
        }
        let kind = probe_kind(&self.params.which, &since);
        let boot = kind.waits_for_device();
        let (mut polls, mut last) = (0usize, None);
        loop {
            polls += 1;
            let mut sections = Vec::new();
            let mut not_yet = false;
            for (name, cmd) in kind.probes() {
                match stock_call(&prefix, &name, &cmd, Some(self.budget)) {
                    Ok(s) => sections.push(s),
                    // the device is not there yet: nothing ran, so keep waiting (`wait boot` and `ready`)
                    Err(f) if boot && absent(f.kind) => {
                        not_yet = true;
                        break;
                    }
                    Err(f) => return Err(self.stock_stopped(f, polls, last, first)),
                }
            }
            if !not_yet {
                // stock's `adb shell` exits 255 when the stream ended without an exit packet
                // (`client/commandline.cpp:299`, android-17.0.0_r2): a cut stream, status 14 as on
                // the native route, not a `pidof` that failed on the device
                if matches!(self.params.which, Which::Gone(_))
                    && sections.first().is_some_and(|s| s.code == 255)
                {
                    return Err(Stopped {
                        f: Failed::new(
                            Kind::Protocol,
                            "the shell stream ended without an exit status (device gone or connection reset)".into(),
                        ),
                        polls,
                        last: last.clone(),
                        waited_ms: first.elapsed().as_millis(),
                        exit_code: None,
                    });
                }
                let obs = kind.evaluate(&sections).map_err(|m| Stopped {
                    f: Failed::new(Kind::Server, m),
                    polls,
                    last: last.clone(),
                    waited_ms: first.elapsed().as_millis(),
                    exit_code: sections.first().map(|s| s.code),
                })?;
                if obs.done {
                    return Ok(Met {
                        obs,
                        via: "stock-adb",
                        transport_id: None,
                        polls,
                        waited_ms: first.elapsed().as_millis(),
                    });
                }
                last = Some(obs);
            }
            let left = self.budget.end().saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(self.timed_out(polls, last, first));
            }
            std::thread::sleep(left.min(Duration::from_millis(self.interval_ms)));
            if self.budget.expired() {
                return Err(self.timed_out(polls, last, first));
            }
        }
    }

    #[cfg(not(any(unix, windows)))]
    fn stock(&self) -> Result<Met, Stopped> {
        Err(Stopped::of(Failed::new(
            Kind::StockAdb,
            "passthrough is not supported on this platform".into(),
        )))
    }

    #[cfg(any(unix, windows))]
    fn stock_stopped(
        &self,
        mut f: Failed,
        polls: usize,
        last: Option<Obs>,
        first: Instant,
    ) -> Stopped {
        if f.kind == Kind::Timeout {
            f.message = self.timeout_message();
        }
        Stopped {
            f,
            polls,
            last,
            waited_ms: first.elapsed().as_millis(),
            exit_code: None,
        }
    }

    // ---- native: one shell-v2 stream ----

    fn native(&self) -> Result<Met, Stopped> {
        // one clock and one poll count for the whole wait, absent-device retries included, as the
        // stock route counts a round that found no device: the two routes report the same thing
        let first = Instant::now();
        match &self.params.which {
            Which::Log(_) => match self.native_once(first, 0) {
                Ok(m) => Ok(m),
                Err(Attempt::Stopped(s)) => Err(*s),
                Err(Attempt::NotYet) => unreachable!("only a wait for the device retries setup"),
            },
            _ => (0..)
                .find_map(|absent| match self.native_once(first, absent) {
                    Err(Attempt::NotYet) => {
                        let left = self.budget.end().saturating_duration_since(Instant::now());
                        if left.is_zero() {
                            return Some(Err(self.timed_out(absent + 1, None, first)));
                        }
                        std::thread::sleep(left.min(ABSENT_RETRY));
                        None
                    }
                    Err(Attempt::Stopped(s)) => Some(Err(*s)),
                    Ok(m) => Some(Ok(m)),
                })
                .expect("an endless range ends in a verdict"),
        }
    }

    fn native_once(&self, first: Instant, retries: usize) -> Result<Met, Attempt> {
        let mut probe: Vec<OsString> = self.split.args[..self.split.command.unwrap_or(0)].to_vec();
        probe.extend(["shell".into(), "true".into()]);
        let n = match opts::plan(&probe, &|k| std::env::var_os(k)) {
            Plan::Shell(n) => n,
            Plan::Decline(why) => {
                return Err(Attempt::stopped(Stopped::of(Failed {
                    handoff: true,
                    ..Failed::new(
                        Kind::Usage,
                        format!(
                            "--via native: these arguments have no native path ({why}); use --via stock"
                        ),
                    )
                })));
            }
            _ => unreachable!("a `shell true` plan is a shell plan or a decline"),
        };
        let sentinel = sentinel();
        let left_ms = self
            .budget
            .end()
            .saturating_duration_since(Instant::now())
            .as_millis() as u64;
        let command = script_for(&self.params.which, &sentinel, left_ms, self.interval_ms);
        let req = ShellRequest {
            selector: n.selector,
            term: None,
            command,
            stop_on_write_error: true,
        };
        let server = Server::new(n.server).with_deadline(self.budget.deadline());
        let mut err = LimitedBuf::default();
        let mut sink = core::Watcher::new(&sentinel, probe_kind(&self.params.which, ""));
        let r = Shell::run(
            &server,
            &req,
            Io {
                stdin: None,
                out: &mut sink,
                err: &mut err,
            },
        );
        let stopped = |f: Failed, exit_code: Option<i32>, sink: &core::Watcher| {
            Attempt::stopped(Stopped {
                f,
                polls: sink.rounds() + retries,
                last: sink.last().cloned(),
                waited_ms: first.elapsed().as_millis(),
                exit_code,
            })
        };
        let r = match r {
            Ok(r) => r,
            Err(Error::Fail(m)) if self.waits_for_device() && absent(json::classify_fail(&m)) => {
                return Err(Attempt::NotYet);
            }
            Err(e) => {
                let mut f = native_failure(self.split, Some(self.budget), &e);
                if f.kind == Kind::Timeout {
                    f.message = self.timeout_message();
                }
                return Err(stopped(f, None, &sink));
            }
        };
        if err.over {
            return Err(stopped(
                Failed::new(
                    Kind::OutputLimit,
                    "the device printed more than the helper's output cap".into(),
                ),
                None,
                &sink,
            ));
        }
        let ended = Ended {
            exit: r.exit_seen.then_some(r.exit_code),
            expired: self.budget.expired(),
        };
        match conclude(&sink, &ended) {
            Ok(obs) => Ok(Met {
                obs,
                via: "native",
                transport_id: r.transport_id,
                polls: sink.rounds() + retries,
                waited_ms: first.elapsed().as_millis(),
            }),
            Err((kind, message, exit_code)) => {
                let message = if kind == Kind::Timeout {
                    self.timeout_message()
                } else {
                    message
                };
                Err(stopped(Failed::new(kind, message), exit_code, &sink))
            }
        }
    }

    // ---- output ----

    fn head(&self, ok: bool, via: Option<&str>, reason: Option<&str>, tid: Option<u64>) -> String {
        let mut s = format!(
            "{{\"schema\":1,\"op\":{},\"ok\":{ok}",
            json::string(self.name())
        );
        if let Some(v) = via {
            s.push_str(&format!(",\"via\":{}", json::string(v)));
        }
        if let Some(r) = reason {
            s.push_str(&format!(",\"fallback_reason\":{}", json::string(r)));
        }
        if let Some(serial) = &self.split.serial {
            s.push_str(&format!(",\"serial\":{}", json::string(serial)));
        }
        if let Some(id) = tid.or(self.split.transport_id) {
            s.push_str(&format!(",\"transport_id\":{id}"));
        }
        s
    }

    fn tail(&self, mut s: String, status: u8) -> ExitCode {
        s.push_str(&format!(
            ",\"status\":{status},\"duration_ms\":{}}}\n",
            self.started.elapsed().as_millis()
        ));
        let _ = std::io::stdout().write_all(s.as_bytes());
        ExitCode::from(status)
    }

    fn render_ok(&self, m: &Met, reason: Option<&str>) -> ExitCode {
        if self.split.json {
            let mut s = self.head(true, Some(m.via), reason, m.transport_id);
            s.push_str(&obs_json(&m.obs));
            s.push_str(&format!(
                ",\"waited_ms\":{},\"polls\":{},\"interval_ms\":{}",
                m.waited_ms, m.polls, self.interval_ms
            ));
            return self.tail(s, 0);
        }
        // the exit status is the answer for `wait boot` and `wait gone`; the others print the
        // value they waited for
        let get = |k: &str| m.obs.fields.iter().find(|(n, _)| *n == k).map(|(_, v)| v);
        let mut out = std::io::stdout();
        match &self.params.which {
            Which::Log(_) => {
                if let Some(v) = get("line") {
                    let _ = writeln!(out, "{}", plain(v));
                }
            }
            Which::Activity(_) => {
                if let Some(v) = get("activity") {
                    let _ = writeln!(out, "{}", plain(v));
                }
            }
            Which::Cool(_) => {
                if let Some(v) = get("battery_c") {
                    let _ = writeln!(out, "{}", plain(v));
                }
            }
            Which::Ready { .. } => {
                for (k, v) in &m.obs.fields {
                    let _ = writeln!(out, "{k}: {}", plain(v));
                }
            }
            Which::Boot | Which::Gone(_) => {}
        }
        ExitCode::SUCCESS
    }

    /// `ready --min-free-mb`: the budget ended with free space under the minimum as the only unmet
    /// condition (booted, package manager up, unlocked if asked).
    fn below_min(&self, st: &Stopped) -> Option<(&'static str, String)> {
        if st.f.kind != Kind::Timeout {
            return None;
        }
        let last = st.last.as_ref()?;
        let why = probe_kind(&self.params.which, "").timeout_reason(last)?;
        let n = match last.fields.iter().find(|(k, _)| *k == "data_free_mb") {
            Some((_, Val::Int(n))) => *n,
            _ => return None,
        };
        let Which::Ready {
            min_free_mb: Some(min),
            ..
        } = &self.params.which
        else {
            return None;
        };
        Some((
            why,
            format!(
                "booted, but /data has {n} MB free, below --min-free-mb {min}: {}",
                st.f.message
            ),
        ))
    }

    fn render_fail(&self, st: &Stopped, reason: Option<&str>, ran: &str) -> ExitCode {
        let f = &st.f;
        let below = self.below_min(st);
        if self.split.json {
            let via = (f.kind != Kind::Usage).then_some(ran);
            let mut s = self.head(false, via, reason, None);
            if let Some((why, msg)) = &below {
                s.push_str(&format!(
                    ",\"reason\":{},\"message\":{}",
                    json::string(why),
                    json::string(msg)
                ));
            } else if f.died.is_none() && st.exit_code.is_none() {
                s.push_str(&format!(
                    ",\"error\":{{\"kind\":{},\"message\":{}}}",
                    json::string(f.kind.name()),
                    json::string(&f.message)
                ));
            }
            if let Some(c) = st.exit_code {
                s.push_str(&format!(
                    ",\"exit_code\":{c},\"message\":{}",
                    json::string(&f.message)
                ));
            }
            if let Some((_, code)) = f.signal {
                s.push_str(&format!(",\"exit_code\":{code}"));
            }
            if let Some(n) = f.died {
                s.push_str(&format!(",\"exit_code\":{}", 128 + n));
            }
            if !matches!(f.kind, Kind::Usage) {
                s.push_str(&format!(
                    ",\"waited_ms\":{},\"polls\":{},\"interval_ms\":{}",
                    st.waited_ms, st.polls, self.interval_ms
                ));
                if f.kind == Kind::Timeout
                    && let Some(l) = &st.last
                {
                    s.push_str(&format!(
                        ",\"last\":{{{}}}",
                        obs_json(l).trim_start_matches(',')
                    ));
                }
            }
            let status = match (f.signal, f.died, st.exit_code) {
                _ if below.is_some() => 20,
                (Some((n, _)), _, _) => (128 + n) as u8,
                (None, Some(_), _) | (None, None, Some(_)) => 20,
                (None, None, None) => f.kind.exit(),
            };
            return self.tail(s, status);
        }
        if let Some((_, msg)) = &below {
            let _ = writeln!(std::io::stderr(), "adb2: {msg}");
            return ExitCode::from(1);
        }
        let _ = writeln!(std::io::stderr(), "adb2: {}", f.message);
        if let Some(n) = f.signal.map(|(n, _)| n).or(f.died) {
            return crate::passthrough::die_of_signal(n);
        }
        match f.kind {
            Kind::Usage => ExitCode::from(2),
            Kind::Timeout => ExitCode::from(EXIT_TIMEOUT),
            _ => ExitCode::from(1),
        }
    }
}

/// The text run on the device for one native attempt. `left_ms` is what is left of the budget, so
/// a loop restarted after an absent device still ends with the budget.
pub(crate) fn script_for(which: &Which, sentinel: &str, left_ms: u64, interval_ms: u64) -> String {
    core::native_script(
        sentinel,
        &probe_kind(which, ""),
        core::rounds_for(left_ms, interval_ms),
        interval_ms,
    )
}

/// How the shell stream ended.
pub(crate) struct Ended {
    /// The device command's exit status, when an exit packet arrived.
    pub exit: Option<i32>,
    /// The wait's budget is spent.
    pub expired: bool,
}

/// What a finished native stream means: the verdict, or `(kind, message, exit status)`, the status being logcat's or the device loop's.
/// A `Timeout` kind's message is the caller's to fill in (it knows the budget).
pub(crate) fn conclude(
    w: &core::Watcher,
    ended: &Ended,
) -> Result<Obs, (Kind, String, Option<i32>)> {
    if let Some(v) = w.verdict() {
        return Ok(v.clone());
    }
    if let Some(m) = w.error() {
        // a probe that failed on its own (logcat exiting non-zero) is the device's answer, not a
        // broken stream
        let code = w.failed_exit();
        let kind = if code.is_some() {
            Kind::Server
        } else {
            Kind::Protocol
        };
        return Err((kind, m.to_owned(), code));
    }
    match ended.exit {
        // the device loop ran its rounds out (`sleep` returned 0 after the last one), or the
        // budget is spent: the wait is over without its condition
        Some(0) => return Err((Kind::Timeout, String::new(), None)),
        Some(_) if ended.expired => return Err((Kind::Timeout, String::new(), None)),
        // killed, out of memory, a shell error: the loop died before its budget, so the
        // condition was never going to be seen; this is the device's failure, not a timeout
        Some(c) => {
            return Err((
                Kind::Server,
                format!("the device loop exited {c} before the wait's budget was spent"),
                Some(c),
            ));
        }
        None => {}
    }
    Err((
        Kind::Protocol,
        "the shell stream ended mid-wait (device gone or connection reset); not reopened".into(),
        None,
    ))
}

/// Why a native attempt did not finish.
enum Attempt {
    /// `wait boot` and `ready` only: the server answered FAIL (no device yet), before any service request.
    NotYet,
    Stopped(Box<Stopped>),
}

impl Attempt {
    fn stopped(s: Stopped) -> Self {
        Attempt::Stopped(Box::new(s))
    }
}

/// The device is not there (yet), as the server or stock says before anything ran.
fn absent(k: Kind) -> bool {
    matches!(k, Kind::NoDevice | Kind::DeviceNotFound | Kind::Offline)
}

/// A server FAIL text (serve's `OpErr::msg`) that `wait boot` and `ready` wait out, as [`absent`] does.
pub(crate) fn rpc_absent(msg: &str) -> bool {
    absent(json::classify_fail(msg.as_bytes()))
}

/// A value as JSON text.
fn val_json(v: &Val) -> String {
    match v {
        Val::Bool(b) => b.to_string(),
        Val::Str(t) => json::string(t),
        Val::Int(n) => n.to_string(),
        // `{:?}` keeps the decimal point (38.0), which Display drops
        Val::Float(f) => format!("{f:?}"),
        Val::Ints(l) => format!(
            "[{}]",
            l.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
        ),
        Val::Null => "null".into(),
    }
}

/// A value as plain mode prints it: a string raw, the rest as in JSON.
fn plain(v: &Val) -> String {
    match v {
        Val::Str(t) => t.clone(),
        other => val_json(other),
    }
}

/// `,"k":v,...` for an observation's fields (leading comma included).
pub(crate) fn obs_json(o: &Obs) -> String {
    o.fields
        .iter()
        .map(|(k, v)| format!(",\"{k}\":{}", val_json(v)))
        .collect()
}

// ---- `serve --stdio` (rpc.rs): the same stream, one shell-v2 call per request ----

/// A validated `wait.boot` / `wait.log` request. `timeout_ms` is the request's deadline; the wait
/// has no other clock.
pub(crate) struct RpcWait {
    which: Which,
    interval_ms: u64,
    sentinel: String,
    pub(crate) sink: core::Watcher,
    /// Setup attempts that found no device (`wait boot`, `ready`): the CLI counts them as polls too.
    pub(crate) retries: usize,
}

/// `method` is `wait.boot`, `wait.log`, `wait.gone`, `wait.activity`, `wait.cool` or `ready`;
/// `params` carry the kind's own (`regex`/`tag`, `package`, `activity`, `max_temp`,
/// `min_free_mb`/`unlocked`) and `interval_ms`.
pub(crate) fn rpc_wait(method: &str, params: &serde_json::Value) -> Result<RpcWait, String> {
    use serde_json::Value;
    let interval_ms = match params.get("interval_ms") {
        None | Some(Value::Null) => None,
        Some(v) => Some(interval(
            &v.as_u64()
                .ok_or("params.interval_ms must be a number")?
                .to_string(),
        )?),
    };
    let text = |k: &str| -> Result<&str, String> {
        params
            .get(k)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("params.{k} must be a string"))
    };
    let opt = |k: &str| params.get(k).filter(|v| !v.is_null());
    let which = match method {
        "wait.boot" => Which::Boot,
        "wait.log" => {
            let regex = text("regex")?;
            let tag = match opt("tag") {
                None => None,
                Some(v) => Some(v.as_str().ok_or("params.tag must be a string")?.to_owned()),
            };
            core::valid_log_args(regex, tag.as_deref())?;
            Which::Log(LogSpec {
                regex: regex.to_owned(),
                tag,
            })
        }
        "wait.gone" => {
            let p = text("package")?;
            if !valid_package(p) {
                return Err(format!("params.package '{p}' is not a package name"));
            }
            Which::Gone(p.to_owned())
        }
        "wait.activity" => {
            let a = text("activity")?;
            if !valid_activity(a) {
                return Err(format!("params.activity '{a}' is not pkg or pkg/Activity"));
            }
            Which::Activity(a.to_owned())
        }
        "wait.cool" => {
            let c = match opt("max_temp") {
                None => core::DEFAULT_MAX_TEMP_C,
                Some(v) => v.as_f64().ok_or("params.max_temp must be a number")?,
            };
            if !(0.0..=100.0).contains(&c) {
                return Err(format!("params.max_temp must be 0..100 degrees C, got {c}"));
            }
            Which::Cool(c)
        }
        "ready" => Which::Ready {
            min_free_mb: match opt("min_free_mb") {
                None => None,
                Some(v) => Some(
                    v.as_u64()
                        .filter(|m| i64::try_from(*m).is_ok())
                        .ok_or("params.min_free_mb must be a non-negative integer")?,
                ),
            },
            unlocked: match opt("unlocked") {
                None => false,
                Some(v) => v.as_bool().ok_or("params.unlocked must be a boolean")?,
            },
        },
        m => return Err(format!("not a wait method: {m}")),
    };
    let kind = probe_kind(&which, "");
    let sentinel = sentinel();
    Ok(RpcWait {
        sink: core::Watcher::new(&sentinel, probe_kind(&which, "")),
        interval_ms: interval_ms.unwrap_or_else(|| kind.default_interval_ms()),
        retries: 0,
        which,
        sentinel,
    })
}

/// The wait's own default when a request and the session give no timeout.
pub(crate) fn rpc_default_timeout_ms(method: &str) -> Option<u64> {
    let which = match method {
        "wait.boot" => Which::Boot,
        "wait.log" => Which::Log(LogSpec {
            regex: String::new(),
            tag: None,
        }),
        "wait.gone" => Which::Gone(String::new()),
        "wait.activity" => Which::Activity(String::new()),
        "wait.cool" => Which::Cool(core::DEFAULT_MAX_TEMP_C),
        "ready" => Which::Ready {
            min_free_mb: None,
            unlocked: false,
        },
        _ => return None,
    };
    Some(probe_kind(&which, "").default_timeout_ms())
}

impl RpcWait {
    pub(crate) fn script(&self, timeout_ms: u64) -> String {
        script_for(&self.which, &self.sentinel, timeout_ms, self.interval_ms)
    }

    /// `Ok` is the result object (without `via`); `Err` is `(is_timeout, message, data)`.
    pub(crate) fn finish(
        &self,
        exit: Option<i32>,
        expired: bool,
        waited_ms: u128,
    ) -> Result<serde_json::Value, (bool, String, serde_json::Value)> {
        use serde_json::{Value, json};
        let extra = |o: &mut Value| {
            o["waited_ms"] = json!(waited_ms);
            o["polls"] = json!(self.sink.rounds() + self.retries);
            o["interval_ms"] = json!(self.interval_ms);
        };
        match conclude(&self.sink, &Ended { exit, expired }) {
            Ok(obs) => {
                let mut o = obs_value(&obs);
                o["ok"] = json!(true);
                extra(&mut o);
                Ok(o)
            }
            Err((kind, message, code)) => {
                let mut d = self.data(kind, waited_ms);
                if let Some(c) = code {
                    d["exit_code"] = json!(c);
                }
                Err((kind == Kind::Timeout, message, d))
            }
        }
    }

    fn data(&self, kind: Kind, waited_ms: u128) -> serde_json::Value {
        use serde_json::json;
        let mut d = json!({
            "kind": kind.name(),
            "waited_ms": waited_ms,
            "polls": self.sink.rounds() + self.retries,
            "interval_ms": self.interval_ms,
        });
        if let Some(l) = self.sink.last() {
            d["last"] = obs_value(l);
        }
        if kind == Kind::Timeout {
            d["exit_code"] = json!(30);
        }
        d
    }

    /// `ready` with `min_free_mb`: the deadline ended with free space under the minimum as the only
    /// unmet condition.
    /// `(reason, message)`; the serve error is a device error (like CLI status 20), not a timeout.
    pub(crate) fn below_min(&self) -> Option<(&'static str, String)> {
        let last = self.sink.last()?;
        let why = probe_kind(&self.which, "").timeout_reason(last)?;
        let free = last.fields.iter().find_map(|(k, v)| match (*k, v) {
            ("data_free_mb", Val::Int(n)) => Some(*n),
            _ => None,
        })?;
        let Which::Ready {
            min_free_mb: Some(min),
            ..
        } = &self.which
        else {
            return None;
        };
        Some((
            why,
            format!("booted, but /data has {free} MB free, below min_free_mb {min}"),
        ))
    }

    /// The `data` of a timeout error, for a deadline that ran out while the stream was open.
    pub(crate) fn timeout_data(&self, waited_ms: u128) -> serde_json::Value {
        self.data(Kind::Timeout, waited_ms)
    }
}

fn obs_value(o: &Obs) -> serde_json::Value {
    use serde_json::{Map, Value};
    let mut m = Map::new();
    for (k, v) in &o.fields {
        m.insert(
            (*k).to_owned(),
            match v {
                Val::Bool(b) => Value::from(*b),
                Val::Str(t) => Value::from(t.as_str()),
                Val::Int(n) => Value::from(*n),
                Val::Float(f) => Value::from(*f),
                Val::Ints(l) => Value::from(l.clone()),
                Val::Null => Value::Null,
            },
        );
    }
    Value::Object(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A device loop that exits non-zero ends the wait as a timeout only once the budget is spent;
    /// before that it is the device's failure (review of #166, B2).
    #[test]
    fn conclude_reads_an_exit_by_status_and_budget() {
        let w = core::Watcher::new("@@s@@", core::Kind::Boot);
        let at = |exit, expired| conclude(&w, &Ended { exit, expired }).unwrap_err();
        assert_eq!(at(Some(0), false).0, Kind::Timeout);
        assert_eq!(at(Some(143), true).0, Kind::Timeout);
        let (kind, msg, code) = at(Some(143), false);
        assert_eq!((kind, code), (Kind::Server, Some(143)));
        assert!(msg.contains("exited 143"), "{msg}");
        assert_eq!(at(None, false).0, Kind::Protocol);
    }
}
