//! The shared wait frame (#35): probes, the verdict function and the device loop. Fixtures are
//! captures from an Android 17 emulator and a Samsung A04 (Android 14), see
//! `docs/research/wait/emulator-probe.txt` and `probe-pr2-a04.txt`, except
//! `a04/keyguard_locked.txt`: the A04 keyguard line with `false` changed to `true` (the A04 was
//! unlocked and some tests need a showing keyguard). Short literals written inline in a test are
//! hand-written stand-ins unless a comment says otherwise.
use adb2_core::helper::Section;
use adb2_core::wait::{Kind, Val};

fn fixture(p: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/wait/{p}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn sec(name: &str, out: &[u8], code: i32) -> Section {
    Section {
        name: name.into(),
        stdout: out.to_vec(),
        code,
    }
}

#[test]
fn boot_is_done_only_when_the_property_reads_one() {
    // `getprop` prints the value and a newline; a prop not yet set prints just a newline.
    // The fixture is the emulator's real answer after boot; `1\r` is what a CRLF shell would give.
    let real = fixture("emulator/boot_1.txt");
    assert_eq!(real, b"1\n");
    for (out, done) in [
        (&b""[..], false),
        (b"\n", false),
        (b"0\n", false),
        (b"11\n", false),
        (&real[..], true),
        (b"1\r\n", true),
        (b"1", true),
    ] {
        let o = Kind::Boot.evaluate(&[sec("boot", out, 0)]).unwrap();
        assert_eq!(o.done, done, "{out:?}");
        assert_eq!(
            o.fields,
            vec![("boot_completed", Val::Bool(done))],
            "{out:?}"
        );
    }
}

#[test]
fn a_failed_getprop_is_not_done_and_not_an_error() {
    // no `getprop` binary output at all while the device is still starting: keep waiting
    let o = Kind::Boot.evaluate(&[sec("boot", b"", 1)]).unwrap();
    assert!(!o.done);
}

// ---- the device loop and the watcher ----

const S: &str = "@@t-1@@";

#[test]
fn loop_script_text_is_pinned() {
    // one round is exactly `helper::script`'s text; the loop counter and the sleep wrap it
    let got = adb2_core::wait::loop_script(S, &[("boot", "getprop sys.boot_completed")], 3, 250);
    assert_eq!(
        got,
        "i=0; while [ $i -lt 3 ]; do echo '@@t-1@@ B boot'; ( getprop sys.boot_completed\n) 2>/dev/null; c=$?; echo; echo \"@@t-1@@ E boot $c\"; i=$((i+1)); sleep 0.250; done"
    );
    // whole seconds and sub-50 ms values print as a decimal the device's sleep accepts
    let got = adb2_core::wait::loop_script(S, &[("a", "true")], 1, 2000);
    assert!(got.ends_with("sleep 2.000; done"), "{got}");
}

#[test]
fn rounds_cover_the_timeout_plus_one() {
    use adb2_core::wait::rounds_for;
    assert_eq!(rounds_for(1000, 250), 5);
    assert_eq!(rounds_for(1001, 250), 6);
    assert_eq!(rounds_for(180_000, 250), 721);
    assert_eq!(rounds_for(0, 250), 1);
}

fn round(out: &str) -> Vec<u8> {
    format!("{S} B boot\n{out}\n{S} E boot 0\n").into_bytes()
}

/// Verdicts of the native stream at any chunking equal those of the stock rounds, one by one.
#[test]
fn the_watcher_gives_the_stock_verdict_at_every_chunking() {
    use adb2_core::helper::parse_sections;
    use adb2_core::wait::Watcher;
    use std::io::Write;
    let stream: Vec<u8> = ["", "0", "0", "1", "9"]
        .iter()
        .flat_map(|o| round(o))
        .collect();
    // stock: the same rounds, each parsed alone
    let mut stock = None;
    for (i, o) in ["", "0", "0", "1", "9"].iter().enumerate() {
        let secs = parse_sections(S, &round(o), &["boot"]).unwrap();
        let obs = Kind::Boot.evaluate(&secs).unwrap();
        if obs.done {
            stock = Some((i + 1, obs));
            break;
        }
    }
    let (want_round, want) = stock.unwrap();
    assert_eq!(want_round, 4);
    let mut lcg = 12345u64;
    for size in [1usize, 2, 3, 5, 7, 64, 1 << 20, 0] {
        let mut w = Watcher::new(S, Kind::Boot);
        let mut at = 0;
        let mut stopped = false;
        while at < stream.len() {
            let n = if size == 0 {
                lcg = lcg.wrapping_mul(6364136223846793005).wrapping_add(1);
                1 + (lcg >> 33) as usize % 17
            } else {
                size
            };
            let end = (at + n).min(stream.len());
            match w.write(&stream[at..end]) {
                Ok(k) => assert_eq!(k, end - at, "a write consumes the whole chunk"),
                Err(_) => {
                    stopped = true;
                    break;
                }
            }
            at = end;
        }
        assert!(
            stopped,
            "size {size}: the watcher must refuse bytes once done"
        );
        assert_eq!(w.rounds(), want_round, "size {size}");
        assert_eq!(w.verdict(), Some(&want), "size {size}");
    }
}

#[test]
fn a_watcher_without_a_verdict_keeps_the_last_round() {
    use adb2_core::wait::Watcher;
    use std::io::Write;
    let mut w = Watcher::new(S, Kind::Boot);
    w.write_all(&round("0")).unwrap();
    // half of the next round is not a round
    w.write_all(b"@@t-1@@ B boot\n").unwrap();
    assert_eq!((w.rounds(), w.verdict()), (1, None));
    assert_eq!(
        w.last().unwrap().fields,
        vec![("boot_completed", Val::Bool(false))]
    );
}

// ---- wait log ----

#[test]
fn a_log_line_is_parsed_from_the_emulator_capture_skipping_the_separator() {
    let out = fixture("emulator/logcat_match.txt");
    let kind = Kind::Log {
        spec: adb2_core::wait::LogSpec {
            regex: "mark-fixture-1".into(),
            tag: Some("adb2wait".into()),
        },
        since: "1797858683.766410776".into(),
    };
    let o = kind.evaluate(&[sec("log", &out, 0)]).unwrap();
    assert!(o.done);
    assert_eq!(
        o.fields,
        vec![
            (
                "line",
                Val::Str("12-21 20:11:23.789  5223  5223 I adb2wait: mark-fixture-1".into())
            ),
            ("tag", Val::Str("adb2wait".into())),
            ("message", Val::Str("mark-fixture-1".into())),
            ("since", Val::Str("1797858683.766410776".into())),
        ]
    );
}

#[test]
fn the_a04_capture_parses_like_the_emulator_one() {
    // Samsung A04 (Android 14): the first line after the `--------- beginning of main` separator
    let out = fixture("a04/logcat_match.txt");
    let kind = Kind::Log {
        spec: adb2_core::wait::LogSpec {
            regex: "x".into(),
            tag: None,
        },
        since: "1.5".into(),
    };
    let o = kind.evaluate(&[sec("log", &out, 0)]).unwrap();
    assert_eq!(o.fields[1], ("tag", Val::Str("thermal_repeater".into())));
    assert_eq!(o.fields[2], ("message", Val::Str("socket -1".into())));
}

#[test]
fn no_line_is_not_done_and_a_failed_logcat_is_an_error() {
    let kind = Kind::Log {
        spec: adb2_core::wait::LogSpec {
            regex: "x".into(),
            tag: None,
        },
        since: "1.5".into(),
    };
    let o = kind
        .evaluate(&[sec("log", b"--------- beginning of main\n", 0)])
        .unwrap();
    assert!(!o.done);
    assert_eq!(o.fields, vec![("since", Val::Str("1.5".into()))]);
    assert!(kind.evaluate(&[sec("log", b"", 1)]).is_err());
    // an odd line keeps the exact text and has no tag or message
    let o = kind.evaluate(&[sec("log", b"garbage line\n", 0)]).unwrap();
    assert!(o.done);
    assert_eq!(o.fields[0], ("line", Val::Str("garbage line".into())));
    assert_eq!((&o.fields[1].1, &o.fields[2].1), (&Val::Null, &Val::Null));
}

/// [M] on the emulator and the A04: adbd logs every service string at I level, so a regex whose
/// text is in the command line matches adbd's own log line at once. The text must not be there.
#[test]
fn the_regex_text_never_appears_in_any_command_line() {
    use adb2_core::wait::{LogSpec, log_poll_cmd, native_script};
    let spec = LogSpec {
        regex: "adb2wait-mark".into(),
        tag: Some("adb2wait".into()),
    };
    let hex = r"\x61\x64\x62\x32\x77\x61\x69\x74\x2d\x6d\x61\x72\x6b";
    let native = native_script(
        S,
        &Kind::Log {
            spec: spec.clone(),
            since: String::new(),
        },
        3,
        250,
    );
    let poll = log_poll_cmd(&spec, "1797858683.766410776");
    for cmd in [&native, &poll] {
        assert!(!cmd.contains("adb2wait-mark"), "{cmd}");
        assert!(cmd.contains(hex), "{cmd}");
    }
    assert_eq!(
        poll,
        format!(
            "R=$(printf '{hex}'); logcat -d -T '1797858683.766410776' -s 'adb2wait' -e \"$R\" -m 1"
        )
    );
    // untagged: adbd's own lines (it logs every poll's service string) are silenced
    let bare = LogSpec {
        regex: "x".into(),
        tag: None,
    };
    assert_eq!(
        log_poll_cmd(&bare, "1.5"),
        "R=$(printf '\\x78'); logcat -d -T '1.5' adbd:S -e \"$R\" -m 1"
    );
    // native: the start time comes from the device clock into `$t`, printed behind the marker
    assert_eq!(
        native,
        format!(
            "t=$(date +%s.%N); echo \"@@t-1@@ T $t\"; i=0; while [ $i -lt 3 ]; do echo '@@t-1@@ B log'; ( R=$(printf '{hex}'); logcat -d -T \"$t\" -s 'adb2wait' -e \"$R\" -m 1\n) 2>/dev/null; c=$?; echo; echo \"@@t-1@@ E log $c\"; i=$((i+1)); sleep 0.250; done"
        )
    );
}

#[test]
fn a_hostile_regex_stays_data_and_bad_inputs_are_refused() {
    use adb2_core::wait::{LogSpec, log_poll_cmd, valid_log_args};
    let spec = LogSpec {
        regex: "'; reboot; '".into(),
        tag: None,
    };
    let cmd = log_poll_cmd(&spec, "1.5");
    assert!(!cmd.contains("reboot"), "{cmd}");
    assert!(valid_log_args("a.*b", Some("My_Tag-1.x:y")).is_ok());
    for bad in ["", "a\nb", "a\0b"] {
        assert!(valid_log_args(bad, None).is_err(), "{bad:?}");
    }
    // adbd logs each poll's service string, so a wait on its tag would match its own polls
    for bad in ["adbd", "adbd:V", "adbd:S"] {
        let e = valid_log_args("x", Some(bad)).unwrap_err();
        assert!(e.contains("adbd logs every service request"), "{bad}: {e}");
    }
    assert!(valid_log_args("x", Some("adbd2")).is_ok());
    for bad in ["", "a b", "a;b", "-x", "a'b"] {
        assert!(valid_log_args("x", Some(bad)).is_err(), "{bad:?}");
    }
}

fn log_kind() -> Kind {
    Kind::Log {
        spec: adb2_core::wait::LogSpec {
            regex: "mark-fixture-1".into(),
            tag: Some("adb2wait".into()),
        },
        since: String::new(),
    }
}

fn log_round(out: &str, code: i32) -> Vec<u8> {
    format!("{S} B log\n{out}\n{S} E log {code}\n").into_bytes()
}

/// The native stream of `wait log` at any chunking gives the verdict the stock rounds give, with the
/// start time taken from the stream's first line.
#[test]
fn the_log_watcher_reads_the_start_line_then_decides_like_the_stock_rounds() {
    use adb2_core::wait::Watcher;
    use std::io::Write;
    let hit = String::from_utf8(fixture("emulator/logcat_match.txt")).unwrap();
    let t0 = "1797858683.766410776";
    let mut stream = format!("{S} T {t0}\n").into_bytes();
    stream.extend(log_round("--------- beginning of main\n", 0));
    stream.extend(log_round("", 0));
    stream.extend(log_round(&hit, 0));
    stream.extend(log_round("never read", 0));
    // stock: the same rounds, with the start time the first call returned
    let Kind::Log { spec, .. } = log_kind() else {
        unreachable!()
    };
    let stock_kind = Kind::Log {
        spec,
        since: t0.into(),
    };
    let mut want = None;
    for (i, out) in ["--------- beginning of main\n", "", hit.as_str()]
        .iter()
        .enumerate()
    {
        let o = stock_kind
            .evaluate(&[sec("log", out.as_bytes(), 0)])
            .unwrap();
        if o.done {
            want = Some((i + 1, o));
            break;
        }
    }
    let (want_round, want) = want.unwrap();
    for size in [1usize, 2, 5, 7, 64, 1 << 20] {
        let mut w = Watcher::new(S, log_kind());
        let mut stopped = false;
        for chunk in stream.chunks(size) {
            if w.write(chunk).is_err() {
                stopped = true;
                break;
            }
        }
        assert!(stopped, "size {size}");
        assert_eq!(
            (w.rounds(), w.verdict()),
            (want_round, Some(&want)),
            "size {size}"
        );
    }
}

#[test]
fn the_log_watcher_refuses_a_stream_without_a_start_line_or_with_a_bad_time_or_a_failing_logcat() {
    use adb2_core::wait::Watcher;
    use std::io::Write;
    for bad in [
        format!("{S} B log\n"),
        format!("{S} T 12; reboot\n"),
        format!("{S} T 12\n"),
    ] {
        let mut w = Watcher::new(S, log_kind());
        assert!(w.write_all(bad.as_bytes()).is_err(), "{bad}");
        assert!(w.error().is_some(), "{bad}");
    }
    let mut w = Watcher::new(S, log_kind());
    let mut s = format!("{S} T 1.5\n").into_bytes();
    s.extend(log_round("", 1));
    assert!(w.write_all(&s).is_err());
    assert_eq!(w.failed_exit(), Some(1));
    assert!(w.error().unwrap().contains("logcat exited 1"));
}

/// The generated loop runs under a real `sh` and the Watcher reads what it prints (the device's
/// mksh has the same grammar for what is used). `printf 1` stands in for `getprop`.
#[cfg(unix)]
#[test]
fn the_loop_runs_under_sh_and_the_watcher_decides_on_its_third_round() {
    use adb2_core::wait::{Watcher, loop_script};
    use std::io::Write;
    // rounds 1 and 2 print 0, round 3 prints 1: a counter file stands in for the device state
    let dir = std::env::temp_dir().join(format!("adb2-wait-loop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cnt = dir.join("n");
    let cmd = format!(
        "n=$(cat {c} 2>/dev/null || echo 0); n=$((n+1)); echo $n > {c}; [ $n -ge 3 ] && echo 1 || echo 0",
        c = cnt.display()
    );
    let script = loop_script(S, &[("boot", &cmd)], 10, 50);
    // guard: no-adb (the script is a counter loop over `cat`/`echo`; no adb or adb2 in it)
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(&script)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let mut w = Watcher::new(S, Kind::Boot);
    let _ = w.write_all(&out.stdout);
    assert_eq!(w.rounds(), 3);
    assert_eq!(w.verdict().map(|o| o.done), Some(true));
}

// ---- ready, wait gone, wait activity, wait cool (PR 2) ----

fn f(v: f64) -> Val {
    Val::Float(v)
}

fn field<'a>(o: &'a adb2_core::wait::Obs, k: &str) -> &'a Val {
    &o.fields.iter().find(|(n, _)| *n == k).unwrap().1
}

fn ready_kind(min: Option<u64>, unlocked: bool) -> Kind {
    Kind::Ready {
        min_free_mb: min,
        unlocked,
    }
}

fn a04_ready_round(boot: &[u8]) -> Vec<Section> {
    vec![
        sec("boot", boot, 0),
        sec("pm", &fixture("emulator/pm_path_android.txt"), 0),
        sec("data_df", &fixture("a04/data_df.txt"), 0),
        sec("keyguard", &fixture("a04/keyguard_locked.txt"), 0),
    ]
}

#[test]
fn ready_reads_boot_free_space_and_the_keyguard_from_the_a04_captures() {
    let o = ready_kind(None, false)
        .evaluate(&a04_ready_round(b"1\n"))
        .unwrap();
    assert!(o.done);
    assert_eq!(
        o.fields,
        vec![
            ("boot_completed", Val::Bool(true)),
            ("package_manager", Val::Bool(true)),
            ("data_free_mb", Val::Int(11307)), // 11578608 KiB / 1024
            ("min_free_mb", Val::Null),
            ("keyguard_locked", Val::Bool(true)),
        ]
    );
    // not booted: not done, whatever else holds
    assert!(
        !ready_kind(None, false)
            .evaluate(&a04_ready_round(b"\n"))
            .unwrap()
            .done
    );
}

#[test]
fn ready_gates_on_min_free_and_on_unlocked_only_when_asked() {
    let round = a04_ready_round(b"1\n");
    let at = |min, unlocked| ready_kind(min, unlocked).evaluate(&round).unwrap().done;
    assert!(at(Some(11307), false));
    assert!(!at(Some(11308), false));
    // the keyguard is showing on the capture: only the opt-in gate waits for it
    assert!(at(None, false));
    assert!(!at(None, true));
    let mut open = round.clone();
    open[3] = sec("keyguard", b"    isKeyguardShowing=false\n", 0);
    assert!(ready_kind(None, true).evaluate(&open).unwrap().done);
    // a keyguard probe that printed nothing is unknown, which never satisfies the gate
    open[3] = sec("keyguard", b"", 0);
    let o = ready_kind(None, true).evaluate(&open).unwrap();
    assert!(!o.done);
    assert_eq!(field(&o, "keyguard_locked"), &Val::Null);
}

#[test]
fn the_minimum_is_inclusive_at_the_exact_kilobyte() {
    let df =
        b"Filesystem 1K-blocks Used Available Use% Mounted on\n/dev/x 9999999 1 2048 1% /data\n";
    let mut round = a04_ready_round(b"1\n");
    round[2] = sec("data_df", df, 0);
    assert!(ready_kind(Some(2), false).evaluate(&round).unwrap().done);
    assert!(!ready_kind(Some(3), false).evaluate(&round).unwrap().done);
}

#[test]
fn ready_with_an_unreadable_df_is_not_done_when_a_minimum_is_set() {
    let mut round = a04_ready_round(b"1\n");
    round[2] = sec("data_df", b"", 1);
    assert!(ready_kind(None, false).evaluate(&round).unwrap().done);
    let o = ready_kind(Some(1), false).evaluate(&round).unwrap();
    assert!(!o.done);
    assert_eq!(field(&o, "data_free_mb"), &Val::Null);
}

#[test]
fn only_a_booted_device_under_the_minimum_gets_the_data_free_reason() {
    let k = ready_kind(Some(20_000), false);
    let under = k.evaluate(&a04_ready_round(b"1\n")).unwrap();
    assert_eq!(k.timeout_reason(&under), Some("data_free_below_min"));
    let not_booted = k.evaluate(&a04_ready_round(b"\n")).unwrap();
    assert_eq!(k.timeout_reason(&not_booted), None);
    let k2 = ready_kind(Some(100), true);
    let locked = k2.evaluate(&a04_ready_round(b"1\n")).unwrap();
    assert_eq!(k2.timeout_reason(&locked), None, "locked, not low on space");
    assert_eq!(Kind::Boot.timeout_reason(&under), None);
}

#[test]
fn gone_reads_pidof_by_status_and_output() {
    let k = Kind::Gone {
        pkg: "com.x".into(),
    };
    let at = |out: &[u8], code| k.evaluate(&[sec("pids", out, code)]);
    let o = at(b"", 1).unwrap();
    assert!(o.done);
    assert_eq!(o.fields, vec![("pids", Val::Ints(vec![]))]);
    let o = at(b"1234 5678\n", 0).unwrap();
    assert!(!o.done);
    assert_eq!(o.fields, vec![("pids", Val::Ints(vec![1234, 5678]))]);
    // `pidof` missing (127) or crashing is not "gone"
    assert!(at(b"", 127).is_err());
    assert!(at(b"sh: pidof: not found\n", 0).is_err());
    assert!(at(b"", 0).is_err());
    // exit 1 with a pid on it is not "gone" either
    assert!(at(b"12\n", 1).is_err());
}

#[test]
fn gone_quotes_its_package() {
    let k = Kind::Gone {
        pkg: "com.x:svc".into(),
    };
    assert_eq!(
        k.probes(),
        vec![("pids".into(), "pidof 'com.x:svc'".into())]
    );
}

#[test]
fn activity_matches_a_component_in_both_spellings_or_any_activity_of_a_package() {
    let fg = fixture("a04/foreground.txt");
    let at = |wanted: &str| {
        Kind::Activity {
            wanted: wanted.into(),
        }
        .evaluate(&[sec("foreground", &fg, 0)])
        .unwrap()
    };
    let l = "com.sec.android.emergencylauncher";
    assert!(at(&format!("{l}/.LauncherActivity")).done);
    assert!(at(&format!("{l}/{l}.LauncherActivity")).done);
    assert!(at(l).done);
    assert!(!at(&format!("{l}/.Other")).done);
    assert!(!at("com.sec.android").done, "a prefix is not the package");
    assert!(!at(&format!("{l}x")).done);
    let o = at(&format!("{l}/.LauncherActivity"));
    assert_eq!(
        o.fields,
        vec![
            ("activity", Val::Str(format!("{l}/{l}.LauncherActivity"))),
            ("wanted", Val::Str(format!("{l}/{l}.LauncherActivity"))),
        ]
    );
    // nothing resumed (screen off, boot): null, not done
    let o = Kind::Activity { wanted: l.into() }
        .evaluate(&[sec("foreground", b"", 0)])
        .unwrap();
    assert!(!o.done);
    assert_eq!(field(&o, "activity"), &Val::Null);
}

#[test]
fn cool_gates_on_the_battery_and_reports_skin_and_thermal_status() {
    let thermal = fixture("a04/thermalservice.txt");
    let kind = |max| Kind::Cool { max_temp: max };
    let round = |battery: &[u8]| vec![sec("battery", battery, 0), sec("thermal", &thermal, 0)];
    // A04 capture: `cmd battery get temp` printed 356
    let o = kind(35.6)
        .evaluate(&round(&fixture("a04/battery_get_temp.txt")))
        .unwrap();
    assert!(o.done, "35.6 is at the limit");
    assert_eq!(
        o.fields,
        vec![
            ("battery_c", f(35.6)),
            // the live HAL block says 38.0, the cached block above it 40.0
            ("skin_c", f(38.0)),
            ("thermal_status", Val::Int(0)),
            ("max_temp", f(35.6)),
        ]
    );
    assert!(!kind(35.5).evaluate(&round(b"356\n")).unwrap().done);
    // `dumpsys battery` is the fallback where `cmd battery get` is missing
    let o = kind(40.0)
        .evaluate(&round(&fixture("a04/battery.txt")))
        .unwrap();
    assert_eq!(field(&o, "battery_c"), &f(36.3));
    assert!(o.done);
}

#[test]
fn cool_with_nothing_readable_is_not_done_and_shows_nulls() {
    let o = Kind::Cool { max_temp: 99.0 }
        .evaluate(&[
            sec("battery", b"Can't find service: battery\n", 0),
            sec("thermal", b"", 1),
        ])
        .unwrap();
    assert!(!o.done);
    assert_eq!(field(&o, "battery_c"), &Val::Null);
    assert_eq!(field(&o, "skin_c"), &Val::Null);
    assert_eq!(field(&o, "thermal_status"), &Val::Null);
}

#[test]
fn skin_is_the_hottest_mtype_3_whatever_its_name() {
    let t = b"Thermal Status: 2\nCurrent temperatures from HAL:\n\tTemperature{mValue=30.5, mType=3, mName=SKIN, mStatus=0}\n\tTemperature{mValue=44.25, mType=3, mName=skin_vendor, mStatus=0}\n\tTemperature{mValue=90.0, mType=0, mName=SKIN, mStatus=0}\nCurrent cooling devices from HAL:\n\tCoolingDevice{mValue=1, mType=3, mName=x}\n";
    let o = Kind::Cool { max_temp: 50.0 }
        .evaluate(&[sec("battery", b"300\n", 0), sec("thermal", t, 0)])
        .unwrap();
    assert_eq!(field(&o, "skin_c"), &f(44.25));
    assert_eq!(field(&o, "thermal_status"), &Val::Int(2));
}

#[test]
fn the_new_kinds_have_their_documented_names_defaults_and_probes() {
    let kinds = [
        (ready_kind(None, false), "ready", 500, 180_000),
        (Kind::Gone { pkg: "a".into() }, "wait gone", 100, 30_000),
        (
            Kind::Activity { wanted: "a".into() },
            "wait activity",
            250,
            30_000,
        ),
        (Kind::Cool { max_temp: 35.0 }, "wait cool", 5_000, 900_000),
    ];
    for (k, name, iv, to) in kinds {
        assert_eq!(
            (k.name(), k.default_interval_ms(), k.default_timeout_ms()),
            (name, iv, to)
        );
        assert_eq!(
            k.probes(),
            k.native_probes(),
            "{name}: one recipe on both routes"
        );
        assert!(k.waits_for_device() == name.starts_with("ready"));
    }
}

/// A four-section kind (`ready`) through the watcher: same verdict and round as the stock rounds,
/// at every chunking, with the A04 captures as section bodies.
#[test]
fn the_watcher_cuts_a_multi_section_round_like_the_stock_rounds() {
    use adb2_core::helper::parse_sections;
    use adb2_core::wait::Watcher;
    use std::io::Write;
    let kind = ready_kind(Some(100), false);
    let names = ["boot", "pm", "data_df", "keyguard"];
    let pm = fixture("emulator/pm_path_android.txt");
    let df = fixture("a04/data_df.txt");
    let kg = fixture("a04/keyguard_locked.txt");
    let mk = |boot: &str| -> Vec<u8> {
        let mut r = Vec::new();
        for (n, body) in [
            ("boot", boot.as_bytes()),
            ("pm", &pm[..]),
            ("data_df", &df[..]),
            ("keyguard", &kg[..]),
        ] {
            r.extend_from_slice(format!("{S} B {n}\n").as_bytes());
            r.extend_from_slice(body);
            r.extend_from_slice(format!("\n{S} E {n} 0\n").as_bytes());
        }
        r
    };
    let boots = ["\n", "0\n", "1\n", "1\n"];
    let stream: Vec<u8> = boots.iter().flat_map(|b| mk(b)).collect();
    let want = kind
        .evaluate(&parse_sections(S, &mk("1\n"), &names).unwrap())
        .unwrap();
    assert!(want.done);
    for size in [1usize, 3, 17, 1 << 20] {
        let mut w = Watcher::new(S, kind.clone());
        let mut stopped = false;
        for chunk in stream.chunks(size) {
            if w.write(chunk).is_err() {
                stopped = true;
                break;
            }
        }
        assert!(stopped, "size {size}");
        assert_eq!((w.rounds(), w.verdict()), (3, Some(&want)), "size {size}");
    }
}

#[test]
fn ready_waits_for_the_package_manager_not_only_the_boot_flag() {
    let k = ready_kind(None, false);
    let mut round = a04_ready_round(b"1\n");
    assert!(k.evaluate(&round).unwrap().done);
    // `pm` before the service is up: exit 20 and a message, or an empty answer
    for (out, code) in [
        (&b"cmd: Can't find service: package\n"[..], 20),
        (b"", 0),
        (b"package:/x\n", 1),
        (b"Error: Could not access the Package Manager\n", 0),
    ] {
        round[1] = sec("pm", out, code);
        let o = k.evaluate(&round).unwrap();
        assert!(!o.done, "{out:?} {code}");
        assert_eq!(field(&o, "package_manager"), &Val::Bool(false));
        assert_eq!(field(&o, "boot_completed"), &Val::Bool(true));
    }
    assert_eq!(
        k.probes()[1],
        ("pm".to_owned(), "pm path android".to_owned())
    );
}

#[test]
fn the_emulator_captures_parse_like_the_a04_ones() {
    let e = |n: &str| fixture(&format!("emulator/{n}"));
    let o = ready_kind(Some(3000), true)
        .evaluate(&[
            sec("boot", &e("boot_1.txt"), 0),
            sec("pm", &e("pm_path_android.txt"), 0),
            sec("data_df", &e("data_df.txt"), 0),
            sec("keyguard", &e("keyguard.txt"), 0),
        ])
        .unwrap();
    assert!(o.done);
    assert_eq!(field(&o, "data_free_mb"), &Val::Int(3040)); // 3113784 KiB / 1024
    assert_eq!(field(&o, "keyguard_locked"), &Val::Bool(false));
    let o = Kind::Cool { max_temp: 26.0 }
        .evaluate(&[
            sec("battery", &e("battery_get_temp.txt"), 0),
            sec("thermal", &e("thermalservice.txt"), 0),
        ])
        .unwrap();
    assert!(o.done);
    assert_eq!(
        (
            field(&o, "battery_c"),
            field(&o, "skin_c"),
            field(&o, "thermal_status")
        ),
        (&f(25.0), &f(30.1), &Val::Int(0))
    );
    let o = Kind::Activity {
        wanted: "com.google.android.apps.nexuslauncher/.NexusLauncherActivity".into(),
    }
    .evaluate(&[sec("foreground", &e("foreground.txt"), 0)])
    .unwrap();
    assert!(o.done);
}

// ---- review round 2 (#177) ----

fn cool_thermal(t: &[u8]) -> Option<f64> {
    let o = Kind::Cool { max_temp: 50.0 }
        .evaluate(&[sec("battery", b"300\n", 0), sec("thermal", t, 0)])
        .unwrap();
    match field(&o, "skin_c") {
        Val::Float(v) => Some(*v),
        Val::Null => None,
        other => panic!("skin_c is {other:?}"),
    }
}

#[test]
fn a_nan_or_infinite_skin_value_is_dropped_not_reported() {
    // `Temperature.getValue()` "could be NaN" (frameworks/base Temperature.java:149, android-17.0.0_r2)
    let only_nan = b"Current temperatures from HAL:\n\tTemperature{mValue=NaN, mType=3, mName=SKIN, mStatus=0}\nCurrent cooling devices from HAL:\n";
    assert_eq!(cool_thermal(only_nan), None);
    let inf = b"Current temperatures from HAL:\n\tTemperature{mValue=inf, mType=3, mName=SKIN, mStatus=0}\nCurrent cooling devices from HAL:\n";
    assert_eq!(cool_thermal(inf), None);
    let mixed = b"Current temperatures from HAL:\n\tTemperature{mValue=NaN, mType=3, mName=a, mStatus=0}\n\tTemperature{mValue=31.5, mType=3, mName=b, mStatus=0}\nCurrent cooling devices from HAL:\n";
    assert_eq!(cool_thermal(mixed), Some(31.5));
}

#[test]
fn skin_is_read_from_the_live_hal_block_only() {
    // without the live block the cached one is all there is, and it can be stale ([M] A04: cached
    // 40.0, live 38.0), so the answer is null
    let cached_only = b"Thermal Status: 0\nCached temperatures:\n\tTemperature{mValue=40.0, mType=3, mName=SKIN, mStatus=0}\nHAL Ready: true\n";
    assert_eq!(cool_thermal(cached_only), None);
    let a04 = fixture("a04/thermalservice.txt");
    assert_eq!(cool_thermal(&a04), Some(38.0));
}

#[test]
fn data_free_below_min_needs_every_other_condition_met() {
    let k = ready_kind(Some(20_000), false);
    // booted, pm down, below min: the blocker is pm, so a plain timeout
    let mut round = a04_ready_round(b"1\n");
    round[1] = sec("pm", b"cmd: Can't find service: package\n", 20);
    let o = k.evaluate(&round).unwrap();
    assert_eq!(k.timeout_reason(&o), None, "pm never answered");
    // booted, pm up, still locked under --unlocked, below min: the blocker includes the lock
    let k2 = ready_kind(Some(20_000), true);
    let o = k2.evaluate(&a04_ready_round(b"1\n")).unwrap();
    assert_eq!(k2.timeout_reason(&o), None, "locked as well as short");
}

// ---- A04 probe of PR 2 ([M], docs/research/wait/probe-pr2-a04.txt) ----

#[test]
fn skin_ignores_the_threshold_lines_that_follow_the_live_block() {
    // the dump has `TemperatureThreshold{mType=3, ... NaN ...}` after the live block, and the
    // cached block says 40.0: only the live `Temperature{...}` line counts
    let t = fixture("a04/thermalservice-pr2.txt");
    assert!(String::from_utf8_lossy(&t).contains("TemperatureThreshold{mType=3"));
    assert_eq!(cool_thermal(&t), Some(39.0));
}

#[test]
fn the_real_a04_keyguard_line_is_unlocked_and_satisfies_the_gate() {
    let mut round = a04_ready_round(b"1\n");
    round[3] = sec("keyguard", &fixture("a04/keyguard.txt"), 0);
    let o = ready_kind(None, true).evaluate(&round).unwrap();
    assert_eq!(field(&o, "keyguard_locked"), &Val::Bool(false));
    assert!(o.done);
}

#[test]
fn samsungs_top_resumed_line_before_resumed_activity_parses_to_the_launcher() {
    let fg = fixture("a04/foreground-real.txt");
    let o = Kind::Activity {
        wanted: "com.sec.android.app.launcher".into(),
    }
    .evaluate(&[sec("foreground", &fg, 0)])
    .unwrap();
    assert!(o.done);
    assert_eq!(
        field(&o, "activity"),
        &Val::Str(
            "com.sec.android.app.launcher/com.sec.android.app.launcher.activities.LauncherActivity"
                .into()
        )
    );
}

#[test]
fn the_real_a04_pm_answer_satisfies_the_package_manager_probe() {
    let mut round = a04_ready_round(b"1\n");
    round[1] = sec("pm", &fixture("a04/pm_path.txt"), 0);
    let o = ready_kind(None, false).evaluate(&round).unwrap();
    assert_eq!(field(&o, "package_manager"), &Val::Bool(true));
}

#[test]
fn when_the_two_resumed_lines_differ_the_first_one_is_the_answer() {
    // derived, not captured: the A04 capture names one component on both lines. The contract says
    // "first ResumedActivity line" (`topResumedActivity=` comes first on Samsung)
    let fg = b"      topResumedActivity=ActivityRecord{1 u0 com.a/.Top t1}\n  ResumedActivity: ActivityRecord{2 u0 com.b/.Other t2}\n";
    let o = Kind::Activity {
        wanted: "com.a/.Top".into(),
    }
    .evaluate(&[sec("foreground", fg, 0)])
    .unwrap();
    assert!(o.done);
    assert_eq!(field(&o, "activity"), &Val::Str("com.a/com.a.Top".into()));
    let o = Kind::Activity {
        wanted: "com.b".into(),
    }
    .evaluate(&[sec("foreground", fg, 0)])
    .unwrap();
    assert!(!o.done);
}
