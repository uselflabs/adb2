//! `adb2 info`: one device snapshot (model, sdk, abi, screen, battery, foreground activity, IME,
//! locale, uptime, free `/data`) from [`SECTIONS`], the stock recipe's commands.

use crate::helper::Section;

/// The recipe: `(section name, shell command)`. Stock runs each as `adb shell '<command>'`; the
/// fast path runs all of them in one shell call.
pub const SECTIONS: &[(&str, &str)] = &[
    ("model", "getprop ro.product.model"),
    ("sdk", "getprop ro.build.version.sdk"),
    ("release", "getprop ro.build.version.release"),
    ("abi", "getprop ro.product.cpu.abi"),
    ("locale_persist", "getprop persist.sys.locale"),
    ("locale_product", "getprop ro.product.locale"),
    ("wm_size", "wm size"),
    ("wm_density", "wm density"),
    ("battery", "dumpsys battery"),
    ("ime", "settings get secure default_input_method"),
    ("uptime", "cat /proc/uptime"),
    ("data_df", "df -k /data"),
    (
        "foreground",
        "dumpsys activity activities | grep ResumedActivity | head -2",
    ),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    pub width: u32,
    pub height: u32,
    pub density: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Battery {
    pub level: u32,
    /// `android.os.BatteryManager.BATTERY_STATUS_*` as `dumpsys battery` prints it.
    pub status: Option<u32>,
    /// AC, USB, wireless or dock powered.
    pub powered: bool,
}

/// Every field is `None` when its command failed or printed something unrecognised: a missing
/// piece never fails the whole snapshot.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Info {
    pub model: Option<String>,
    pub sdk: Option<u32>,
    pub release: Option<String>,
    pub abi: Option<String>,
    pub locale: Option<String>,
    pub screen: Option<Screen>,
    pub battery: Option<Battery>,
    pub foreground: Option<String>,
    pub ime: Option<String>,
    pub uptime_s: Option<f64>,
    pub data_free_kb: Option<u64>,
}

fn find<'a>(s: &'a [Section], name: &str) -> Option<&'a Section> {
    s.iter().find(|x| x.name == name && x.code == 0)
}

fn nonempty(s: &[Section], name: &str) -> Option<String> {
    let t = find(s, name)?.text();
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

/// `<label>: WxH` from the last matching line (`Override size` follows `Physical size` in
/// `Wm.java`, and is the one in effect).
fn dims(text: &str) -> Option<(u32, u32)> {
    let line = text
        .lines()
        .rev()
        .find(|l| l.starts_with("Override size:") || l.starts_with("Physical size:"))?;
    let (w, h) = line.split_once(':')?.1.trim().split_once('x')?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

fn density(text: &str) -> Option<u32> {
    let line = text
        .lines()
        .rev()
        .find(|l| l.starts_with("Override density:") || l.starts_with("Physical density:"))?;
    line.split_once(':')?.1.trim().parse().ok()
}

fn battery(text: &str) -> Option<Battery> {
    let field = |key: &str| {
        text.lines()
            .find_map(|l| l.trim().strip_prefix(key)?.strip_prefix(':'))
            .map(str::trim)
    };
    let level = field("level")?.parse().ok()?;
    let powered = [
        "AC powered",
        "USB powered",
        "Wireless powered",
        "Dock powered",
    ]
    .iter()
    .any(|k| field(k) == Some("true"));
    Some(Battery {
        level,
        status: field("status").and_then(|v| v.parse().ok()),
        powered,
    })
}

/// `pkg/.Activity` out of `... ActivityRecord{hash u0 pkg/.Activity t2}`.
pub fn foreground(text: &str) -> Option<String> {
    let rest = text
        .lines()
        .find_map(|l| l.split("ActivityRecord{").nth(1))?;
    // Samsung prints `pkg/.Act} t593}`: the component ends at whitespace or `}`.
    rest.split_whitespace()
        .find(|t| t.contains('/'))
        .map(|t| t.split('}').next().unwrap_or(t).to_owned())
}

/// Available KiB of the first data row of `df -k` (column 4).
pub fn free_kb(text: &str) -> Option<u64> {
    text.lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()
}

pub fn parse(s: &[Section]) -> Info {
    let locale = nonempty(s, "locale_persist").or_else(|| nonempty(s, "locale_product"));
    let size = find(s, "wm_size").and_then(|x| dims(&x.text()));
    Info {
        model: nonempty(s, "model"),
        sdk: nonempty(s, "sdk").and_then(|v| v.parse().ok()),
        release: nonempty(s, "release"),
        abi: nonempty(s, "abi"),
        locale,
        screen: size.map(|(width, height)| Screen {
            width,
            height,
            density: find(s, "wm_density").and_then(|x| density(&x.text())),
        }),
        battery: find(s, "battery").and_then(|x| battery(&x.text())),
        foreground: find(s, "foreground").and_then(|x| foreground(&x.text())),
        ime: nonempty(s, "ime").filter(|v| v != "null"),
        uptime_s: nonempty(s, "uptime").and_then(|v| v.split_whitespace().next()?.parse().ok()),
        data_free_kb: find(s, "data_df").and_then(|x| free_kb(&x.text())),
    }
}
