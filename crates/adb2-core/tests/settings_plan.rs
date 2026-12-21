//! `settings get/put` plans: validation and shell quoting. Quoting is checked by running the
//! planned command under a real `/bin/sh` with a `settings` stand-in that prints its argv, so the
//! expected arguments are what a shell really delivers, not what our quoting function intends.

use adb2_core::helper::Section;
use adb2_core::settings::{self, Ns};

#[test]
fn namespaces_are_exactly_system_secure_global() {
    assert_eq!(settings::parse_ns("system"), Ok(Ns::System));
    assert_eq!(settings::parse_ns("secure"), Ok(Ns::Secure));
    assert_eq!(settings::parse_ns("global"), Ok(Ns::Global));
    for bad in ["", "System", "list", "global ", "sys;x", "-v"] {
        assert!(settings::parse_ns(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn keys_and_values_are_validated() {
    for ok in ["screen_off_timeout", "a.b-c:d@e", "adb_enabled", "X1"] {
        assert!(settings::valid_key(ok), "{ok}");
    }
    for bad in ["", "-x", "a b", "a;b", "a'b", "a$b", "a\nb", "a=b", "é"] {
        assert!(!settings::valid_key(bad), "{bad:?}");
    }
    assert!(settings::put_plan(Ns::System, &[("k".into(), "a\nb".into())]).is_err());
    assert!(settings::put_plan(Ns::System, &[("k".into(), "a\0b".into())]).is_err());
    assert!(settings::put_plan(Ns::System, &[("a b".into(), "v".into())]).is_err());
    assert!(settings::put_plan(Ns::System, &[]).is_err());
    assert!(settings::get_plan(Ns::Global, &[]).is_err());
    assert!(settings::get_plan(Ns::Global, &["bad key".into()]).is_err());
}

#[cfg(unix)]
fn argv_under_sh(cmd: &str) -> String {
    let script = format!("settings() {{ for a in \"$@\"; do printf '<%s>' \"$a\"; done; }}; {cmd}");
    // guard: no-adb (a settings() shell function stub; no adb on any path)
    let o = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .output()
        .unwrap();
    String::from_utf8(o.stdout).unwrap()
}

#[cfg(unix)]
#[test]
fn hostile_values_arrive_as_one_literal_argument() {
    for v in [
        "plain",
        "two words",
        "it's",
        "a;rm -rf /tmp/x",
        "$(id)",
        "`id`",
        "\"q\"",
        "back\\slash",
        "'",
        "  lead and trail  ",
        "*",
        "",
    ] {
        let plan = settings::put_plan(Ns::Secure, &[("k".into(), v.into())]).unwrap();
        let put = &plan[0].1;
        assert_eq!(
            argv_under_sh(put),
            format!("<put><secure><k><{v}>"),
            "value {v:?} via {put}"
        );
    }
}

#[test]
fn plans_name_their_sections_in_order() {
    let g = settings::get_plan(Ns::Global, &["a".into(), "b".into()]).unwrap();
    assert_eq!(
        g,
        vec![
            ("s0".to_owned(), "settings get global a".to_owned()),
            ("s1".to_owned(), "settings get global b".to_owned())
        ]
    );
    // put, then read back, per key
    let p = settings::put_plan(
        Ns::System,
        &[("a".into(), "1".into()), ("b".into(), "2".into())],
    )
    .unwrap();
    let names: Vec<&str> = p.iter().map(|c| c.0.as_str()).collect();
    assert_eq!(names, ["p0", "g0", "p1", "g1"]);
    assert_eq!(p[1].1, "settings get system a");
}

fn sec(name: &str, out: &str, code: i32) -> Section {
    Section {
        name: name.into(),
        stdout: out.as_bytes().to_vec(),
        code,
    }
}

#[test]
fn get_results_map_null_and_failures() {
    // `settings get` prints the word null for a missing key (SettingsCmd.java runGet:
    // `pw.println(value)`, with value null printed as "null")
    let s = [
        sec("s0", "42\n", 0),
        sec("s1", "null\n", 0),
        sec("s2", "", 255),
    ];
    let r = settings::get_results(&s);
    assert_eq!(r, vec![Some("42".to_owned()), None, None]);
}

#[test]
fn put_results_verify_by_readback() {
    let s = [
        sec("p0", "", 0),
        sec("g0", "2\n", 0), // stored
        sec("p1", "", 0),
        sec("g1", "other\n", 0), // put exited 0 but the value is not there
        sec("p2", "", 255),
        sec("g2", "null\n", 0), // put failed
    ];
    let vals = ["2", "x", "y"];
    let r = settings::put_results(&s, &vals);
    let flat: Vec<(bool, Option<&str>)> = r.iter().map(|x| (x.ok, x.value.as_deref())).collect();
    assert_eq!(
        flat,
        vec![(true, Some("2")), (false, Some("other")), (false, None)]
    );
}
