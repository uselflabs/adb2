//! `ADB2_INSTALL_INCREMENTAL` (#69) of the adb2 binary: which argument a recording stand-in for
//! stock adb receives, what sits beside it, and what is left behind. No device and no real adb.
//! The signed APK is adb2-proto's `apksigner` fixture.
#![cfg(unix)]

#[path = "support/hermetic.rs"]
mod hermetic;
use hermetic::Hermetic;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const APK: &[u8] = include_bytes!("../../adb2-proto/tests/fixtures/idsig/tiny.apk");
const IDSIG: &[u8] = include_bytes!("../../adb2-proto/tests/fixtures/idsig/tiny.apk.idsig");
/// Where Flutter puts the APK it installs, and where Gradle leaves the signature.
const FLUTTER: &str = "build/outputs/flutter-apk/app-debug.apk";
const GRADLE: &str = "build/outputs/apk/debug/app-debug.apk.idsig";

/// Records argv (NUL separated), its pid, and the last argument's bytes and `.idsig`. Then runs
/// `$THEN`, or exits 0.
const RECORD: &str = r#"#!/bin/sh
printf '%s\0' "$@" > "$REC/argv"
echo $$ > "$REC/pid"
for a in "$@"; do last="$a"; done
[ -f "$last" ] && cp "$last" "$REC/apk"
[ -f "$last.idsig" ] && cp "$last.idsig" "$REC/idsig"
eval "$THEN"
"#;

