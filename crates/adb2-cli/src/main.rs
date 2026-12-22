mod budget;
mod helpers;
#[cfg(any(unix, windows))]
mod incremental;
mod json;
mod json_run;
mod native;
mod opts;
#[cfg(any(unix, windows))]
mod passthrough;
mod refuse;
mod resident;
mod route;
mod rpc;
mod screenshot;
mod selfversion;
mod serve;
mod ui;
mod uipass;
mod via;

use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    adb2_core::phase::mark("main");
    let started = std::time::Instant::now();
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let argv0 = std::env::args_os().next();
    if let Some(code) =
        selfversion::try_run(&args, &|k| std::env::var_os(k), argv0.as_deref(), started)
    {
        return code;
    }
    let mut split = opts::split_json(&args, &|k| std::env::var_os(k), argv0.as_deref());
    apply_env_exemption(&mut split, std::io::stdin().is_terminal());
    if split.timeout_from_env && split.word() == Some("serve") {
        // a session is not a bounded plan: a bad ADB2_TIMEOUT_MS is as irrelevant to it as a good one
        split.timeout_ms = None;
        split.timeout_error = None;
    }
    if let Some(e) = split
        .via_error
        .as_ref()
        .or(split.timeout_error.as_ref())
        .or(split.idle_error.as_ref())
    {
        return usage_exit(&split, e);
    }
    // Static half of the rule that an explicit limit is never dropped: a route that has no idle timer
    // is refused. It is the first thing after argv parsing, ahead of every early-return route
    // below (helpers, serve, resident, agent); `selfversion::try_run`, which runs earlier still,
    // defers to it for the same reason it defers on a bad `--timeout`. A new route cannot bypass it; the guard test
    // `an_explicit_limit_is_refused_before_every_early_route` lists them. The runtime half (native
    // declines before the stream opens) is in native.rs and json_run.rs.
    if split.idle().explicit && !idle_enforceable(&split) {
        return usage_exit(&split, budget::Idle::REFUSED);
    }
    if let Some(code) = helpers::try_run(&split, argv0.as_deref(), started) {
        return code;
    }
    if let Some(code) = screenshot::try_run(&split, argv0.as_deref(), started) {
        return code;
    }
    if let Some(code) = ui::try_run(&split, argv0.as_deref(), started) {
        return code;
    }
    let word = split.word().map(str::to_owned);
    let rest: Vec<String> = split.command.map_or(Vec::new(), |i| {
        split.args[i + 1..]
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    });
    let entry = route::entry_for(word.as_deref(), &rest, split.json);
    let mut mode = json_run::Mode {
        strict_native: split.via == route::Via::Native,
        started: Some(started),
        ..Default::default()
    };
    match route::decide(split.via, entry, word.as_deref().unwrap_or("")) {
        route::Decision::Reject(msg) => return usage_exit(&split, &msg),
        d @ (route::Decision::Stock { .. } | route::Decision::Resident) => {
            let reason = match d {
                route::Decision::Stock { reason } => reason.map(std::borrow::Cow::Borrowed),
                _ => {
                    // the default route of a one-shot: a resident daemon if one answers
                    match serve::resident_hit(&split, started) {
                        Ok(Ok(code)) => return code,
                        // the miss cause, named in the envelope
                        Ok(Err(why)) => Some(std::borrow::Cow::Owned(format!(
                            "no resident agent answered ({why}); ran the stock recipe (`adb2 agent up` starts one)"
                        ))),
                        Err(serve::Usage(msg)) => return usage_exit(&split, &msg),
                    }
                }
            };
            mode.force_stock = true;
            mode.reason = reason;
            if entry.name == "agent getprop" {
                match serve::stock_recipe(&mut split) {
                    Ok(rc) => mode.getprop = Some(rc),
                    Err(serve::Usage(msg)) => return usage_exit(&split, &msg),
                }
            }
        }
        route::Decision::Proceed => {}
    }
    if route::is_help_json(word.as_deref(), &rest, split.json) {
        return json_run::help();
    }
    if !mode.force_stock
        && let Some(r) = serve::try_run(&split, started)
    {
        return match r {
            Ok(code) => code,
            Err(serve::Usage(msg)) => usage_exit(&split, &msg),
        };
    }
    // while our UI helper holds the UiAutomation slot stock `uiautomator` would be killed
    if let Some(code) = uipass::try_run(&split, !split.json, started) {
        return code;
    }
    let budget = split.timeout_ms.map(|ms| budget::Budget::new(ms, started));
    // held until stock is done with it: it removes the staging folder when dropped
    #[cfg(any(unix, windows))]
    let staged = {
        let install = incremental::prepare(&mut split, budget);
        if let Some(n) = install.interrupted {
            return passthrough::die_of_signal(n);
        }
        match install.not_used {
            Some(why) if split.json => mode.reason = Some(why.into()),
            // stderr only: Flutter parses stock's stdout. A closed stderr must not panic.
            Some(why) => {
                let _ = writeln!(std::io::stderr(), "adb2: {why}");
            }
            None => {}
        }
        install.staged
    };
    if split.json {
        return json_run::run(&split, budget, mode);
    }
    if let Some(e) = &split.timeout_error {
        // a closed or broken stderr must not turn the usage error into a panic (`eprintln!` would)
        let _ = writeln!(std::io::stderr(), "adb2: {e}");
        return ExitCode::from(2);
    }
    if !mode.force_stock
        && let Some(code) = native::try_run(&split.args, budget, split.idle(), mode.strict_native)
    {
        return code;
    }
    via::note("stock-adb");
    #[cfg(any(unix, windows))]
    if let Some(staged) = staged {
        return passthrough::run_child(&split.args, budget, false, staged);
    }
    match budget {
        // stock gets what is left of the budget; without --timeout the process is replaced
        #[cfg(any(unix, windows))]
        Some(b) => passthrough::run_child(
            &split.args,
            Some(b),
            plan_raws_tty(&split, std::io::stdin().is_terminal()),
            (),
        ),
        _ => fallback(&split.args),
    }
}

