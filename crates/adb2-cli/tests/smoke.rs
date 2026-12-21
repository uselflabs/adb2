#![cfg(unix)]

#[path = "support/hermetic.rs"]
mod hermetic;
use hermetic::Hermetic;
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
    c.hermetic();
    c.args(args);
    run_cmd(c, path, envs)
}

/// Run with a 3 s bound so an exec loop fails the test instead of hanging CI.
fn run_cmd(mut c: Command, path: &str, envs: &[(&str, &str)]) -> Output {
    c.env("PATH", path)
        .env_remove("ADB2_STOCK_ADB")
        // no SDK location on this machine may leak in (#105): tests opt in with `envs`
        .env("HOME", "/nonexistent-home")
        .env_remove("ANDROID_HOME")
        .env_remove("ANDROID_SDK_ROOT")
        .env_remove("LOCALAPPDATA")
        .env_remove("ADB2_PASSTHROUGH_DEPTH")
        // these tests are about passthrough: an unsupported socket spec keeps the native shell
        // path from ever touching a real adb server
        .env(
            "ADB_SERVER_SOCKET",
            "localfilesystem:/adb2-test-no-such-socket",
        )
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
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("points at adb2 itself"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    // Bare name resolved through PATH to the adb2 symlink.
    let o = run(
        &["shell", "true"],
        self_dir.to_str().unwrap(),
        &[("ADB2_STOCK_ADB", "adb")],
    );
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&o.stderr).lines().count(), 1);
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("points at adb2 itself"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
}

#[test]
fn empty_path_entry_means_cwd_and_does_not_loop() {
    let self_dir = tempdir("empty-self");
    symlink(adb2_bin(), self_dir.join("adb")).unwrap();
    let cwd = tempdir("empty-cwd");
    fake_adb(&cwd, "cwd-fake");
    let path = format!("{}::/nonexistent", self_dir.display());
    let mut c = Command::new(adb2_bin());
    c.hermetic();
    c.args(["shell", "true"]).current_dir(&*cwd);
    let o = run_cmd(c, &path, &[]);
    assert!(out(&o).starts_with("cwd-fake\n"), "{}", out(&o));
}

#[test]
fn depth_backstop_refuses_only_at_five() {
    let d = tempdir("depth");
    fake_adb(&d, "fake");
    let o = run(
        &["shell", "true"],
        d.to_str().unwrap(),
        &[("ADB2_PASSTHROUGH_DEPTH", "5")],
    );
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
    assert_eq!(String::from_utf8_lossy(&o.stderr).lines().count(), 1);
    assert!(String::from_utf8_lossy(&o.stderr).contains("re-ran itself 5 times"));
    // Depth 4 is still allowed (kills MAX_DEPTH=4).
    let o = run(
        &["shell", "true"],
        d.to_str().unwrap(),
        &[("ADB2_PASSTHROUGH_DEPTH", "4")],
    );
    assert!(out(&o).ends_with("depth:5\n"), "{}", out(&o));
    // A leaked depth of 1 (e.g. inherited from a stock server adb2 started) is plain passthrough.
    let o = run(
        &["version"],
        d.to_str().unwrap(),
        &[("ADB2_PASSTHROUGH_DEPTH", "1")],
    );
    assert!(out(&o).starts_with("fake\narg:version\n"), "{}", out(&o));
    assert!(out(&o).ends_with("depth:2\n"), "{}", out(&o));
    // Garbage counts as 0.
    let o = run(
        &["version"],
        d.to_str().unwrap(),
        &[("ADB2_PASSTHROUGH_DEPTH", "x")],
    );
    assert!(out(&o).ends_with("depth:1\n"), "{}", out(&o));
}

