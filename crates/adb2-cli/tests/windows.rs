#![cfg(windows)]

#[path = "support/hermetic.rs"]
mod hermetic;
use hermetic::Hermetic;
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
    c.hermetic();
    c.args(args);
    run_cmd(c, path, envs)
}

/// Run with a 10 s bound so a spawn loop fails the test instead of hanging CI.
fn run_cmd(mut c: Command, path: &str, envs: &[(&str, &str)]) -> Output {
    c.env("PATH", path)
        .env_remove("ADB2_STOCK_ADB")
        // no real SDK adb may be found (#105): CI runners have ANDROID_HOME set
        .env_remove("ANDROID_HOME")
        .env_remove("ANDROID_SDK_ROOT")
        .env("LOCALAPPDATA", "C:\\nonexistent-localappdata")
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
        // Run the copy itself: adb2 can only recognise itself by the file it was started from.
        let mut c = Command::new(&me);
        c.hermetic();
        c.args(["shell", "true"]);
        let o = run_cmd(c, "C:\\nonexistent", &[("ADB2_STOCK_ADB", &value)]);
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
            c.hermetic();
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

#[test]
fn exit_code_is_the_full_32_bit_status() {
    let d = tempdir("ntstatus");
    fake_adb(&d);
    // STATUS_CONTROL_C_EXIT, what a Ctrl-C-killed child reports.
    let o = run(
        &["shell", "true"],
        d.to_str().unwrap(),
        &[("FAKE_EXIT", "-1073741510")],
    );
    assert_eq!(o.status.code(), Some(-1073741510));
}

#[test]
fn empty_path_entry_is_not_the_cwd() {
    let path_dir = tempdir("emptypath-path");
    fake_adb(&path_dir);
    let cwd = tempdir("emptypath-cwd");
    std::fs::write(cwd.join("adb.cmd"), "@echo cwd-fake\r\n").unwrap();
    let mut c = Command::new(adb2_bin());
    c.hermetic();
    c.args(["shell", "true"]).current_dir(&*cwd);
    // Empty entry first: if it were the cwd, the cwd fake would win.
    let path = format!(";{}", path_dir.display());
    let o = run_cmd(c, &path, &[]);
    assert!(
        out(&o).starts_with(&format!("{}\n", tag(&path_dir))),
        "{}{}",
        out(&o),
        err(&o)
    );
}

#[test]
fn directory_named_adb_exe_on_path_is_skipped() {
    let d1 = tempdir("dir-a");
    std::fs::create_dir(d1.join("adb.exe")).unwrap();
    let d2 = tempdir("dir-b");
    fake_adb(&d2);
    let path = format!("{};{}", d1.display(), d2.display());
    let o = run(&["shell", "true"], &path, &[]);
    assert!(
        out(&o).starts_with(&format!("{}\n", tag(&d2))),
        "{}",
        err(&o)
    );
}

#[test]
fn extension_outside_the_supported_set_is_skipped() {
    // .vbs cannot be started by CreateProcess, even when PATHEXT lists it.
    let d1 = tempdir("ext-a");
    std::fs::write(d1.join("adb.vbs"), "WScript.Echo \"x\"").unwrap();
    let d2 = tempdir("ext-b");
    fake_adb(&d2);
    let path = format!("{};{}", d1.display(), d2.display());
    let o = run(
        &["shell", "true"],
        &path,
        &[("PATHEXT", ".COM;.EXE;.BAT;.CMD;.VBS")],
    );
    assert!(
        out(&o).starts_with(&format!("{}\n", tag(&d2))),
        "{}",
        err(&o)
    );
    let o = run(
        &["shell", "true"],
        &path,
        &[
            ("PATHEXT", ".COM;.EXE;.BAT;.CMD;.VBS"),
            ("ADB2_STOCK_ADB", d1.join("adb.vbs").to_str().unwrap()),
        ],
    );
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("is not an executable file"), "{}", err(&o));
}

