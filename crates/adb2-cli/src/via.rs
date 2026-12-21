//! `ADB2_VIA_LOG=<file>`: append one line per invocation saying who served it, `native` or
//! `stock-adb`, so a benchmark can tell whether a ratio measured adb2 or stock. Two more lines
//! belong to `uiautomator` through `shell` / `exec-out` (`uipass.rs`): `ui-helper` (our UI helper
//! served the dump, nothing else ran) and `ui-release` (our UiAutomation slot was released first;
//! the line of the route that then ran follows it). Best effort: the file is opened (append only)
//! just when the variable is set, and write errors are ignored.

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