struct Fx(PathBuf);

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Fx {
    fn new(name: &str) -> Fx {
        let d = std::env::temp_dir().join(format!("adb2-inc-cli-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for sub in ["rec", "tmp", "bin"] {
            std::fs::create_dir_all(d.join(sub)).unwrap();
        }
        let d = std::fs::canonicalize(d).unwrap();
        let stock = d.join("bin/adb");
        std::fs::write(&stock, RECORD).unwrap();
        std::fs::set_permissions(&stock, std::fs::Permissions::from_mode(0o755)).unwrap();
        Fx(d)
    }

    fn put(&self, rel: impl AsRef<Path>, bytes: &[u8]) -> PathBuf {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
        p
    }

    /// The APK in Flutter's folder, its signature only in Gradle's.
    fn gradle(&self) -> PathBuf {
        self.put(GRADLE, IDSIG);
        self.put(FLUTTER, APK)
    }

    fn command<S: AsRef<OsStr>>(&self, args: &[S], setting: Option<&str>) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
        c.hermetic();
        self.configure(&mut c, args, setting);
        c
    }

    fn configure<S: AsRef<OsStr>>(&self, c: &mut Command, args: &[S], setting: Option<&str>) {
        c.args(args)
            .env("ADB2_STOCK_ADB", self.0.join("bin/adb"))
            .env("REC", self.0.join("rec"))
            .env("TMPDIR", self.0.join("tmp"))
            .env_remove("ADB2_VIA_LOG")
            .env_remove("THEN")
            .current_dir(&self.0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(v) = setting {
            c.env("ADB2_INSTALL_INCREMENTAL", v);
        }
    }

    fn run<S: AsRef<OsStr>>(&self, args: &[S], setting: Option<&str>) -> Output {
        self.command(args, setting).output().unwrap()
    }

    fn rec(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.0.join("rec").join(name)).ok()
    }

    /// The argv stock got.
    fn argv(&self) -> Vec<OsString> {
        let raw = self.rec("argv").expect("stock was not run");
        let raw = raw.strip_suffix(b"\0").unwrap_or(&raw);
        raw.split(|&b| b == 0)
            .map(|a| OsString::from_vec(a.to_vec()))
            .collect()
    }

    /// Staging folders adb2 left in its TMPDIR.
    fn left(&self) -> Vec<OsString> {
        std::fs::read_dir(self.0.join("tmp"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect()
    }

    /// The last argument is a staged copy of the APK: under TMPDIR, same name.
    fn assert_staged(&self, argv: &[OsString]) {
        let last = Path::new(argv.last().unwrap());
        assert!(last.starts_with(self.0.join("tmp")), "{last:?}");
        assert!(!last.exists(), "the staged file is still there: {last:?}");
        assert_eq!(self.left(), Vec::<OsString>::new());
    }
}

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn flutters_install_gets_the_apk_with_gradles_signature_beside_it() {
    let fx = Fx::new("flutter");
    let apk = fx.gradle();
    let mut args = os(&["-s", "SERIAL1", "install", "-t", "-r"]);
    args.push(apk.clone().into_os_string());
    let o = fx.run(&args, Some("1"));
    assert_eq!((o.status.code(), stderr(&o).as_str()), (Some(0), ""));
    let got = fx.argv();
    assert_eq!(got[..5], args[..5]);
    assert_eq!(got.len(), 6);
    assert_eq!(
        got[5].as_bytes().rsplit(|&b| b == b'/').next().unwrap(),
        b"app-debug.apk"
    );
    assert_eq!(fx.rec("apk").as_deref(), Some(APK));
    assert!(
        fx.rec("idsig").as_deref() == Some(IDSIG),
        "no or other .idsig"
    );
    fx.assert_staged(&got);
}

/// Stock ran on exactly `args`, and adb2 said `why` on stderr.
#[track_caller]
fn assert_not_used(fx: &Fx, args: &[&str], why: &str) {
    let o = fx.run(args, Some("1"));
    assert_eq!(o.status.code(), Some(0), "{args:?}");
    assert_eq!(
        stderr(&o),
        format!("adb2: incremental install not used: {why}\n"),
        "{args:?}"
    );
    assert!(o.stdout.is_empty(), "{args:?}: {:?}", o.stdout);
    assert_eq!(fx.argv(), os(args), "{args:?}");
    assert_eq!(fx.left(), Vec::<OsString>::new(), "{args:?}");
}

#[test]
fn every_reason_runs_stock_on_the_users_argument_with_one_stderr_line() {
    let fx = Fx::new("reasons");
    fx.put("plain/app.apk", APK);
    assert_not_used(
        &fx,
        &["install", "plain/app.apk"],
        "no .idsig found (Gradle writes one with enableV4Signing)",
    );
    assert_not_used(
        &fx,
        &["install", "--streaming", "plain/app.apk"],
        "option --streaming is not covered",
    );
    assert_not_used(
        &fx,
        &["install", "--user", "-x", "plain/app.apk"],
        "the value of --user is missing or not covered",
    );
    assert_not_used(
        &fx,
        &["install", "a.apk", "b.apk"],
        "it needs exactly one .apk, as the last argument",
    );
    assert_not_used(
        &fx,
        &["install", "-r"],
        "it needs exactly one .apk, as the last argument",
    );
    fx.put("empty.apk", b"");
    assert_not_used(
        &fx,
        &["install", "empty.apk"],
        "the APK is empty or not a file",
    );
    assert_not_used(
        &fx,
        &["install", "missing.apk"],
        "cannot read or stage it: No such file or directory (os error 2)",
    );
    // Gradle has a signature, of another build
    let mut other = APK.to_vec();
    other[0] ^= 1;
    fx.put(GRADLE, IDSIG);
    fx.put(FLUTTER, &other);
    assert_not_used(
        &fx,
        &["install", FLUTTER],
        "no .idsig of Gradle's matches the APK",
    );
    // a control character in a flag cannot add a line
    assert_not_used(
        &fx,
        &["install", "-a\nb", "plain/app.apk"],
        "option -a\\nb is not covered",
    );
}

#[test]
fn a_mismatched_idsig_beside_the_apk_is_staged_away_from_stock() {
    let fx = Fx::new("stale");
    let mut other = APK.to_vec();
    other[0] ^= 1;
    fx.put("app.apk", &other);
    fx.put("app.apk.idsig", IDSIG);
    let o = fx.run(&["install", "-r", "app.apk"], Some("1"));
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(
        stderr(&o),
        "adb2: incremental install not used: the .idsig beside the APK does not match it\n"
    );
    let got = fx.argv();
    assert_eq!(got[..2], os(&["install", "-r"]));
    assert!(fx.rec("apk").as_deref() == Some(&other[..]), "other bytes");
    assert_eq!(fx.rec("idsig"), None, "stock would use the stale .idsig");
    fx.assert_staged(&got);
}

#[test]
fn with_its_own_idsig_beside_it_stock_gets_the_users_path() {
    let fx = Fx::new("beside");
    fx.put("app.apk", APK);
    fx.put("app.apk.idsig", IDSIG);
    let o = fx.run(&["install", "-r", "app.apk"], Some("1"));
    assert_eq!((o.status.code(), stderr(&o).as_str()), (Some(0), ""));
    assert_eq!(fx.argv(), os(&["install", "-r", "app.apk"]));
    assert!(fx.rec("idsig").as_deref() == Some(IDSIG));
    assert_eq!(fx.left(), Vec::<OsString>::new());
}

/// The one JSON envelope; stderr stays empty.
#[track_caller]
fn envelope(o: &Output) -> serde_json::Value {
    assert_eq!(stderr(o), "");
    serde_json::from_slice(&o.stdout).expect("one JSON object")
}

#[test]
fn under_json_the_reason_is_fallback_reason_and_stderr_stays_empty() {
    let fx = Fx::new("json");
    fx.put("app.apk", APK);
    let o = fx.run(&["--json", "install", "app.apk"], Some("1"));
    let v = envelope(&o);
    assert_eq!(
        v["fallback_reason"],
        "incremental install not used: no .idsig found (Gradle writes one with enableV4Signing)"
    );
    assert_eq!(fx.argv(), os(&["install", "app.apk"]));

    let apk = fx.gradle();
    let o = fx.run(
        &[OsStr::new("--json"), "install".as_ref(), apk.as_os_str()],
        Some("1"),
    );
    let v = envelope(&o);
    assert_eq!(
        (v["ok"].as_bool(), v["via"].as_str()),
        (Some(true), Some("stock-adb"))
    );
    assert_eq!(v.get("fallback_reason"), None);
    assert!(fx.rec("idsig").as_deref() == Some(IDSIG));
    fx.assert_staged(&fx.argv());
}

#[test]
fn via_stock_turns_it_off() {
    let fx = Fx::new("via");
    let apk = fx.gradle();
    let o = fx.run(
        &[
            OsStr::new("--via"),
            "stock".as_ref(),
            "install".as_ref(),
            apk.as_os_str(),
        ],
        Some("1"),
    );
    assert_eq!((o.status.code(), stderr(&o).as_str()), (Some(0), ""));
    assert_eq!(fx.argv()[1], apk.as_os_str());
    assert_eq!(fx.rec("idsig"), None);
}

#[test]
fn it_works_under_the_name_adb_and_with_relative_paths_and_spaces() {
    let fx = Fx::new("asadb");
    let adb = fx.0.join("as/adb");
    std::fs::create_dir_all(adb.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_adb2"), &adb).unwrap();
    fx.put("my app/build/outputs/apk/free/debug/x.apk.idsig", IDSIG);
    fx.put("my app/build/outputs/flutter-apk/my app.apk", APK);
    let rel = "my app/build/outputs/flutter-apk/my app.apk";
    let mut c = Command::new(&adb);
    c.hermetic();
    fx.configure(
        &mut c,
        &["-s", "SERIAL1", "install", "-t", "-r", rel],
        Some("1"),
    );
    let o = c.env("ADB2_JSON", "1").output().unwrap();
    assert_eq!((o.status.code(), stderr(&o).as_str()), (Some(0), ""));
    assert!(o.stdout.is_empty(), "{:?}", o.stdout);
    let got = fx.argv();
    assert_eq!(got[..5], os(&["-s", "SERIAL1", "install", "-t", "-r"]));
    assert!(Path::new(&got[5]).ends_with("my app.apk"));
    assert!(fx.rec("idsig").as_deref() == Some(IDSIG));
    fx.assert_staged(&got);
}

#[test]
fn other_commands_are_silent_and_untouched() {
    let fx = Fx::new("other");
    fx.gradle();
    for args in [
        &["install-multiple", FLUTTER][..],
        &["push", FLUTTER, "/data/local/tmp/x.apk"],
        &["logcat", "-d"],
    ] {
        let o = fx.run(args, Some("1"));
        assert_eq!(
            (o.status.code(), stderr(&o).as_str()),
            (Some(0), ""),
            "{args:?}"
        );
        assert_eq!(fx.argv(), os(args), "{args:?}");
    }
}

/// Not merely the same argv: the same process (`exec`), nothing printed, nothing staged.
#[test]
fn without_the_setting_adb2_execs_stock_as_before() {
    let fx = Fx::new("off");
    let apk = fx.gradle();
    let args = [OsStr::new("install"), "-r".as_ref(), apk.as_os_str()];
    for setting in [
        None,
        Some(""),
        Some("0"),
        Some("true"),
        Some("1 "),
        Some("11"),
    ] {
        let child = fx.command(&args, setting).spawn().unwrap();
        let pid = child.id();
        let o = child.wait_with_output().unwrap();
        assert_eq!(
            (o.status.code(), stderr(&o).as_str()),
            (Some(0), ""),
            "{setting:?}"
        );
        let stock_pid = fx.rec("pid").unwrap();
        assert_eq!(
            String::from_utf8_lossy(&stock_pid).trim(),
            pid.to_string(),
            "{setting:?}"
        );
        assert_eq!(fx.argv(), args, "{setting:?}");
        assert_eq!(fx.rec("idsig"), None, "{setting:?}");
        assert_eq!(fx.left(), Vec::<OsString>::new(), "{setting:?}");
    }
}

#[test]
fn stocks_exit_status_and_output_bytes_pass_through() {
    let fx = Fx::new("bytes");
    let apk = fx.gradle();
    for code in [0, 1, 255] {
        let o = fx
            .command(&[OsStr::new("install"), apk.as_os_str()], Some("1"))
            .env(
                "THEN",
                format!("printf 'a\\0\\377b\\r\\nSuccess\\n'; printf 'e\\376' >&2; exit {code}"),
            )
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(code));
        assert_eq!(o.stdout, b"a\0\xffb\r\nSuccess\n");
        assert_eq!(o.stderr, b"e\xfe");
        fx.assert_staged(&fx.argv());
    }
}

#[test]
fn a_stock_killed_by_a_signal_takes_adb2_with_it_after_the_folder_is_gone() {
    let fx = Fx::new("killed");
    let apk = fx.gradle();
    let args = [OsStr::new("install"), apk.as_os_str()];
    for (name, n) in [
        ("TERM", libc::SIGTERM),
        ("KILL", libc::SIGKILL),
        ("INT", libc::SIGINT),
    ] {
        let mut c = fx.command(&args, Some("1"));
        default_signals(&mut c);
        let o = c.env("THEN", format!("kill -{name} $$")).output().unwrap();
        assert_eq!(o.status.signal(), Some(n), "{name}: {:?}", o.status);
        fx.assert_staged(&fx.argv());
    }
    // a core-dump signal is not raised again: the shell's 128 + n, as with --timeout
    let o = fx
        .command(&args, Some("1"))
        .env("THEN", "ulimit -c 0; kill -ABRT $$")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(128 + libc::SIGABRT), "{:?}", o.status);
    fx.assert_staged(&fx.argv());
}

/// A runner started in the background leaves SIGINT ignored, and adb2 keeps it that way.
fn default_signals(c: &mut Command) {
    // SAFETY: signal(2) is async-signal-safe and takes plain integers.
    unsafe {
        c.pre_exec(|| {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            libc::signal(libc::SIGTERM, libc::SIG_DFL);
            Ok(())
        });
    }
}

/// Sends `signal` to adb2 once stock is running on the staged APK.
fn signalled(fx: &Fx, args: &[&OsStr], signal: i32) -> Output {
    let _ = std::fs::remove_file(fx.0.join("rec/ready"));
    let mut c = fx.command(args, Some("1"));
    default_signals(&mut c);
    let child = c
        .env("THEN", "echo > \"$REC/ready\"; exec sleep 20")
        .spawn()
        .unwrap();
    let start = Instant::now();
    while fx.rec("ready").is_none() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "stock never started"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(fx.left().len(), 1, "the folder is there while stock runs");
    // SAFETY: plain kill(2) on the pid of the child this test spawned.
    unsafe { libc::kill(child.id() as i32, signal) };
    let o = child.wait_with_output().unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "stock was not signalled"
    );
    o
}