#[test]
fn self_found_through_different_spellings_is_refused() {
    let d = tempdir("spell");
    let me = d.join("adb.exe");
    std::fs::copy(adb2_bin(), &me).unwrap();
    let up = me.to_str().unwrap().to_uppercase();
    let dotted = format!("{}\\.\\adb.exe", d.display());
    let hard = d.join("hard.exe");
    std::fs::hard_link(&me, &hard).unwrap();
    for value in [up, dotted, hard.to_str().unwrap().to_string()] {
        // Run the copy itself: adb2 can only recognise itself by the file it was started from.
        let mut c = Command::new(&me);
        c.hermetic();
        c.args(["shell", "true"]);
        let o = run_cmd(c, "C:\\nonexistent", &[("ADB2_STOCK_ADB", &value)]);
        assert!(
            err(&o).contains("points at adb2 itself"),
            "{value}: {}",
            err(&o)
        );
    }
}

fn pid_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};
    const SYNCHRONIZE: u32 = 0x0010_0000;
    // SAFETY: plain Win32 calls on a handle we open and close here.
    unsafe {
        let h = OpenProcess(SYNCHRONIZE, 0, pid);
        if h.is_null() {
            return false;
        }
        let alive = WaitForSingleObject(h, 0) == WAIT_TIMEOUT;
        CloseHandle(h);
        alive
    }
}

/// Start adb2 with a fake stock that holds stdout for 60 s; return adb2 and a reader of its stdout.
fn spawn_holding(
    dir: &Path,
    envs: &[(&str, &str)],
) -> (
    std::process::Child,
    std::io::BufReader<std::process::ChildStdout>,
) {
    use std::io::BufRead;
    let mut c = Command::new(adb2_bin());
    c.hermetic();
    c.arg("shell")
        .env("PATH", dir)
        .env_remove("ADB2_STOCK_ADB")
        .env_remove("ADB2_PASSTHROUGH_DEPTH")
        .env("FAKE_SLEEP", "60")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (k, v) in envs {
        c.env(k, v);
    }
    let mut child = c.spawn().unwrap();
    let mut r = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    r.read_line(&mut first).unwrap(); // stock is up once it printed its tag
    assert!(first.contains("adb2-test"), "{first}");
    (child, r)
}

/// Read to EOF on another thread; true if EOF came within 10 s.
fn eof_within_10s(mut r: impl std::io::Read + Send + 'static) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut sink = Vec::new();
        let _ = r.read_to_end(&mut sink);
        let _ = tx.send(());
    });
    rx.recv_timeout(Duration::from_secs(10)).is_ok()
}

#[test]
fn killing_adb2_does_not_orphan_stock_holding_the_callers_pipe() {
    let d = tempdir("kill");
    fake_adb(&d);
    let (mut adb2, r) = spawn_holding(&d, &[]);
    adb2.kill().unwrap();
    let _ = adb2.wait();
    assert!(
        eof_within_10s(r),
        "stock adb outlived adb2 and kept the caller's stdout open"
    );
}

#[test]
fn detached_grandchild_survives_adb2_being_killed() {
    // Stock starts its server detached; a kill-on-close job must not take that server with it.
    let d = tempdir("detach");
    fake_adb(&d);
    let (mut adb2, mut r) = spawn_holding(&d, &[("FAKE_DETACH", "1")]);
    let pid: u32 = loop {
        let mut line = String::new();
        let n = std::io::BufRead::read_line(&mut r, &mut line).unwrap();
        assert!(n > 0, "fake stock never reported its detached child");
        if let Some(p) = line.trim().strip_prefix("child:") {
            break p.parse().unwrap();
        }
    };
    adb2.kill().unwrap();
    let _ = adb2.wait();
    // (Not waiting for EOF here: the fake's detached grandchild inherits the pipe handle here, unlike
    // the stock-like mode in the server test below.) Give a wrongly-scoped job time to act.
    drop(r);
    std::thread::sleep(Duration::from_secs(1));
    let alive = pid_alive(pid);
    let _ = Command::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .output();
    assert!(alive, "detached grandchild was killed with adb2");
}

