//! `ADB2_INSTALL_INCREMENTAL=1` (#69): before stock runs `install`, its APK argument is swapped
//! for a staged link with the `.idsig` beside it, so stock goes incremental by its own default
//! (and streams by itself if that fails). `adb2_core::install_incremental` has the rules.
//!
//! Honoured under the name `adb` too, unlike `ADB2_JSON`: that is how Flutter reaches adb2.

use std::path::Path;

use adb2_core::install_incremental::{Reason, Signature, Staged, eligible, lookup, stage};

use crate::opts::Split;
use crate::route::Via;

const ENV: &str = "ADB2_INSTALL_INCREMENTAL";

#[derive(Default)]
pub struct Install {
    /// The argument in `split.args` now points into it, so it must outlive stock.
    pub staged: Option<Staged>,
    /// Why stock does not get a verified `.idsig` from us although the setting asked for it.
    pub not_used: Option<String>,
    /// A signal that arrived while staging failed: an `exec` of stock would lose it.
    pub interrupted: Option<i32>,
}

pub fn prepare(split: &mut Split) -> Install {
    let mut install = Install::default();
    // Order matters: without the setting nothing else here may touch a file or print.
    if std::env::var_os(ENV).is_none_or(|v| v != "1") || split.via == Via::Stock {
        return install;
    }
    let Some(at) = split.command.filter(|&i| split.args[i] == "install") else {
        return install;
    };
    let why = match fast_path(&split.args[at..]) {
        Ok(Some((apk, staged, why))) => {
            split.args[at + apk] = staged.apk().as_os_str().to_owned();
            install.staged = Some(staged);
            why.map(str::to_owned)
        }
        Ok(None) => None,
        Err(reason) => {
            install.interrupted = crate::passthrough::signal_received();
            Some(reason.to_string())
        }
    };
    install.not_used = why.map(|w| format!("incremental install not used: {w}"));
    install
}

/// The staged APK, where its argument is in `args`, and why it goes without a signature if it does.
type Swap = (usize, Staged, Option<&'static str>);

/// `None`: stock already does the right thing with the user's own path.
fn fast_path(args: &[std::ffi::OsString]) -> Result<Option<Swap>, Reason> {
    let apk = eligible(args)?;
    let checked = lookup(Path::new(&args[apk]))?;
    let why = match checked.signature {
        // Stock finds it by itself (`client/incremental.cpp:203`, android-17.0.0_r2). Staging
        // would only add a folder and a parent process, and put our path in stock's messages.
        Signature::Beside(_) => return Ok(None),
        // Staged without it: left beside the user's APK, stock would send it.
        Signature::BesideMismatch => Some("the .idsig beside the APK does not match it"),
        Signature::Gradle { .. } => None,
    };
    crate::passthrough::forward_signals();
    let staged = stage(&checked)?;
    staged.unchanged()?;
    Ok(Some((apk, staged, why)))
}
