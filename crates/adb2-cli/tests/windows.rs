#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn adb2_bin() -> &'static str {
    env!("CARGO_BIN_EXE_adb2")
}

/// A temp dir removed on drop (also on test failure).
struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
impl std::ops::Deref for Tmp {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

fn tempdir(name: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("adb2-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

/// Compile the fake stock adb into `dir` as `adb.exe`. The directory name is its output tag.
fn fake_adb(dir: &Path) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/fake_adb.rs");
    let exe = dir.join("adb.exe");
    let st = Command::new("rustc")
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .args(["--edition", "2024"])
        .status()
        .expect("rustc on PATH");
    assert!(st.success());
    exe
}

fn tag(dir: &Path) -> String {
    dir.file_name().unwrap().to_string_lossy().into_owned()
}

fn run(args: &[&str], path: &str, envs: &[(&str, &str)]) -> Output {
    let mut c = Command::new(adb2_bin());
    c.args(args);
    run_cmd(c, path, envs)
}

/// Run with a 10 s bound so a spawn loop fails the test instead of hanging CI.
fn run_cmd(mut c: Command, path: &str, envs: &[(&str, &str)]) -> Output {
    c.env("PATH", path)
        .env_remove("ADB2_STOCK_ADB")
        .env_remove("ADB2_PASSTHROUGH_DEPTH")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in envs {
        c.env(k, v);
    }
    let mut child = c.spawn().unwrap();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("adb2 did not exit within 10 s (spawn loop?)");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.wait_with_output().unwrap()
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n")
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn forwards_argv_env_and_exit_code() {
    let d = tempdir("fwd");
    fake_adb(&d);
    let o = run(
        &["shell", "exit 7", "--json"],
        d.to_str().unwrap(),
        &[("FAKE_VAR", "hello"), ("FAKE_EXIT", "7")],
    );
    assert_eq!(o.status.code(), Some(7), "{}", err(&o));
    assert_eq!(
        out(&o),
        format!(
            "{}\narg:\"shell\"\narg:\"exit 7\"\narg:\"--json\"\nvar:hello\ndepth:1\n",
            tag(&d)
        )
    );
    assert!(o.stderr.is_empty());
}

#[test]
fn exit_code_above_255_is_not_truncated() {
    let d = tempdir("bigexit");
    fake_adb(&d);
    let o = run(
        &["shell", "true"],
        d.to_str().unwrap(),
        &[("FAKE_EXIT", "3000")],
    );
    assert_eq!(o.status.code(), Some(3000));
}

#[test]
fn arguments_with_spaces_and_quotes_round_trip() {
    let d = tempdir("quote");
    fake_adb(&d);
    let tricky = [
        "a b",
        "say \"hi\"",
        "back\\slash",
        "trail\\",
        "trail space\\",
        "quote\\\"mixed",
        "",
        "--flag=with space",
        "tab\there",
        "c:\\Program Files\\x y\\",
    ];
    let o = run(&tricky, d.to_str().unwrap(), &[]);
    assert!(o.status.success(), "{}", err(&o));
    let mut want = format!("{}\n", tag(&d));
    for a in tricky {
        want.push_str(&format!("arg:{a:?}\n"));
    }
    want.push_str("var:\ndepth:1\n");
    assert_eq!(out(&o), want);
}

#[test]
fn bare_adb_is_found_through_pathext() {
    let d = tempdir("pathext");
    fake_adb(&d);
    let o = run(&["version"], d.to_str().unwrap(), &[]);
    assert!(
        out(&o).starts_with(&format!("{}\n", tag(&d))),
        "{}",
        err(&o)
    );
}

#[test]
fn stock_env_var_takes_precedence_over_path() {
    let path_dir = tempdir("prec-path");
    fake_adb(&path_dir);
    let env_dir = tempdir("prec-env");
    let env_adb = fake_adb(&env_dir);
    for value in [
        env_adb.to_str().unwrap().to_string(),
        // Without the extension: PATHEXT is applied.
        env_adb.with_extension("").to_str().unwrap().to_string(),
    ] {
        let o = run(
            &["shell", "true"],
            path_dir.to_str().unwrap(),
            &[("ADB2_STOCK_ADB", &value)],
        );
        assert!(o.status.success(), "{value}: {}", err(&o));
        assert!(
            out(&o).starts_with(&format!("{}\n", tag(&env_dir))),
            "{}",
            out(&o)
        );
    }
}

#[test]
fn missing_stock_adb_prints_one_line_and_exits_1() {
    let empty = tempdir("none");
    let o = run(&["shell", "true"], empty.to_str().unwrap(), &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
    assert_eq!(err(&o).lines().count(), 1);
    assert!(err(&o).contains("ADB2_STOCK_ADB"));
}

#[test]
fn stock_env_pointing_at_adb2_is_refused_even_with_different_case() {
    let d = tempdir("env-self");
    let me = d.join("adb.exe");
    std::fs::copy(adb2_bin(), &me).unwrap();
    for value in [
        me.to_str().unwrap().to_string(),
        me.to_str().unwrap().to_uppercase(),
    ] {
        let o = run(
            &["shell", "true"],
            "C:\\nonexistent",
            &[("ADB2_STOCK_ADB", &value)],
        );
        assert_eq!(o.status.code(), Some(1), "{value}");
        assert_eq!(err(&o).lines().count(), 1);
        assert!(err(&o).contains("points at adb2 itself"), "{}", err(&o));
    }
}

#[test]
fn adb2_on_path_named_adb_is_skipped() {
    // Our own executable under the name `adb` first on PATH: skipped by identity, the fake after
    // it is used. adb2 can only be recognised as itself when it runs from that very path.
    let self_dir = tempdir("rec-self");
    let me = self_dir.join("adb.exe");
    std::fs::copy(adb2_bin(), &me).unwrap();
    let fake_dir = tempdir("rec-fake");
    fake_adb(&fake_dir);
    let path = format!("{};{}", self_dir.display(), fake_dir.display());
    let o = run_cmd(
        {
            let mut c = Command::new(&me);
            c.arg("shell");
            c
        },
        &path,
        &[],
    );
    assert!(o.status.success(), "{}", err(&o));
    assert!(
        out(&o).starts_with(&format!("{}\n", tag(&fake_dir))),
        "{}",
        out(&o)
    );
    assert!(out(&o).ends_with("depth:1\n"));
}

#[test]
fn genuine_wrapper_loop_stops() {
    let d = tempdir("wrap");
    std::fs::write(
        d.join("adb.cmd"),
        format!("@echo off\r\n\"{}\" %*\r\n", adb2_bin()),
    )
    .unwrap();
    let o = run(&["shell", "true"], d.to_str().unwrap(), &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("re-ran itself"), "{}", err(&o));
}

#[test]
fn depth_backstop_refuses_only_at_five() {
    let d = tempdir("depth");
    fake_adb(&d);
    let o = run(
        &["shell", "true"],
        d.to_str().unwrap(),
        &[("ADB2_PASSTHROUGH_DEPTH", "5")],
    );
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
    assert!(err(&o).contains("re-ran itself"));
    let o = run(
        &["shell", "true"],
        d.to_str().unwrap(),
        &[("ADB2_PASSTHROUGH_DEPTH", "4")],
    );
    assert!(o.status.success());
    assert!(out(&o).ends_with("depth:5\n"), "{}", out(&o));
}

#[test]
fn empty_stock_env_falls_back_to_path() {
    let d = tempdir("emptyenv");
    fake_adb(&d);
    let o = run(
        &["shell", "true"],
        d.to_str().unwrap(),
        &[("ADB2_STOCK_ADB", "")],
    );
    assert!(
        out(&o).starts_with(&format!("{}\n", tag(&d))),
        "{}",
        err(&o)
    );
}

#[test]
fn bad_stock_env_value_is_named_in_the_message() {
    let o = run(
        &["shell", "true"],
        "C:\\nonexistent",
        &[("ADB2_STOCK_ADB", "C:\\nonexistent\\adb-x.exe")],
    );
    assert_eq!(o.status.code(), Some(1));
    assert!(
        err(&o).contains("C:\\nonexistent\\adb-x.exe is not an executable file"),
        "{}",
        err(&o)
    );
}
