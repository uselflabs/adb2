//! `ADB2_INSTALL_INCREMENTAL=1` (#69): before stock runs `install`, its APK argument is swapped
//! for a staged link with the `.idsig` beside it, so stock can go incremental by its own default
//! (and streams by itself if that fails). `adb2_core::install_incremental` has the rules.
//!
//! What adb2 prints says what adb2 did, never what stock will do: stock reads any `.idsig` beside
//! the path it gets.
//!
//! Honoured under the name `adb` too, unlike `ADB2_JSON`: that is how Flutter reaches adb2.

use std::ffi::OsString;
use std::path::Path;
use std::time::Instant;

use adb2_core::install_incremental::{Reason, Signature, Staged, eligible, lookup_until, stage};

use crate::budget::Budget;
use crate::opts::Split;
use crate::route::Via;

const ENV: &str = "ADB2_INSTALL_INCREMENTAL";

/// Of what is left of `--timeout`, adb2's own wait and hashing may use one part in this many. The
/// rest is stock's, which needs more of it when it has to stream the whole APK.
const CHECK_SHARE: u32 = 4;

/// Stock does not go incremental by itself when this host variable reads as false
/// (`client/adb_install.cpp:378-386`, android-17.0.0_r2; the values are those of
/// `android::base::ParseBool`, system/libbase `parsebool.cpp`).
const STOCK_SWITCH: &str = "ADB_INSTALL_DEFAULT_INCREMENTAL";
const FALSE: [&str; 5] = ["0", "n", "no", "off", "false"];

#[derive(Default)]
pub struct Install {
    /// The argument in `split.args` now points into it, so it must outlive stock.
    pub staged: Option<Staged>,
    /// What to tell the user although the setting asked for the fast path.
    pub not_used: Option<String>,
    /// A signal that arrived while staging failed: an `exec` of stock would lose it.
    pub interrupted: Option<i32>,
}

pub fn prepare(split: &mut Split, budget: Option<Budget>) -> Install {
    let mut install = Install::default();
    // Order matters: without the setting nothing else here may touch a file or print.
    if std::env::var_os(ENV).is_none_or(|v| v != "1") || split.via == Via::Stock {
        return install;
    }
    let Some(at) = split.command.filter(|&i| split.args[i] == "install") else {
        return install;
    };
    // Stock reads the variable only when no flag picked the mode (`:378`), and an eligible
    // command line has no such flag. `eligible` reads no file.
    if std::env::var_os(STOCK_SWITCH).is_some_and(|v| FALSE.iter().any(|f| v == *f))
        && eligible(&split.args[at..]).is_ok()
    {
        install.not_used = Some(format!(
            "no .idsig added or verified: {STOCK_SWITCH} turns incremental off for stock"
        ));
        return install;
    }
    let until = budget.map(|b| check_until(Instant::now(), b.end()));
    install.not_used = match fast_path(&split.args[at..], until) {
        Ok(Some((apk, staged, mismatched))) => {
            split.args[at + apk] = staged.apk().as_os_str().to_owned();
            install.staged = Some(staged);
            mismatched
                .then(|| "left out the .idsig beside the APK: it does not match it".to_string())
        }
        Ok(None) => None,
        Err((reason, mismatched)) => {
            install.interrupted = crate::passthrough::restore_signals();
            let beside = if mismatched {
                "; the .idsig beside the APK does not match it and is still there"
            } else if unverified_idsig(&split.args[at..]) {
                " (an unverified .idsig is beside the APK)"
            } else {
                ""
            };
            Some(format!("no .idsig added or verified: {reason}{beside}"))
        }
    };
    install
}

/// When adb2's own check has to be over, given the end of the whole budget.
fn check_until(now: Instant, end: Instant) -> Instant {
    now + end.saturating_duration_since(now) / CHECK_SHARE
}

/// The staged APK, where its argument is in `args`, and whether a mismatched `.idsig` was left out.
type Swap = (usize, Staged, bool);

/// `None`: stock finds a verified `.idsig` beside the user's own path. An error also says whether
/// the `.idsig` beside the APK had been found not to match it.
fn fast_path(args: &[OsString], until: Option<Instant>) -> Result<Option<Swap>, (Reason, bool)> {
    let apk = eligible(args).map_err(|e| (e, false))?;
    let checked = lookup_until(Path::new(&args[apk]), until).map_err(|e| (e, false))?;
    let mismatched = match checked.signature {
        // Stock finds it by itself (`client/incremental.cpp:203`, android-17.0.0_r2). Staging
        // would only add a folder and a parent process, and put our path in stock's messages.
        Signature::Beside(_) => return Ok(None),
        // Staged without it: left beside the user's APK, stock would send it.
        Signature::BesideMismatch => true,
        Signature::Gradle { .. } => false,
    };
    // Before the folder exists: a signal from here on must not end adb2 with it still there.
    crate::passthrough::forward_signals();
    let staged = stage(&checked).map_err(|e| (e, mismatched))?;
    pause_for_test();
    staged.unchanged().map_err(|e| (e, mismatched))?;
    Ok(Some((apk, staged, mismatched)))
}

/// Whether some `.apk` among `args` has an `.idsig` beside it, which stock may read.
fn unverified_idsig(args: &[OsString]) -> bool {
    args.iter().skip(1).any(|a| {
        let apk = Path::new(a)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("apk"));
        let mut idsig = a.clone();
        idsig.push(".idsig");
        apk && std::fs::symlink_metadata(idsig).is_ok()
    })
}

/// Lets a test act while the staging folder exists and stock has not started: with
/// `ADB2_TEST_INSTALL_PAUSE=<dir>`, debug builds write `<dir>/staged` and wait for `<dir>/go`.
fn pause_for_test() {
    #[cfg(debug_assertions)]
    if let Some(dir) = std::env::var_os("ADB2_TEST_INSTALL_PAUSE") {
        let dir = Path::new(&dir);
        let _ = std::fs::write(dir.join("staged"), b"");
        let end = Instant::now() + std::time::Duration::from_secs(10);
        while !dir.join("go").exists() && Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_check_gets_a_quarter_of_what_is_left() {
        let now = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(check_until(now, now + ms(8_000)), now + ms(2_000));
        assert_eq!(check_until(now, now), now);
        assert_eq!(check_until(now + ms(5), now), now + ms(5));
    }
}