/// Whether `--idle-timeout` can be enforced: only the native `shell` and `exec-out` streams have an
/// idle timer. Every other route (stock passthrough, `devices`, `agent *`, `serve`, `--via stock`)
/// cannot, so an explicit limit there is a usage error.
fn idle_enforceable(split: &opts::Split) -> bool {
    split.via != route::Via::Stock
        && matches!(
            opts::plan(&split.args, &|k| std::env::var_os(k)),
            opts::Plan::Shell(_) | opts::Plan::ExecOut(_)
        )
}

/// A usage error of adb2's own (an adb2-only subcommand or option): exit 2 in both modes, an
/// envelope under `--json`, one `adb2: <msg>` line otherwise. Never handed to stock.
fn usage_exit(split: &opts::Split, msg: &str) -> ExitCode {
    if split.json {
        return json_run::usage(split, msg);
    }
    let _ = writeln!(std::io::stderr(), "adb2: {msg}");
    ExitCode::from(2)
}

/// Everything adb2 does not implement natively runs through stock adb (ADR-0002 §2, ADR-0003).
#[cfg(any(unix, windows))]
fn fallback(args: &[OsString]) -> ExitCode {
    passthrough::exec_stock(args)
}

/// Other hosts have no passthrough.
#[cfg(not(any(unix, windows)))]
fn fallback(_args: &[OsString]) -> ExitCode {
    let _ = writeln!(
        std::io::stderr(),
        "adb2: passthrough is not supported on this platform"
    );
    ExitCode::from(1)
}

/// Plain mode only: `ADB2_TIMEOUT_MS` must not cut `shell` on a tty, a following `logcat`,
/// `server nodaemon`... (only the explicit flag does), and a bad value there is as irrelevant as a
/// good one. Under `--json` it always applies: the call has to end in one envelope, and a stream
/// or an interactive session is refused there anyway.
fn apply_env_exemption(split: &mut opts::Split, stdin_tty: bool) {
    if split.timeout_from_env && !split.json && env_timeout_exempt(split, stdin_tty) {
        split.timeout_ms = None;
        split.timeout_error = None;
    }
}

/// Stock puts the local terminal in raw mode for this plan (an interactive `shell`).
#[cfg(any(unix, windows))]
fn plan_raws_tty(split: &opts::Split, stdin_tty: bool) -> bool {
    let Some(i) = split.command else { return false };
    if split.args[i] != "shell" {
        return false;
    }
    let rest: Vec<String> = split.args[i + 1..]
        .iter()
        .map(|a| refuse::byte_exact(a))
        .collect();
    refuse::shell_puts_tty_raw(&rest, stdin_tty)
}

/// Whether `ADB2_TIMEOUT_MS` must leave this plan alone (see `refuse::env_timeout_exempt`).
fn env_timeout_exempt(split: &opts::Split, stdin_tty: bool) -> bool {
    if split.server_mode {
        return true;
    }
    let Some(i) = split.command else { return false };
    let word = split.args[i].to_string_lossy();
    let rest: Vec<String> = split.args[i + 1..]
        .iter()
        .map(|a| refuse::byte_exact(a))
        .collect();
    refuse::env_timeout_exempt(&word, &rest, stdin_tty)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(args: &[&str], env: &str) -> opts::Split {
        let a: Vec<OsString> = args.iter().map(OsString::from).collect();
        let env = env.to_string();
        opts::split_json(
            &a,
            &move |k| (k == "ADB2_TIMEOUT_MS").then(|| OsString::from(&env)),
            None,
        )
    }

    /// stock measures the `-e` value with `strlen`: a lone `0xff` is one byte, a valid escape, so
    /// `shell -e <0xff>` is the interactive form (raw tty, no env timeout)
    #[cfg(unix)]
    #[test]
    fn a_one_raw_byte_escape_keeps_the_shell_interactive() {
        use std::os::unix::ffi::OsStringExt;
        let ff = OsString::from_vec(vec![0xff]);
        let a = vec![OsString::from("shell"), OsString::from("-e"), ff];
        let s = opts::split_json(&a, &|_| None, None);
        assert!(plan_raws_tty(&s, true));
        assert!(env_timeout_exempt(&s, true));
    }

    #[test]
    fn the_env_exemption_is_plain_mode_only() {
        // plain: a pty shell on a terminal is exempt, good or bad value
        for env in ["500", "abc"] {
            let mut s = split(&["shell", "-t", "top"], env);
            apply_env_exemption(&mut s, true);
            assert_eq!((s.timeout_ms, s.timeout_error), (None, None), "{env}");
        }
        // --json: the budget (or the usage error) stays
        let mut s = split(&["--json", "shell", "-t", "top"], "500");
        apply_env_exemption(&mut s, true);
        assert_eq!(s.timeout_ms, Some(500));
        let mut s = split(&["--json", "shell", "-t", "top"], "abc");
        apply_env_exemption(&mut s, true);
        assert!(s.timeout_error.is_some());
    }
}
