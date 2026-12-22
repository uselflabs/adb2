//! Commands `--json` refuses: they do not end on their own, or wait for a human, so they cannot
//! produce one envelope (ADR-0003, `docs/agents/cli-contract.md`). Parsing follows stock's:
//! `adb_shell` uses getopt `"+e:ntTx"` (`client/commandline.cpp:703-770`), and `logcat` runs on the
//! device with Android's own getopt-style options.

/// `Some(reason)` when `word rest...` must be refused.
pub fn refusal(word: &str, rest: &[String]) -> Option<&'static str> {
    refusal_with(
        word,
        rest,
        std::io::IsTerminal::is_terminal(&std::io::stdin()),
    )
}

/// [`refusal`] with stdin's terminal-ness given: it decides whether `shell -xTt` is a local error.
pub fn refusal_with(word: &str, rest: &[String], stdin_tty: bool) -> Option<&'static str> {
    match word {
        "shell" => shell_is_interactive(rest, stdin_tty).then_some("an interactive shell"),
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
fn shell_is_interactive(rest: &[String], stdin_tty: bool) -> bool {
    matches!(
        shell_scan(rest, stdin_tty),
        Some(ShellOpts { empty: true, .. })
    )
}

/// An argument as text whose BYTE length is the raw one: each byte of invalid UTF-8 becomes one
/// `\x01`, where `to_string_lossy` would make a 3-byte U+FFFD. Stock measures the `-e` value with
/// `strlen`, so a lone `0xff` is a valid one-byte escape. Only for parsing and classifying: the one
/// parsed value that goes on is the `-s` selector (the uipass probe sends it to the adb server and
/// keys the marker with it), so a non-UTF-8 serial is not the device it names; the passthrough never
/// serves an exact form then (`non_utf8`) and the native routes read the raw arguments themselves.
pub fn byte_exact(a: &std::ffi::OsStr) -> String {
    let mut out = String::new();
    for chunk in a.as_encoded_bytes().utf8_chunks() {
        out.push_str(chunk.valid());
        out.extend(std::iter::repeat_n('\x01', chunk.invalid().len()));
    }
    out
}

/// What stock's `adb shell <rest>` does with its own arguments.
#[derive(Debug, PartialEq, Eq)]
pub enum Session {
    /// getopt, the `-e` check or the `-x` pty check fails (`-x` then `-T`, or `-x` then a single
    /// `-t` with no terminal on stdin): stock exits locally and nothing reaches the device.
    Rejected,
    /// No command and stdin left open: a login shell, or whatever arrives on stdin.
    Stdin,
    /// A command, or `-n` (stdin closed, so nothing is read).
    Command,
}

pub fn shell_session(rest: &[&str]) -> Session {
    shell_session_with(rest, std::io::IsTerminal::is_terminal(&std::io::stdin()))
}

/// [`shell_session`] with stdin's terminal-ness given, for tests and for callers that know it.
pub fn shell_session_with(rest: &[&str], stdin_tty: bool) -> Session {
    let owned: Vec<String> = rest.iter().map(|a| (*a).to_owned()).collect();
    match shell_scan(&owned, stdin_tty) {
        None => Session::Rejected,
        Some(ShellOpts {
            empty: true,
            stdin_closed: false,
            ..
        }) => Session::Stdin,
        Some(_) => Session::Command,
    }
}

/// How stock's `-t` / `-T` / `-x` options leave the pty choice (`adb_shell`, `PtyAllocationMode`,
/// `client/commandline.cpp:704-760` at android-17.0.0_r2).
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Pty {
    Auto,
    No,
    Yes,
    Definitely,
}

struct ShellOpts {
    pty: Pty,
    /// `-n` closed stdin (`close_stdin`, :730), so it is no terminal any more.
    stdin_closed: bool,
    /// No command words: the interactive form.
    empty: bool,
}

/// Parse a `shell` argument list the way stock does, `None` when stock exits locally: getopt
/// rejects an option, the `-e` value is bad, or `-x` ends in raw mode (`-xT`, or `-xTt` while
/// `stdin_tty` is false: the pty check reads stdin, so the answer depends on it).
/// `-t` is cumulative (`Yes`, then `Definitely`), `-T` sets `No`, `-x` sets `Definitely`; the last
/// one wins; the device is assumed to speak the shell protocol (a modern adbd).
fn shell_scan(rest: &[String], stdin_tty: bool) -> Option<ShellOpts> {
    let mut i = 0;
    let (mut pty, mut stdin_closed, mut x_seen) = (Pty::Auto, false, false);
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
                't' => {
                    pty = if pty >= Pty::Yes {
                        Pty::Definitely
                    } else {
                        Pty::Yes
                    }
                }
                'T' => pty = Pty::No,
                'x' => {
                    pty = Pty::Definitely;
                    x_seen = true;
                }
                'n' => stdin_closed = true,
                'e' => {
                    // the value is the rest of this token, or the next token; stock accepts one
                    // byte or `none` (`strlen(optarg) == 1`, `client/commandline.cpp:723-725`,
                    // android-17.0.0_r2: RAW bytes, see [`byte_exact`]) and a missing value is
                    // getopt's error
                    let rest_of_token = &cluster[k + ch.len_utf8()..];
                    let value = if rest_of_token.is_empty() {
                        i += 1;
                        rest.get(i)?
                    } else {
                        rest_of_token
                    };
                    if value.len() != 1 && value != "none" {
                        return None;
                    }
                    break;
                }
                _ => return None,
            }
        }
        i += 1;
    }
    // `-x` turns off the shell protocol, and without it there is no raw mode (`client/commandline.cpp:782`,
    // android-17.0.0_r2): a later `-T` ends in "error: -x only supports allocating a pty", rc 1
    // (`:783-788`, same tag). `-Tx` is fine, because `-x` undoes the `-T`. A single `-t` after
    // `-xT` is the same unless stdin is a terminal (`:767-775`: it stays a pty only then; `-n`
    // closed stdin first, `:730`), so `-xTt` depends on stdin; `-xTtt` never does.
    let no_terminal = !stdin_tty || stdin_closed;
    if x_seen && (pty == Pty::No || (pty == Pty::Yes && no_terminal)) {
        return None;
    }
    Some(ShellOpts {
        pty,
        stdin_closed,
        empty: rest.get(i..).unwrap_or(&[]).join(" ").is_empty(),
    })
}

