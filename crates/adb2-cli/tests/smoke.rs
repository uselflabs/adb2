use std::os::unix::fs::{PermissionsExt, symlink};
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

/// A fake stock adb: prints a tag, its argv (one per line) and $FAKE_VAR, exits with $FAKE_EXIT.
fn fake_adb(dir: &Path, tag: &str) -> PathBuf {
    let p = dir.join("adb");
    std::fs::write(
        &p,
        format!(
            "#!/bin/sh\necho {tag}\nfor a in \"$@\"; do echo \"arg:$a\"; done\necho \"var:$FAKE_VAR\"\necho \"depth:$ADB2_PASSTHROUGH_DEPTH\"\nexit ${{FAKE_EXIT:-0}}\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

fn run(args: &[&str], path: &str, envs: &[(&str, &str)]) -> Output {
    let mut c = Command::new(adb2_bin());
    c.args(args);
    run_cmd(c, path, envs)
}

/// Run with a 3 s bound so an exec loop fails the test instead of hanging CI.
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
        if start.elapsed() > Duration::from_secs(3) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("adb2 did not exit within 3 s (exec loop?)");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.wait_with_output().unwrap()
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn version_and_no_args_pass_through_to_stock() {
    let d = tempdir("version");
    fake_adb(&d, "fake");
    let o = run(&["version"], d.to_str().unwrap(), &[]);
    assert!(out(&o).starts_with("fake\narg:version\n"), "{}", out(&o));
    let o = run(&[], d.to_str().unwrap(), &[]);
    assert!(out(&o).starts_with("fake\nvar:"), "{}", out(&o));
}

#[test]
fn passthrough_forwards_argv_env_and_exit_status() {
    let d = tempdir("fwd");
    fake_adb(&d, "fake");
    let o = run(
        &["shell", "exit 7", "--json"],
        d.to_str().unwrap(),
        &[("FAKE_VAR", "hello"), ("FAKE_EXIT", "7")],
    );
    assert_eq!(o.status.code(), Some(7));
    assert_eq!(
        out(&o),
        "fake\narg:shell\narg:exit 7\narg:--json\nvar:hello\ndepth:1\n"
    );
    assert!(o.stderr.is_empty());
}

#[test]
fn stock_env_var_takes_precedence_over_path() {
    let path_dir = tempdir("prec-path");
    fake_adb(&path_dir, "from-path");
    let env_dir = tempdir("prec-env");
    let env_adb = fake_adb(&env_dir, "from-env");
    let o = run(
        &["shell", "true"],
        path_dir.to_str().unwrap(),
        &[("ADB2_STOCK_ADB", env_adb.to_str().unwrap())],
    );
    assert!(o.status.success());
    assert!(out(&o).starts_with("from-env\n"), "{}", out(&o));
}

#[test]
fn recursion_guard_skips_self_symlinked_as_adb() {
    let self_dir = tempdir("rec-self");
    symlink(adb2_bin(), self_dir.join("adb")).unwrap();
    let fake_dir = tempdir("rec-fake");
    fake_adb(&fake_dir, "real");
    let path = format!("{}:{}", self_dir.display(), fake_dir.display());
    let o = run(&["shell", "true"], &path, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(out(&o).starts_with("real\n"), "{}", out(&o));
}

#[test]
fn missing_stock_adb_prints_one_line_and_exits_1() {
    let empty = tempdir("none");
    let o = run(&["shell", "true"], empty.to_str().unwrap(), &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
    let err = String::from_utf8(o.stderr).unwrap();
    assert_eq!(err.lines().count(), 1);
    assert!(err.contains("ADB2_STOCK_ADB"));
}

#[test]
fn stock_env_pointing_at_adb2_is_refused() {
    let self_dir = tempdir("env-self");
    symlink(adb2_bin(), self_dir.join("adb")).unwrap();
    let abs = self_dir.join("adb");
    // Absolute path to the adb2 symlink.
    let o = run(
        &["shell", "true"],
        "/nonexistent",
        &[("ADB2_STOCK_ADB", abs.to_str().unwrap())],
    );
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&o.stderr).lines().count(), 1);
    // Bare name resolved through PATH to the adb2 symlink.
    let o = run(
        &["shell", "true"],
        self_dir.to_str().unwrap(),
        &[("ADB2_STOCK_ADB", "adb")],
    );
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&o.stderr).lines().count(), 1);
}

#[test]
fn empty_path_entry_means_cwd_and_does_not_loop() {
    let self_dir = tempdir("empty-self");
    symlink(adb2_bin(), self_dir.join("adb")).unwrap();
    let cwd = tempdir("empty-cwd");
    fake_adb(&cwd, "cwd-fake");
    let path = format!("{}::/nonexistent", self_dir.display());
    let mut c = Command::new(adb2_bin());
    c.args(["shell", "true"]).current_dir(&*cwd);
    let o = run_cmd(c, &path, &[]);
    assert!(out(&o).starts_with("cwd-fake\n"), "{}", out(&o));
}

#[test]
fn depth_backstop_refuses_second_passthrough() {
    let d = tempdir("depth");
    fake_adb(&d, "fake");
    let o = run(
        &["shell", "true"],
        d.to_str().unwrap(),
        &[("ADB2_PASSTHROUGH_DEPTH", "1")],
    );
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
    assert_eq!(String::from_utf8_lossy(&o.stderr).lines().count(), 1);
}

#[test]
fn non_utf8_first_arg_passes_through() {
    use std::os::unix::ffi::OsStrExt;
    let d = tempdir("nonutf8");
    fake_adb(&d, "fake");
    let mut c = Command::new(adb2_bin());
    c.arg(std::ffi::OsStr::from_bytes(&[0xff, b'x']));
    let o = run_cmd(c, d.to_str().unwrap(), &[]);
    assert!(out(&o).starts_with("fake\n"), "{}", out(&o));
}