#[test]
fn ctrl_c_and_sigterm_reach_stock_and_remove_the_folder() {
    let fx = Fx::new("signals");
    let apk = fx.gradle();
    let args = [OsStr::new("install"), apk.as_os_str()];
    for n in [libc::SIGINT, libc::SIGTERM] {
        let o = signalled(&fx, &args, n);
        assert_eq!(o.status.signal(), Some(n), "{:?}", o.status);
        fx.assert_staged(&fx.argv());
    }
    let json = [OsStr::new("--json"), args[0], args[1]];
    let o = signalled(&fx, &json, libc::SIGTERM);
    let v = envelope(&o);
    assert_eq!(v["error"]["kind"], "interrupted", "{v}");
    fx.assert_staged(&fx.argv());
}

#[test]
fn a_timeout_stops_stock_and_removes_the_folder() {
    let fx = Fx::new("timeout");
    let apk = fx.gradle();
    let args = [
        OsStr::new("--timeout"),
        "1500".as_ref(),
        "install".as_ref(),
        apk.as_os_str(),
    ];
    let o = fx
        .command(&args, Some("1"))
        .env("THEN", "exec sleep 20")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(124));
    assert_eq!(stderr(&o), "adb2: timed out after 1500 ms\n");
    fx.assert_staged(&fx.argv());

    let json = [OsStr::new("--json"), args[0], args[1], args[2], args[3]];
    let o = fx
        .command(&json, Some("1"))
        .env("THEN", "exec sleep 20")
        .output()
        .unwrap();
    assert_eq!(envelope(&o)["error"]["kind"], "timeout");
    fx.assert_staged(&fx.argv());
}

