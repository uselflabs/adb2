//! Quoting for the device shell, as stock adb does it.

/// Single-quote `s` for the device shell, replacing each embedded `'` with `'\''`
/// (`escape_arg`, `adb_utils.cpp:79-98` at android-17.0.0_r2).
pub fn escape_arg(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    out.push_str(&s.replace('\'', "'\\''"));
    out.push('\'');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_arg_single_quotes_and_replaces_embedded_quote() {
        // adb_utils.cpp:79-98 (the comment there documents `'` -> `'\''`)
        assert_eq!(escape_arg("plain"), "'plain'");
        assert_eq!(escape_arg("it's"), "'it'\\''s'");
        assert_eq!(escape_arg("''"), "''\\'''\\'''");
        assert_eq!(escape_arg(""), "''");
        assert_eq!(escape_arg("a b; rm -rf x"), "'a b; rm -rf x'");
    }
}
