//! `exec:` service string, built the way stock `adb exec-out` builds it.

/// Single-quote `s` for the device shell, replacing each embedded `'` with `'\''`
/// (`escape_arg`, `adb_utils.cpp:79-98` at android-17.0.0_r2).
pub fn escape_arg(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    out.push_str(&s.replace('\'', "'\\''"));
    out.push('\'');
    out
}

/// `exec:<argv[1]> <escaped argv[2]> ...`: the first word is sent verbatim, every later one is
/// quoted (`client/commandline.cpp:1815-1821`). `args` must not be empty.
pub fn exec_service(args: &[&str]) -> String {
    let mut cmd = String::from("exec:");
    cmd.push_str(args[0]);
    for a in &args[1..] {
        cmd.push(' ');
        cmd.push_str(&escape_arg(a));
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    // Captured from stock adb 1.0.41 (bench/probes/captures/e/conn2.c2s) for
    // `adb -s emulator-5574 exec-out echo 'a b' "c'd"`: `host:tport:serial:emulator-5574` (0x1f
    // bytes) followed by the service request.
    const CAPTURE_E_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/e/conn2.c2s");

    #[test]
    fn exec_service_matches_the_stock_capture() {
        let tport = b"001fhost:tport:serial:emulator-5574";
        let service = &CAPTURE_E_C2S[tport.len()..];
        assert_eq!(&CAPTURE_E_C2S[..tport.len()], tport);
        let got = exec_service(&["echo", "a b", "c'd"]);
        assert_eq!(format!("{:04x}{got}", got.len()).as_bytes(), service);
    }

    #[test]
    fn first_argument_is_verbatim_the_rest_are_quoted() {
        // client/commandline.cpp:1815-1821: `cmd += argv[1]`, then `" " + escape_arg(arg)`.
        assert_eq!(exec_service(&["a b"]), "exec:a b");
        assert_eq!(exec_service(&["ls", "-l"]), "exec:ls '-l'");
        assert_eq!(exec_service(&["x", ""]), "exec:x ''");
    }

    #[test]
    fn escape_arg_single_quotes_and_replaces_embedded_quote() {
        // adb_utils.cpp:79-98 (the comment there documents `'` -> `'\''`)
        assert_eq!(escape_arg("plain"), "'plain'");
        assert_eq!(escape_arg("it's"), "'it'\\''s'");
        assert_eq!(escape_arg("''"), "''\\'''\\'''");
        assert_eq!(escape_arg(""), "''");
    }
}
