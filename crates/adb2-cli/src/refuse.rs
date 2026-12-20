//! Commands `--json` refuses: they do not end on their own, or wait for a human, so they cannot
//! produce one envelope (ADR-0003, `docs/agents/cli-contract.md`). Parsing follows stock's:
//! `adb_shell` uses getopt `"+e:ntTx"` (`client/commandline.cpp:703-770`), and `logcat` runs on the
//! device with Android's own getopt-style options.

/// `Some(reason)` when `word rest...` must be refused.
pub fn refusal(word: &str, rest: &[String]) -> Option<&'static str> {
    match word {
        "shell" => shell_is_interactive(rest).then_some("an interactive shell"),
        "logcat" | "lolcat" | "longcat" => {
            (!logcat_is_bounded(rest)).then_some("a logcat that follows the log")
        }
        // `exec:` with an empty command is a login shell too (shell_service.cpp:387-389)
        "exec-out" | "exec-in" => rest
            .first()
            .is_some_and(String::is_empty)
            .then_some("an interactive shell (empty command)"),
        "track-devices" | "track-app" | "track-jdwp" | "jdwp" => Some("a stream"),
        "mdns" => {
            (rest.first().map(String::as_str) == Some("track-services")).then_some("a stream")
        }
        // `adb pair HOST` without a code reads it from stdin (commandline.cpp:1789-1797)
        "pair" => (rest.iter().filter(|a| !a.starts_with('-')).count() == 1)
            .then_some("a prompt for the pairing code"),
        // both wait for a person on the device
        "backup" | "restore" => Some("a transfer that waits for confirmation on the device"),
        "raw" => Some("a raw service stream"),
        w if w.starts_with("wait-for-") => Some("a wait with no time limit"),
        _ => None,
    }
}

/// `adb shell` with no command after its own options: getopt `"+e:ntTx"` stops at the first
/// non-option or at `--`, and the remaining words joined with spaces (commandline.cpp:796-800) are
/// the command; an empty one is the interactive form (commandline.cpp:755, and `shell ''` gives
/// adbd an empty command, which it answers with a login shell, shell_service.cpp:387-389).
/// An option getopt rejects makes stock print its usage and exit, which is not unbounded.
fn shell_is_interactive(rest: &[String]) -> bool {
    matches!(shell_scan(rest), Some((_, true)))
}

/// `Some((forces_tty, command_is_empty))` for a `shell` argument list, `None` when getopt
/// rejects an option. `forces_tty` is `-t` / `-tt` among the options.
fn shell_scan(rest: &[String]) -> Option<(bool, bool)> {
    let mut i = 0;
    let mut tty = false;
    while let Some(a) = rest.get(i) {
        if a == "--" {
            i += 1;
            break;
        }
        let Some(cluster) = a.strip_prefix('-').filter(|c| !c.is_empty()) else {
            break;
        };
        for (k, ch) in cluster.char_indices() {
            match ch {
                't' => tty = true,
                'n' | 'T' | 'x' => {}
                'e' => {
                    // the value is the rest of this token, or the next token
                    if k + ch.len_utf8() == cluster.len() {
                        i += 1;
                    }
                    break;
                }
                _ => return None,
            }
        }
        i += 1;
    }
    Some((tty, rest.get(i..).unwrap_or(&[]).join(" ").is_empty()))
}

/// Plans `ADB2_TIMEOUT_MS` must not cut (only the explicit `--timeout` does): a person is in
/// front of them, or they follow something with no end. `stdin_tty` is whether stdin is a terminal.
/// - `shell` is interactive only on a terminal: with no command, or with `-t` / `-tt` (a pty is
///   allocated). Piped (`echo cmds | adb2 shell`) it ends with its input, so the variable bounds it.
/// - `wait-for-*` is NOT exempt: it ends on its own once the device arrives, and it is the wait an
///   agent most needs bounded.
/// - Everything else `--json` refuses as unbounded (following `logcat`, `track-*`, `pair` prompt,
///   `backup`, `raw`, `exec-out ''`) is exempt.
pub fn env_timeout_exempt(word: &str, rest: &[String], stdin_tty: bool) -> bool {
    match word {
        "shell" => stdin_tty && matches!(shell_scan(rest), Some((tty, empty)) if tty || empty),
        w if w.starts_with("wait-for-") => false,
        _ => refusal(word, rest).is_some(),
    }
}