#[test]
fn copy_of_adb2_named_adb_first_on_path_reaches_stock() {
    let copy_dir = tempdir("copy-self");
    std::fs::copy(adb2_bin(), copy_dir.join("adb")).unwrap();
    let fake_dir = tempdir("copy-fake");
    fake_adb(&fake_dir, "real");
    let path = format!("{}:{}", copy_dir.display(), fake_dir.display());
    let o = run(&["shell", "true"], &path, &[]);
    assert!(
        out(&o).starts_with("real\n"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
}

#[test]
fn hardlink_of_adb2_named_adb_first_on_path_is_skipped() {
    let link_dir = tempdir("hard-self");
    if std::fs::hard_link(adb2_bin(), link_dir.join("adb")).is_err() {
        return; // different filesystem
    }
    let fake_dir = tempdir("hard-fake");
    fake_adb(&fake_dir, "real");
    let path = format!("{}:{}", link_dir.display(), fake_dir.display());
    let o = run(&["shell", "true"], &path, &[]);
    assert!(
        out(&o).starts_with("real\n"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(out(&o).ends_with("depth:1\n"), "{}", out(&o));
}

#[test]
fn genuine_wrapper_loop_stops() {
    let d = tempdir("wrap");
    let w = d.join("adb");
    std::fs::write(&w, format!("#!/bin/sh\nexec {} \"$@\"\n", adb2_bin())).unwrap();
    std::fs::set_permissions(&w, std::fs::Permissions::from_mode(0o755)).unwrap();
    let o = run(&["shell", "true"], d.to_str().unwrap(), &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("re-ran itself"));
}

#[test]
fn candidate_we_cannot_execute_is_skipped() {
    let d1 = tempdir("perm-a");
    let f = fake_adb(&d1, "unreadable-exec");
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o645)).unwrap();
    let d2 = tempdir("perm-b");
    fake_adb(&d2, "good");
    let path = format!("{}:{}", d1.display(), d2.display());
    let o = run(&["shell", "true"], &path, &[]);
    assert!(
        out(&o).starts_with("good\n"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
}

#[test]
fn bad_stock_env_value_is_named_in_the_message() {
    let o = run(
        &["shell", "true"],
        "/nonexistent",
        &[("ADB2_STOCK_ADB", "/nonexistent/adb-x")],
    );
    assert_eq!(o.status.code(), Some(1));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        err.contains("/nonexistent/adb-x is not an executable file"),
        "{err}"
    );
}

#[test]
fn non_utf8_first_arg_passes_through() {
    use std::os::unix::ffi::OsStrExt;
    let d = tempdir("nonutf8");
    let out_file = d.join("argv.bin");
    let p = d.join("adb");
    std::fs::write(&p, "#!/bin/sh\nprintf '%s' \"$1\" > \"$ARGV_OUT\"\n").unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut c = Command::new(adb2_bin());
    c.hermetic();
    c.arg(std::ffi::OsStr::from_bytes(&[0xff, b'x']));
    let o = run_cmd(
        c,
        d.to_str().unwrap(),
        &[("ARGV_OUT", out_file.to_str().unwrap())],
    );
    assert!(o.status.success());
    assert_eq!(std::fs::read(&out_file).unwrap(), vec![0xff, b'x']);
}

#[test]
fn leaked_depth_two_plus_copy_hop_reaches_stock() {
    let copy_dir = tempdir("leak-copy");
    std::fs::copy(adb2_bin(), copy_dir.join("adb")).unwrap();
    let fake_dir = tempdir("leak-fake");
    fake_adb(&fake_dir, "real");
    let path = format!("{}:{}", copy_dir.display(), fake_dir.display());
    let o = run(
        &["shell", "true"],
        &path,
        &[("ADB2_PASSTHROUGH_DEPTH", "2")],
    );
    assert!(
        out(&o).starts_with("real\n"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(out(&o).ends_with("depth:4\n"), "{}", out(&o));
    let o = run(
        &["version"],
        fake_dir.to_str().unwrap(),
        &[("ADB2_PASSTHROUGH_DEPTH", "2")],
    );
    assert!(out(&o).ends_with("depth:3\n"), "{}", out(&o));
}

#[test]
fn directory_named_adb_on_path_is_skipped() {
    let d1 = tempdir("dir-a");
    std::fs::create_dir(d1.join("adb")).unwrap();
    let d2 = tempdir("dir-b");
    fake_adb(&d2, "real");
    let path = format!("{}:{}", d1.display(), d2.display());
    let o = run(&["shell", "true"], &path, &[]);
    assert!(
        out(&o).starts_with("real\n"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
}

#[test]
fn empty_stock_env_falls_back_to_path() {
    let d = tempdir("emptyenv");
    fake_adb(&d, "real");
    let o = run(
        &["shell", "true"],
        d.to_str().unwrap(),
        &[("ADB2_STOCK_ADB", "")],
    );
    assert!(
        out(&o).starts_with("real\n"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
}

// --- SDK locations when stock adb is not on PATH (#105) ---------------------------------------

/// `<root>/platform-tools/adb`, a fake stock tagged `tag`.
fn sdk_adb(root: &Path, tag: &str) -> PathBuf {
    let d = root.join("platform-tools");
    std::fs::create_dir_all(&d).unwrap();
    fake_adb(&d, tag)
}

/// The per-OS default SDK dir under a fake HOME.
fn home_sdk(home: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        home.join("Library/Android/sdk")
    } else {
        home.join("Android/Sdk")
    }
}

#[test]
fn android_home_platform_tools_is_used_when_path_has_no_adb() {
    let sdk = tempdir("sdk-home");
    sdk_adb(&sdk, "from-android-home");
    let o = run(
        &["shell", "true"],
        "/nonexistent",
        &[("ANDROID_HOME", sdk.to_str().unwrap())],
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(out(&o).starts_with("from-android-home\n"), "{}", out(&o));
}

#[test]
fn android_sdk_root_works_alone_and_android_home_comes_first() {
    let root = tempdir("sdk-root");
    sdk_adb(&root, "from-sdk-root");
    let o = run(
        &["shell", "true"],
        "/nonexistent",
        &[("ANDROID_SDK_ROOT", root.to_str().unwrap())],
    );
    assert!(out(&o).starts_with("from-sdk-root\n"), "{}", out(&o));
    let home = tempdir("sdk-both-home");
    sdk_adb(&home, "from-android-home");
    let o = run(
        &["shell", "true"],
        "/nonexistent",
        &[
            ("ANDROID_SDK_ROOT", root.to_str().unwrap()),
            ("ANDROID_HOME", home.to_str().unwrap()),
        ],
    );
    assert!(out(&o).starts_with("from-android-home\n"), "{}", out(&o));
}

#[test]
fn the_per_os_default_sdk_dir_under_home_is_the_last_resort() {
    let home = tempdir("sdk-default");
    sdk_adb(&home_sdk(&home), "from-default-sdk");
    let o = run(
        &["shell", "true"],
        "/nonexistent",
        &[("HOME", home.to_str().unwrap())],
    );
    assert!(out(&o).starts_with("from-default-sdk\n"), "{}", out(&o));
    // ANDROID_HOME beats the default dir
    let sdk = tempdir("sdk-default-vs-env");
    sdk_adb(&sdk, "from-android-home");
    let o = run(
        &["shell", "true"],
        "/nonexistent",
        &[
            ("HOME", home.to_str().unwrap()),
            ("ANDROID_HOME", sdk.to_str().unwrap()),
        ],
    );
    assert!(out(&o).starts_with("from-android-home\n"), "{}", out(&o));
}

#[test]
fn path_beats_sdk_and_the_env_var_beats_both() {
    let sdk = tempdir("order-sdk");
    sdk_adb(&sdk, "from-sdk");
    let path_dir = tempdir("order-path");
    fake_adb(&path_dir, "from-path");
    let o = run(
        &["shell", "true"],
        path_dir.to_str().unwrap(),
        &[("ANDROID_HOME", sdk.to_str().unwrap())],
    );
    assert!(out(&o).starts_with("from-path\n"), "{}", out(&o));
    let env_dir = tempdir("order-env");
    let env_adb = fake_adb(&env_dir, "from-env");
    let o = run(
        &["shell", "true"],
        path_dir.to_str().unwrap(),
        &[
            ("ANDROID_HOME", sdk.to_str().unwrap()),
            ("ADB2_STOCK_ADB", env_adb.to_str().unwrap()),
        ],
    );
    assert!(out(&o).starts_with("from-env\n"), "{}", out(&o));
}

#[test]
fn a_bad_stock_env_var_does_not_fall_through_to_the_sdk() {
    let sdk = tempdir("explicit-sdk");
    sdk_adb(&sdk, "from-sdk");
    let o = run(
        &["shell", "true"],
        "/nonexistent",
        &[
            ("ADB2_STOCK_ADB", "/nonexistent/adb-x"),
            ("ANDROID_HOME", sdk.to_str().unwrap()),
        ],
    );
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
    assert!(String::from_utf8_lossy(&o.stderr).contains("is not an executable file"));
}

#[test]
fn an_sdk_candidate_that_is_adb2_itself_is_skipped() {
    let me = tempdir("self-sdk");
    std::fs::create_dir_all(me.join("platform-tools")).unwrap();
    symlink(adb2_bin(), me.join("platform-tools/adb")).unwrap();
    let real = tempdir("self-sdk-real");
    sdk_adb(&real, "real");
    let o = run(
        &["shell", "true"],
        "/nonexistent",
        &[
            ("ANDROID_HOME", me.to_str().unwrap()),
            ("ANDROID_SDK_ROOT", real.to_str().unwrap()),
        ],
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(out(&o).starts_with("real\n"), "{}", out(&o));
    // only itself on offer: an error, never a loop
    let o = run(
        &["shell", "true"],
        "/nonexistent",
        &[("ANDROID_HOME", me.to_str().unwrap())],
    );
    assert_eq!(o.status.code(), Some(1));
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(err.contains("stock adb not found"), "{err}");
    assert!(err.contains("(skipped: is adb2 itself)"), "{err}");
}

#[test]
fn the_not_found_error_is_one_line_and_lists_every_candidate_tried() {
    let home = tempdir("err-home");
    let o = run(
        &["shell", "true"],
        "/nonexistent",
        &[
            ("HOME", home.to_str().unwrap()),
            ("ANDROID_HOME", "/opt/ah"),
            ("ANDROID_SDK_ROOT", "/opt/asr"),
        ],
    );
    assert_eq!(o.status.code(), Some(1));
    let err = String::from_utf8(o.stderr).unwrap();
    assert_eq!(err.lines().count(), 1, "{err}");
    for want in [
        "stock adb not found",
        "$ADB2_STOCK_ADB",
        "PATH",
        "/opt/ah/platform-tools/adb",
        "/opt/asr/platform-tools/adb",
        home_sdk(&home).join("platform-tools/adb").to_str().unwrap(),
    ] {
        assert!(err.contains(want), "missing {want:?} in {err}");
    }
}

#[test]
fn android_sdk_root_beats_the_default_dir() {
    let home = tempdir("rv-home");
    sdk_adb(&home_sdk(&home), "from-default-sdk");
    let root = tempdir("rv-root");
    sdk_adb(&root, "from-sdk-root");
    let o = run(
        &["shell", "true"],
        "/nonexistent",
        &[
            ("HOME", home.to_str().unwrap()),
            ("ANDROID_SDK_ROOT", root.to_str().unwrap()),
        ],
    );
    assert!(out(&o).starts_with("from-sdk-root\n"), "{}", out(&o));
}

#[test]
fn empty_sdk_env_values_count_as_unset() {
    let o = run(
        &["shell", "true"],
        "/nonexistent",
        &[("HOME", ""), ("ANDROID_HOME", ""), ("ANDROID_SDK_ROOT", "")],
    );
    assert_eq!(o.status.code(), Some(1));
    let err = String::from_utf8(o.stderr).unwrap();
    assert!(err.contains("$ANDROID_HOME (unset)"), "{err}");
    assert!(err.contains("$ANDROID_SDK_ROOT (unset)"), "{err}");
    assert!(err.contains("Android/") && err.contains("(unset)"), "{err}");
    assert!(
        !err.contains("platform-tools"),
        "an empty value must not make a candidate: {err}"
    );
}

#[test]
fn a_relative_sdk_root_is_launched_by_absolute_path() {
    let cwd = tempdir("rel-cwd");
    let tools = cwd.join("sdk/platform-tools");
    std::fs::create_dir_all(&tools).unwrap();
    let p = tools.join("adb");
    std::fs::write(&p, "#!/bin/sh\necho \"$0\"\n").unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut c = Command::new(adb2_bin());
    c.hermetic();
    c.args(["shell", "true"]).current_dir(&*cwd);
    let o = run_cmd(c, "/nonexistent", &[("ANDROID_HOME", "sdk")]);
    let got = out(&o);
    let got = got.trim_end();
    assert!(
        Path::new(got).is_absolute(),
        "launch target not absolute: {got:?}"
    );
    assert!(got.ends_with("sdk/platform-tools/adb"), "{got:?}");
}
