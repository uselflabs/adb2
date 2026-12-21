//! The shared wait frame (#35): probes, the verdict function and the device loop. Fixtures are
//! captures from an Android 17 emulator and a Samsung A04 (Android 14), see
//! `docs/research/wait/emulator-probe.txt`.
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
