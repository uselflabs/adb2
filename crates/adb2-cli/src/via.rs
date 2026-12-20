//! `ADB2_VIA_LOG=<file>`: append one line per invocation saying who served it, `native` or
//! `stock-adb`, so a benchmark can tell whether a ratio measured adb2 or stock. Best effort: the
//! file is opened (append only) just when the variable is set, and write errors are ignored.

use std::io::Write;

pub fn note(kind: &str) {
    let Some(path) = std::env::var_os("ADB2_VIA_LOG") else {
        return;
    };
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
    {
        let _ = f.write_all(format!("{kind}\n").as_bytes());
    }
}
