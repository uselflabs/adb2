//! One shell call, many named commands: `script` builds it, `parse_sections` splits what the
//! device printed. The shape of the output is pinned with literals; the round trip runs the real
//! script under a real `/bin/sh` (the device's shell is mksh, same grammar for what is used here).

#[cfg(unix)]
use adb2_core::helper::script;
use adb2_core::helper::{Section, parse_sections};

const S: &str = "@@t-1@@";

#[test]
fn literal_output_splits_into_sections_exactly() {
    // as `sh` prints it for `printf abc`, `printf 'x\n'`, a silent failure, and empty output
    let raw = b"@@t-1@@ B a\nabc\n@@t-1@@ E a 0\n@@t-1@@ B b\nx\n\n@@t-1@@ E b 0\n\
@@t-1@@ B c\n\n@@t-1@@ E c 3\n@@t-1@@ B d\n\n@@t-1@@ E d 0\n";
    let got = parse_sections(S, raw, &["a", "b", "c", "d"]).unwrap();
    let want = |n: &str, o: &[u8], c| Section {
        name: n.into(),
        stdout: o.to_vec(),
        code: c,
    };
    assert_eq!(
        got,
        vec![
            want("a", b"abc", 0),
            want("b", b"x\n", 0),
            want("c", b"", 3),
            want("d", b"", 0)
        ]
    );
}

#[test]
fn a_cut_stream_is_an_error_not_a_partial_result() {
    let raw = b"@@t-1@@ B a\nabc\n@@t-1@@ E a 0\n@@t-1@@ B b\nhal";
    assert!(parse_sections(S, raw, &["a", "b"]).is_err());
    // an expected section that never started
    assert!(parse_sections(S, b"@@t-1@@ B a\n\n@@t-1@@ E a 0\n", &["a", "b"]).is_err());
}

#[cfg(unix)]
#[test]
fn the_script_round_trips_through_a_real_shell() {
    let cmds = [
        ("one", "printf abc"),
        ("two", "printf 'x\\n'"),
        ("three", "printf 'to-err' >&2; exit 3"),
        ("four", "true"),
        ("five", "printf 'a\\n\\nb'"),
    ];
    // guard: no-adb (printf/true section script; no adb on any path)
    let sh = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(script(S, &cmds))
        .output()
        .unwrap();
    let names: Vec<&str> = cmds.iter().map(|c| c.0).collect();
    let got = parse_sections(S, &sh.stdout, &names).unwrap();
    let flat: Vec<(&str, &[u8], i32)> = got
        .iter()
        .map(|s| (s.name.as_str(), s.stdout.as_slice(), s.code))
        .collect();
    assert_eq!(
        flat,
        vec![
            ("one", &b"abc"[..], 0),
            ("two", b"x\n", 0),
            ("three", b"", 3),
            ("four", b"", 0),
            ("five", b"a\n\nb", 0),
        ]
    );
}
