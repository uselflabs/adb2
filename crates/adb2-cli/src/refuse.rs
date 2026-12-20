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
/// non-option or at `--`, and an empty remainder is the interactive form (commandline.cpp:755).
/// An option getopt rejects makes stock print its usage and exit, which is not unbounded.
fn shell_is_interactive(rest: &[String]) -> bool {
    let mut i = 0;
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
                'n' | 't' | 'T' | 'x' => {}
                'e' => {
                    // the value is the rest of this token, or the next token
                    if k + ch.len_utf8() == cluster.len() {
                        i += 1;
                    }
                    break;
                }
                _ => return false,
            }
        }
        i += 1;
    }
    i >= rest.len()
}

/// A `logcat` run ends by itself with `-d` (dump), `-c` (clear), `-g` (buffer size), `-S`
/// (statistics), `-L` (last), `-t <count>` (tail) or `-h`, in short clusters (`-dv time`, `-t5`) or
/// long form. `-m <count>` alone does not: on a quiet buffer it waits.
fn logcat_is_bounded(rest: &[String]) -> bool {
    // short options of Android's logcat that take a value
    const WITH_VALUE: &str = "bfrnvmePTG";
    let mut i = 0;
    while let Some(a) = rest.get(i) {
        i += 1;
        if a == "--" {
            break;
        }
        if let Some(long) = a.strip_prefix("--") {
            let name = long.split('=').next().unwrap_or("");
            if [
                "dump",
                "clear",
                "buffer-size",
                "statistics",
                "last",
                "tail",
                "help",
            ]
            .contains(&name)
            {
                return true;
            }
            continue;
        }
        let Some(cluster) = a.strip_prefix('-').filter(|c| !c.is_empty()) else {
            continue; // a filter spec such as `*:S`
        };
        for (k, ch) in cluster.char_indices() {
            if "dcgSLth?".contains(ch) {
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