/// APFS refuses such a name (EILSEQ), so the staged case is the next test, on Linux.
#[test]
fn a_non_utf8_argument_reaches_stock_byte_for_byte() {
    let fx = Fx::new("nonutf8-arg");
    let name = OsString::from_vec(b"no\xffsuch.apk".to_vec());
    let args = [OsString::from("install"), name];
    let o = fx.run(&args, Some("1"));
    assert_eq!(o.status.code(), Some(0));
    assert!(
        stderr(&o).starts_with("adb2: incremental install not used: cannot read or stage it: ")
    );
    assert_eq!(stderr(&o).lines().count(), 1);
    assert_eq!(fx.argv(), args);
}

#[cfg(target_os = "linux")]
#[test]
fn a_non_utf8_apk_name_is_staged_under_the_same_bytes() {
    let fx = Fx::new("nonutf8");
    let name = OsStr::from_bytes(b"a \xff.apk");
    let apk = fx.put(Path::new("x/outputs/flutter-apk").join(name), APK);
    fx.put("x/outputs/apk/debug/a.apk.idsig", IDSIG);
    let o = fx.run(&[OsStr::new("install"), apk.as_os_str()], Some("1"));
    assert_eq!((o.status.code(), stderr(&o).as_str()), (Some(0), ""));
    let got = fx.argv();
    assert_eq!(Path::new(&got[1]).file_name(), Some(name));
    assert!(fx.rec("idsig").as_deref() == Some(IDSIG));
    fx.assert_staged(&got);
}
