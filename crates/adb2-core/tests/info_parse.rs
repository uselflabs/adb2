//! `info`: section outputs -> typed fields. The inputs are raw outputs of stock `adb shell` on an
//! arm64 emulator (Android 17, `tests/fixtures/info/`, captured 2026-12-21 with stock adb 1.0.41),
//! so the parser is checked against what the device really prints, not against our own recipe.

use adb2_core::helper::Section;
use adb2_core::info::{self, Battery, Screen};

fn fx(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/info/{name}.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap_or_else(|e| panic!("fixture {name}: {e}"))
}

fn section(name: &str) -> Section {
    Section {
        name: name.into(),
        stdout: fx(name),
        code: 0,
    }
}

fn all() -> Vec<Section> {
    info::SECTIONS.iter().map(|(n, _)| section(n)).collect()
}

#[test]
fn emulator_captures_parse_into_every_field() {
    let i = info::parse(&all());
    assert_eq!(i.model.as_deref(), Some("sdk_gphone64_arm64"));
    assert_eq!(i.sdk, Some(37));
    assert_eq!(i.release.as_deref(), Some("17"));
    assert_eq!(i.abi.as_deref(), Some("arm64-v8a"));
    // persist.sys.locale is empty on this image: ro.product.locale answers
    assert_eq!(i.locale.as_deref(), Some("en-US"));
    assert_eq!(
        i.screen,
        Some(Screen {
            width: 1080,
            height: 2424,
            density: Some(420)
        })
    );
    assert_eq!(
        i.battery,
        Some(Battery {
            level: 100,
            status: Some(2),
            powered: true
        })
    );
    assert_eq!(
        i.foreground.as_deref(),
        Some("com.google.android.apps.nexuslauncher/.NexusLauncherActivity")
    );
    assert_eq!(
        i.ime.as_deref(),
        Some("com.google.android.inputmethod.latin/com.android.inputmethod.latin.LatinIME")
    );
    assert_eq!(i.uptime_s, Some(139.57));
    // `df -k /data`: Available column of the data row
    assert_eq!(i.data_free_kb, Some(4044536));
}

#[test]
fn failed_or_unreadable_sections_become_none_not_an_error() {
    let broken: Vec<Section> = info::SECTIONS
        .iter()
        .map(|(n, _)| Section {
            name: (*n).into(),
            stdout: b"Exception occurred while executing 'x':\n".to_vec(),
            code: 255,
        })
        .collect();
    assert_eq!(info::parse(&broken), info::Info::default());
    // exit 0 but not the expected shape: still None
    let garbled: Vec<Section> = info::SECTIONS
        .iter()
        .map(|(n, _)| Section {
            name: (*n).into(),
            stdout: b"???\n".to_vec(),
            code: 0,
        })
        .collect();
    let i = info::parse(&garbled);
    assert_eq!(
        (i.sdk, i.screen, i.battery, i.uptime_s),
        (None, None, None, None)
    );
    assert_eq!((i.foreground, i.data_free_kb), (None, None));
}

#[test]
fn size_override_wins_over_physical() {
    // two lines, in this order: Wm.java printSize (frameworks/base/cmds/wm/src/com/android/commands/wm/Wm.java)
    let mut s = all();
    for x in &mut s {
        if x.name == "wm_size" {
            x.stdout = b"Physical size: 1080x2424\nOverride size: 720x1280\n".to_vec();
        }
        if x.name == "wm_density" {
            x.stdout = b"Physical density: 420\nOverride density: 280\n".to_vec();
        }
    }
    let sc = info::parse(&s).screen.unwrap();
    assert_eq!((sc.width, sc.height, sc.density), (720, 1280, Some(280)));
}

fn fg(name: &str) -> Option<String> {
    let s = Section {
        name: "foreground".into(),
        stdout: fx(name),
        code: 0,
    };
    info::parse(&[s]).foreground
}

#[test]
fn foreground_component_stops_at_closing_brace_on_samsung() {
    // Raw stock capture, SM-A325F Android 13: the component is followed by `}` with no space.
    assert_eq!(
        fg("foreground-samsung-a13").as_deref(),
        Some("com.sec.android.app.launcher/.activities.LauncherActivity")
    );
}

#[test]
fn foreground_aosp_finishing_record_format() {
    // ActivityRecord.toString (AOSP android-17.0.0_r2, ActivityRecord.java:9626-9638) appends
    // " t<taskId>", " f" and " isRemovalRequested" before the closing brace.
    assert_eq!(
        fg("foreground-aosp-finishing").as_deref(),
        Some("com.example.app/.MainActivity")
    );
}