/// Repro: a stock-like fake (clears inherit on its std handles, then starts a detached server,
/// exactly as adb.cpp:881-883/940-949) exits at once. The caller must see EOF promptly, as it does
/// when it runs that stock directly. Through adb2 the server inherits adb2's *original* stdout
/// handle (std passes stock a duplicate, adb2's original stays inheritable), so EOF never comes.
#[test]
fn server_started_by_stock_does_not_hold_the_callers_pipe() {
    let d = tempdir("srvpipe");
    let fake = fake_adb(&d);
    for via_adb2 in [false, true] {
        let mut c = Command::new(if via_adb2 {
            std::path::PathBuf::from(adb2_bin())
        } else {
            fake.clone()
        });
        c.hermetic();
        c.arg("start-server")
            .env("PATH", &*d)
            .env_remove("ADB2_STOCK_ADB")
            .env_remove("ADB2_PASSTHROUGH_DEPTH")
            .env("FAKE_STOCK_SERVER", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = c.spawn().unwrap();
        let mut r = std::io::BufReader::new(child.stdout.take().unwrap());
        let pid: u32 = loop {
            let mut line = String::new();
            assert!(std::io::BufRead::read_line(&mut r, &mut line).unwrap() > 0);
            if let Some(p) = line.trim().strip_prefix("server:") {
                break p.parse().unwrap();
            }
        };
        let eof = eof_within_10s(r);
        let _ = child.wait();
        // Only the server this test started, by pid.
        let _ = Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .output();
        assert!(
            eof,
            "via_adb2={via_adb2}: caller's stdout still open after stock exited"
        );
    }
}

#[test]
fn hardlink_of_adb2_named_adb_first_on_path_is_skipped_without_a_hop() {
    // Identity by file index sees the hardlink as adb2 and skips it, so stock is reached in one
    // hop (depth 1). Identity by path would run the link as a second adb2 first (depth 2).
    let run_dir = tempdir("hl-run");
    let me = run_dir.join("adb2.exe");
    std::fs::copy(adb2_bin(), &me).unwrap();
    let link_dir = tempdir("hl-link");
    std::fs::hard_link(&me, link_dir.join("adb.exe")).unwrap();
    let fake_dir = tempdir("hl-fake");
    fake_adb(&fake_dir);
    let path = format!("{};{}", link_dir.display(), fake_dir.display());
    let mut c = Command::new(&me);
    c.hermetic();
    c.arg("shell");
    let o = run_cmd(c, &path, &[]);
    assert!(
        out(&o).starts_with(&format!("{}\n", tag(&fake_dir))),
        "{}",
        err(&o)
    );
    assert!(out(&o).ends_with("depth:1\n"), "{}", out(&o));
}

#[test]
fn localappdata_android_sdk_is_the_last_resort() {
    let local = tempdir("localappdata");
    let tools = local.join("Android").join("Sdk").join("platform-tools");
    std::fs::create_dir_all(&tools).unwrap();
    fake_adb(&tools);
    let o = run(
        &["shell", "true"],
        "C:\\nonexistent-path",
        &[("LOCALAPPDATA", local.to_str().unwrap())],
    );
    assert!(o.status.success(), "{}", err(&o));
    assert!(out(&o).starts_with("platform-tools\n"), "{}", out(&o));
}

#[test]
fn empty_android_home_counts_as_unset() {
    let o = run(
        &["shell", "true"],
        "C:\\nonexistent-path",
        &[
            ("ANDROID_HOME", ""),
            ("ANDROID_SDK_ROOT", ""),
            ("LOCALAPPDATA", ""),
        ],
    );
    assert_eq!(o.status.code(), Some(1));
    let e = err(&o);
    assert!(e.contains("$ANDROID_HOME (unset)"), "{e}");
    assert!(e.contains("%LOCALAPPDATA%\\Android\\Sdk (unset)"), "{e}");
    assert!(!e.contains("platform-tools"), "{e}");
}
