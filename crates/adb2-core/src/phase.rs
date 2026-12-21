//! Phase timestamps for one fresh process, off unless `ADB2_PHASE_LOG` names a file (#73 slice 3:
//! where the time of a one-shot `ui dump` goes). Each mark appends `<name> <unix ns>` to that
//! file; `bench/probes/ui-find/phases.py` turns the marks into per-phase medians. The check is one
//! cached environment read, so an unset variable costs a load and a branch per mark.

use std::io::Write;
use std::sync::OnceLock;

fn target() -> &'static Option<std::path::PathBuf> {
    static T: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    T.get_or_init(|| {
        std::env::var_os("ADB2_PHASE_LOG")
            .filter(|v| !v.is_empty())
            .map(Into::into)
    })
}

/// Record that `name` happened now.
pub fn mark(name: &str) {
    let Some(path) = target() else { return };
    let ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{name} {ns}");
    }
}
