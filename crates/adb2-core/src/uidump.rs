//! The stock recipe for a UI dump: `uiautomator dump <file>`, then `cat` the file. Written down
//! because stock's own behaviour is a trap (measured on an Android 17 emulator, 2026-12-21,
//! `tests/fixtures/ui/stock-dump/idle-error`): when the screen never goes idle it prints
//! `ERROR: could not get idle state.`, **exits 0** and leaves the previous contents of the file in
//! place. `dump && cat` would then return a stale tree. This recipe removes the file first, names
//! it per call, and trusts neither the exit code nor the file: the error text, the exit status and
//! the file's own header all have to say success.

use crate::helper::Section;

/// Why the recipe produced no dump.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecipeError {
    /// `ERROR: could not get idle state.`: the screen kept emitting events for the 10 s limit.
    NotIdle,
    /// `ERROR: null root node returned by UiTestAutomationBridge.` (`DumpCommand.java`,
    /// android-17.0.0_r2): the helper route's `no_root`.
    NoRoot,
    /// `uiautomator` was killed (137): measured while another client owns the UiAutomation slot.
    SlotBusy(i32),
    Failed(String),
}

impl std::fmt::Display for RecipeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RecipeError::NoRoot => write!(f, "the active window has no root node"),
            RecipeError::NotIdle => {
                write!(f, "could not get idle state (the screen never went idle)")
            }
            RecipeError::SlotBusy(c) => write!(
                f,
                "uiautomator was killed (exit {c}): another client holds the UiAutomation slot (adb2's own UI helper does too while it is live: `adb2 ui release` frees it)"
            ),
            RecipeError::Failed(m) => write!(f, "{m}"),
        }
    }
}

/// The two named commands, as one shell script (see [`crate::helper::script`]).
pub fn recipe_script(sentinel: &str) -> String {
    const FILE: &str = "/data/local/tmp/adb2-ui-$$.xml";
    let dump = format!("umask 077; rm -f {FILE}; uiautomator dump {FILE} 2>&1");
    let xml = format!("cat {FILE}; rc=$?; rm -f {FILE}; exit $rc");
    crate::helper::script(sentinel, &[("dump", &dump), ("xml", &xml)])
}

pub const SECTION_NAMES: [&str; 2] = ["dump", "xml"];

/// A dump cut short is not the tree. The dumper logs a failed write and `uiautomator` still exits 0
/// (`frameworks/base/cmds/uiautomator/library/core-src/com/android/uiautomator/core/AccessibilityNodeInfoDumper.java:99-103`,
/// android-17.0.0_r2), on the stock recipe and in the helper (which reads the same file back), so
/// both routes ask this. Whole means it ends with the closing `</hierarchy>`, or it is a
/// self-closed hierarchy with no node (a tail of `/>` after nodes is just a cut between two of them).
pub fn is_whole(xml: &[u8]) -> bool {
    let tail = xml.trim_ascii_end();
    let empty_hierarchy = tail.ends_with(b"/>") && !tail.windows(5).any(|w| w == b"<node");
    tail.ends_with(b"</hierarchy>") || empty_hierarchy
}

/// The dump's bytes (the file, exactly), or why there is none.
pub fn parse_recipe(sections: &[Section]) -> Result<Vec<u8>, RecipeError> {
    let [dump, xml] = sections else {
        return Err(RecipeError::Failed("the recipe printed no sections".into()));
    };
    let said = dump.text();
    if said
        .lines()
        .any(|l| l.starts_with("ERROR: could not get idle state"))
    {
        return Err(RecipeError::NotIdle);
    }
    if said.lines().any(|l| l.starts_with("ERROR: null root node")) {
        return Err(RecipeError::NoRoot);
    }
    if dump.code == 137 {
        return Err(RecipeError::SlotBusy(137));
    }
    if dump.code != 0 {
        return Err(RecipeError::Failed(format!(
            "uiautomator dump exited {}: {}",
            dump.code,
            said.trim()
        )));
    }
    if said.lines().any(|l| l.starts_with("ERROR")) {
        return Err(RecipeError::Failed(said.trim().to_owned()));
    }
    if xml.code != 0 || !xml.stdout.starts_with(b"<?xml") {
        return Err(RecipeError::Failed(format!(
            "uiautomator dump wrote no usable file (cat exited {}): {}",
            xml.code,
            said.trim()
        )));
    }
    if !is_whole(&xml.stdout) {
        return Err(RecipeError::Failed(
            "uiautomator dump wrote a cut file (no closing </hierarchy>)".into(),
        ));
    }
    Ok(xml.stdout.clone())
}