/// A `logcat` run ends by itself when it only reads or sets something (`logcat.cpp` option table,
/// 655-683, getopt string `":cdDhLt:T:gG:sQf:r:n:v:b:BSpP:m:e:"`): `-d` dump, `-c` clear, `-g` buffer
/// size, `-G <size>` set it, `-S` statistics, `-L` last, `-t <n>` tail, `-p` / `-P <list>` prune,
/// `-h`; in clusters (`-dv time`, `-t5`) or long form. `-m <count>` alone does not end on a quiet
/// buffer, nor does `-T`. Values are consumed so that `-e -d` or `--regex -d` is not a dump.
fn logcat_is_bounded(rest: &[String]) -> bool {
    // short options that take a value (`t` and `G`, `P` are bounding anyway)
    const WITH_VALUE: &str = "TfrnvbmeGPt";
    const BOUNDING: &str = "dcgGSLtpPh?";
    // long options: bounding ones, and the ones that take a separate value
    const LONG_BOUNDING: [&str; 7] = [
        "clear",
        "buffer-size",
        "statistics",
        "last",
        "tail",
        "help",
        "prune",
    ];
    const LONG_WITH_VALUE: [&str; 13] = [
        "buffer",
        "file",
        "format",
        "grep",
        "head",
        "id",
        "max-count",
        "pid",
        "regex",
        "rotate-count",
        "rotate-kbytes",
        "tail",
        "uid",
    ];
    let mut i = 0;
    while let Some(a) = rest.get(i) {
        i += 1;
        if a == "--" {
            break;
        }
        if let Some(long) = a.strip_prefix("--") {
            let (name, has_value) = match long.split_once('=') {
                Some((n, _)) => (n, true),
                None => (long, false),
            };
            if LONG_BOUNDING.contains(&name) {
                return true;
            }
            if !has_value && LONG_WITH_VALUE.contains(&name) {
                i += 1;
            }
            continue;
        }
        let Some(cluster) = a.strip_prefix('-').filter(|c| !c.is_empty()) else {
            continue; // a filter spec such as `*:S`
        };
        for (k, ch) in cluster.char_indices() {
            if BOUNDING.contains(ch) {
                return true;
            }
            if WITH_VALUE.contains(ch) {
                if k + ch.len_utf8() == cluster.len() {
                    i += 1; // the value is the next token
                }
                break;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn env_timeout_exemptions() {
        // shell: interactive only on a terminal
        assert!(env_timeout_exempt("shell", &r(&[]), true));
        assert!(
            !env_timeout_exempt("shell", &r(&[]), false),
            "piped shell ends with its input"
        );
        assert!(env_timeout_exempt("shell", &r(&["-t", "top"]), true));
        assert!(env_timeout_exempt("shell", &r(&["-tt", "top"]), true));
        assert!(env_timeout_exempt("shell", &r(&["-nt", "top"]), true));
        assert!(!env_timeout_exempt("shell", &r(&["-t", "top"]), false));
        assert!(!env_timeout_exempt("shell", &r(&["ls"]), true));
        assert!(!env_timeout_exempt("shell", &r(&["-T", "ls"]), true));
        assert!(
            !env_timeout_exempt("shell", &r(&["ls", "-t"]), true),
            "-t after the command is the command's"
        );
        // waits are bounded by the variable
        assert!(!env_timeout_exempt("wait-for-device", &r(&[]), true));
        assert!(!env_timeout_exempt("wait-for-usb-device", &r(&[]), false));
        // streams are not
        assert!(env_timeout_exempt("logcat", &r(&[]), false));
        assert!(!env_timeout_exempt("logcat", &r(&["-d"]), false));
        assert!(env_timeout_exempt("track-devices", &r(&[]), false));
        assert!(!env_timeout_exempt("get-state", &r(&[]), true));
    }
}