/// True when stock's `shell` allocates a remote pty and puts the local terminal in raw mode
/// (`RemoteShell`'s `raw_stdin`, `commandline.cpp:636-660`), with stdin a terminal: an interactive
/// session. Mirrors `adb_shell` (`:744-760`): `-T` never; `-x` and `-tt` always; a single `-t` only
/// if stdin is a terminal; with none of them, a pty only for a terminal and no command. `-n` closes
/// stdin first, so then there is no terminal.
pub fn shell_puts_tty_raw(rest: &[String], stdin_tty: bool) -> bool {
    let Some(o) = shell_scan(rest, stdin_tty) else {
        return false;
    };
    let tty = stdin_tty && !o.stdin_closed;
    tty && match o.pty {
        Pty::No => false,
        Pty::Auto => o.empty,
        Pty::Yes | Pty::Definitely => true,
    }
}

/// Plans `ADB2_TIMEOUT_MS` must not cut (only the explicit `--timeout` does): a person is in
/// front of them, or they follow something with no end. `stdin_tty` is whether stdin is a terminal.
/// - `shell` is interactive when stock gives it a pty on a terminal ([`shell_puts_tty_raw`]): no
///   command, `-t`, `-tt`, `-x` as stock's pty logic decides. Piped (`echo cmds | adb2 shell`) it ends
///   with its input, so the variable bounds it.
/// - `wait-for-*` is NOT exempt: it ends on its own once the device arrives, and it is the wait an
///   agent most needs bounded.
/// - Everything else `--json` refuses as unbounded (following `logcat`, `track-*`, `pair` prompt,
///   `backup`, `raw`, `exec-out ''`) is exempt.
pub fn env_timeout_exempt(word: &str, rest: &[String], stdin_tty: bool) -> bool {
    match word {
        "shell" => shell_puts_tty_raw(rest, stdin_tty),
        w if w.starts_with("wait-for-") => false,
        _ => refusal_with(word, rest, stdin_tty).is_some(),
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
    #[cfg(unix)]
    #[test]
    fn a_one_byte_non_utf8_escape_is_valid_like_in_stock() {
        use std::os::unix::ffi::OsStringExt;
        let v = std::ffi::OsString::from_vec(vec![0xff]);
        let rest = vec!["-e".to_owned(), byte_exact(&v)];
        let r: Vec<&str> = rest.iter().map(String::as_str).collect();
        assert_eq!(shell_session(&r), Session::Stdin);
        assert!(
            refusal("shell", &rest).is_some(),
            "--json refuses it as interactive"
        );
        assert!(shell_puts_tty_raw(&rest, true));
        assert!(env_timeout_exempt("shell", &rest, true));
        // two invalid bytes are two bytes: rejected
        let two = std::ffi::OsString::from_vec(vec![0xff, 0xfe]);
        assert_eq!(shell_session(&["-e", &byte_exact(&two)]), Session::Rejected);
    }

    #[test]
    fn x_then_t_after_big_t_is_rejected_when_stdin_is_not_a_terminal() {
        // `-x` makes the shell protocol unavailable; a single `-t` does not force a pty without a
        // terminal on stdin, so stock falls to raw mode and exits "-x only supports allocating a
        // pty", rc 1 (`client/commandline.cpp:767-775` and `:783-788`, android-17.0.0_r2)
        for args in [&["-xTt"][..], &["-x", "-T", "-t"], &["-xT", "-t"]] {
            assert_eq!(
                shell_session_with(args, false),
                Session::Rejected,
                "{args:?}"
            );
            assert_eq!(shell_session_with(args, true), Session::Stdin, "{args:?}");
            let owned = r(args);
            assert!(refusal_with("shell", &owned, true).is_some(), "{args:?}");
            assert!(refusal_with("shell", &owned, false).is_none(), "{args:?}");
        }
        // two `-t` force the pty either way; `-n` closes stdin, so it is no terminal
        assert_eq!(shell_session_with(&["-xTtt"], false), Session::Stdin);
        assert_eq!(shell_session_with(&["-xTt", "-n"], true), Session::Rejected);
        assert_eq!(shell_session_with(&["-nxTt"], true), Session::Rejected);
        // `-x` alone and `-xt` are a pty ("Definitely"), and `-Tx` undoes the `-T`
        assert_eq!(shell_session_with(&["-x"], false), Session::Stdin);
        assert_eq!(shell_session_with(&["-xt"], false), Session::Stdin);
        assert_eq!(shell_session_with(&["-Txt"], false), Session::Stdin);
        // `-xT` is rejected whatever stdin is
        assert_eq!(shell_session_with(&["-xT"], true), Session::Rejected);
    }

    #[test]
    fn x_then_big_t_is_rejected_locally_and_the_other_order_is_not() {
        // `-x` turns off the shell protocol, and without it there is no raw mode
        // (`client/commandline.cpp:782-788`, android-17.0.0_r2)
        assert_eq!(shell_session(&["-xT"]), Session::Rejected);
        assert_eq!(shell_session(&["-x", "-T"]), Session::Rejected);
        assert_eq!(shell_session(&["-Tx"]), Session::Stdin);
        assert_eq!(shell_session(&["-xTx"]), Session::Stdin);
    }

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
        assert!(
            !env_timeout_exempt("shell", &r(&["-nt", "top"]), true),
            "-n closes stdin, a single -t then finds no terminal (commandline.cpp:730, :767-775)"
        );
        assert!(env_timeout_exempt("shell", &r(&["-x", "top"]), true));
        assert!(!env_timeout_exempt("shell", &r(&["-tT", "top"]), true));
        assert!(
            env_timeout_exempt("shell", &r(&["-Tt", "top"]), true),
            "last wins"
        );
        assert!(env_timeout_exempt("shell", &r(&["-t", "-t", "top"]), true));
        assert!(
            !env_timeout_exempt("shell", &r(&["-T"]), true),
            "-T: raw, no pty"
        );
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
