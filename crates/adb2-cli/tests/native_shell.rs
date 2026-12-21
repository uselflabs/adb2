//! The native `shell` path of the adb2 binary against a scripted fake adb server, and its
//! fall-back to stock adb. Wire bytes: captures of stock adb 1.0.41 (bench/probes/capture_stock.py).

#[path = "../../adb2-core/tests/fake_server.rs"]
mod fake_server;

#[path = "support/hermetic.rs"]
mod hermetic;
use fake_server::*;
use hermetic::Hermetic;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const FEATURES_REQ: &[u8] = b"0022host-serial:emulator-5572:features";
const FEATURES_OK: &[u8] = b"OKAY0015shell_v2,cmd,stat_v2,abb";
const TPORT_REQ: &[u8] = b"001fhost:tport:serial:emulator-5572";
const TPORT_OK: &[u8] = b"OKAY\x01\0\0\0\0\0\0\0";
const CLOSE: &[u8] = b"\x04\0\0\0\0";
#[cfg(target_os = "macos")]
const STRERROR_0: &str = "Undefined error: 0";
#[cfg(all(unix, not(target_os = "macos")))]
const STRERROR_0: &str = "Success";
#[cfg(windows)]
const STRERROR_0: &str = "No error";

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
    let d = std::env::temp_dir().join(format!("adb2-native-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

/// A stock adb stand-in: proves it ran, and with which argv. Unix only: Windows has no shebang, so
/// its tests run with an empty PATH instead, where any decline is a visible "stock adb not found".
#[cfg(unix)]
fn fake_stock(dir: &Path) -> PathBuf {
    let p = dir.join("adb");
    std::fs::write(
        &p,
        "#!/bin/sh\necho STOCK\nfor a in \"$@\"; do echo \"arg:$a\"; done\nexit 9\n",
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

fn adb2(args: &[&str], envs: &[(&str, &str)], stdin: &[u8], stock_dir: &Path) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
    c.hermetic();
    c.args(args)
        // not env_clear(): Windows sockets need SystemRoot and friends
        .env_remove("ADB_SERVER_SOCKET")
        .env_remove("ANDROID_ADB_SERVER_ADDRESS")
        .env_remove("ANDROID_SERIAL")
        .env_remove("ADB2_JSON")
        .env_remove("ADB2_STOCK_ADB")
        .env("HOME", "/nonexistent-home") // no real SDK adb may be found (#105)
        .env_remove("ANDROID_HOME")
        .env("LOCALAPPDATA", "/nonexistent-localappdata")
        .env_remove("ANDROID_SDK_ROOT")
        .env_remove("ADB2_VIA_LOG")
        .env("PATH", stock_dir)
        .env("TERM", "xterm") // fixed: the service string carries it
        .envs(envs.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn().unwrap();
    let mut si = child.stdin.take().unwrap();
    let data = stdin.to_vec();
    let w = std::thread::spawn(move || {
        let _ = si.write_all(&data);
    });
    let o = child.wait_with_output().unwrap();
    let _ = w.join();
    o
}

fn features() -> Vec<Step> {
    vec![expect(FEATURES_REQ), send(FEATURES_OK)]
}

/// tport + service open, then the client's CLOSE_STDIN, then `data`.
fn shell(service: &[u8], data: Vec<Step>) -> Vec<Step> {
    let mut v = vec![
        expect(TPORT_REQ),
        send(TPORT_OK),
        expect(service),
        send(b"OKAY"),
        expect(CLOSE),
    ];
    v.extend(data);
    v
}

const SVC_ECHO: &[u8] = b"0020shell,v2,TERM=xterm,raw:echo a b";

#[test]
fn runs_natively_and_returns_device_exit_code_with_split_streams() {
    let t = tempdir("a");
    #[cfg(unix)]
    fake_stock(&t);
    let f = Fake::start_v(vec![
        features(),
        shell(
            SVC_ECHO,
            vec![send(
                b"\x01\x04\0\0\0a b\n\x02\x04\0\0\0err\n\x03\x01\0\0\0\x07",
            )],
        ),
    ]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &["-P", &port, "-s", "emulator-5572", "shell", "echo", "a b"],
        &[],
        b"",
        &t,
    );
    assert_eq!(
        (o.status.code(), &o.stdout[..], &o.stderr[..]),
        (Some(7), &b"a b\n"[..], &b"err\n"[..])
    );
    f.finish();
}

#[test]
fn stdin_is_forwarded() {
    let t = tempdir("b");
    #[cfg(unix)]
    fake_stock(&t);
    let f = Fake::start_v(vec![
        features(),
        vec![
            expect(TPORT_REQ),
            send(TPORT_OK),
            expect(b"001bshell,v2,TERM=xterm,raw:cat"),
            send(b"OKAY"),
            expect(b"\0\x03\0\0\0hi\n"),
            expect(CLOSE),
            send(b"\x01\x03\0\0\0hi\n\x03\x01\0\0\0\0"),
        ],
    ]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &["-P", &port, "-s", "emulator-5572", "shell", "cat"],
        &[],
        b"hi\n",
        &t,
    );
    assert_eq!((o.status.code(), &o.stdout[..]), (Some(0), &b"hi\n"[..]));
    f.finish();
}

#[cfg(unix)]
fn assert_ran_stock(o: &Output, argv: &[&str]) {
    let mut want = String::from("STOCK\n");
    for a in argv {
        want += &format!("arg:{a}\n");
    }
    assert_eq!(String::from_utf8_lossy(&o.stdout), want);
    assert_eq!(o.status.code(), Some(9));
}

#[cfg(unix)]
#[test]
fn server_not_running_goes_to_stock() {
    let t = tempdir("c");
    #[cfg(unix)]
    fake_stock(&t);
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port().to_string();
    drop(l);
    let argv = ["-P", port.as_str(), "-s", "emulator-5572", "shell", "true"];
    assert_ran_stock(&adb2(&argv, &[], b"", &t), &argv);
}

#[cfg(unix)]
#[test]
fn fail_from_server_goes_to_stock() {
    let t = tempdir("d");
    #[cfg(unix)]
    fake_stock(&t);
    let f = Fake::start_v(vec![vec![
        expect(FEATURES_REQ),
        send(b"FAIL0017device 'nope' not found"),
    ]]);
    let port = f.addr.port().to_string();
    let argv = ["-P", port.as_str(), "-s", "emulator-5572", "shell", "true"];
    assert_ran_stock(&adb2(&argv, &[], b"", &t), &argv);
    f.finish();
}

#[cfg(unix)]
#[test]
fn device_without_shell_v2_goes_to_stock() {
    let t = tempdir("e");
    #[cfg(unix)]
    fake_stock(&t);
    let f = Fake::start_v(vec![vec![expect(FEATURES_REQ), send(b"OKAY0003cmd")]]);
    let port = f.addr.port().to_string();
    let argv = ["-P", port.as_str(), "-s", "emulator-5572", "shell", "true"];
    assert_ran_stock(&adb2(&argv, &[], b"", &t), &argv);
    f.finish();
}

#[cfg(unix)]
#[test]
fn unsupported_server_spec_and_shell_flags_go_to_stock_without_connecting() {
    let t = tempdir("f");
    #[cfg(unix)]
    fake_stock(&t);
    for argv in [
        &["-L", "localfilesystem:/nonexistent", "shell", "true"][..],
        &["shell"][..],
        &["shell", "-T", "true"][..],
        &["push", "a", "b"][..],
    ] {
        // 127.0.0.1:1 would refuse; the point is stock ran with the untouched argv
        let o = adb2(argv, &[("ANDROID_ADB_SERVER_PORT", "1")], b"", &t);
        assert_ran_stock(&o, argv);
    }
}

#[test]
fn server_selection_env_and_flags_reach_the_fake() {
    for (name, args, envs) in [
        (
            "sock-env",
            vec![],
            vec![("ADB_SERVER_SOCKET", "tcp:127.0.0.1:{p}")],
        ),
        ("L", vec!["-L", "tcp:{p}"], vec![]),
        ("port-env", vec![], vec![("ANDROID_ADB_SERVER_PORT", "{p}")]),
        (
            "H-P",
            vec!["-H", "127.0.0.1", "-P", "{p}"],
            vec![("ADB_SERVER_SOCKET", "localfilesystem:/nonexistent")],
        ),
    ] {
        let t = tempdir(name);
        #[cfg(unix)]
        fake_stock(&t);
        let f = Fake::start_v(vec![
            features(),
            shell(SVC_ECHO, vec![send(b"\x01\x04\0\0\0a b\n\x03\x01\0\0\0\0")]),
        ]);
        let p = f.addr.port().to_string();
        let mut argv: Vec<String> = args.iter().map(|a| a.replace("{p}", &p)).collect();
        argv.extend(["-s", "emulator-5572", "shell", "echo", "a b"].map(String::from));
        let envs: Vec<(String, String)> = envs
            .iter()
            .map(|(k, v)| (k.to_string(), v.replace("{p}", &p)))
            .collect();
        let argv_ref: Vec<&str> = argv.iter().map(String::as_str).collect();
        let env_ref: Vec<(&str, &str)> =
            envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let o = adb2(&argv_ref, &env_ref, b"", &t);
        assert_eq!(
            (name, o.status.code(), &o.stdout[..]),
            (name, Some(0), &b"a b\n"[..])
        );
        f.finish();
    }
}

#[test]
fn stream_cut_without_exit_packet_exits_255() {
    let t = tempdir("g");
    #[cfg(unix)]
    fake_stock(&t);
    let f = Fake::start_v(vec![
        features(),
        shell(SVC_ECHO, vec![send(b"\x01\x04\0\0\0a b\n")]),
    ]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &["-P", &port, "-s", "emulator-5572", "shell", "echo", "a b"],
        &[],
        b"",
        &t,
    );
    assert_eq!((o.status.code(), &o.stdout[..]), (Some(255), &b"a b\n"[..]));
    f.finish();
}

#[test]
fn via_log_says_native_when_adb2_served_the_command() {
    let t = tempdir("via1");
    #[cfg(unix)]
    fake_stock(&t);
    let log = t.join("via.log");
    let f = Fake::start_v(vec![
        features(),
        shell(SVC_ECHO, vec![send(b"\x01\x04\0\0\0a b\n\x03\x01\0\0\0\0")]),
    ]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &["-P", &port, "-s", "emulator-5572", "shell", "echo", "a b"],
        &[("ADB2_VIA_LOG", log.to_str().unwrap())],
        b"",
        &t,
    );
    assert_eq!(o.stdout, b"a b\n");
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "native\n");
    f.finish();
}

#[cfg(unix)]
#[test]
fn via_log_says_stock_adb_for_passthrough_and_for_a_declined_native_attempt() {
    let t = tempdir("via2");
    #[cfg(unix)]
    fake_stock(&t);
    let log = t.join("via.log");
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port().to_string();
    drop(l); // native attempt is declined: server down
    let envs = [("ADB2_VIA_LOG", log.to_str().unwrap())];
    adb2(&["-P", &port, "-s", "x", "shell", "true"], &envs, b"", &t);
    adb2(&["push", "a", "b"], &envs, b"", &t);
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "stock-adb\nstock-adb\n"
    );
}

#[cfg(unix)]
#[test]
fn without_via_log_nothing_extra_is_written() {
    let t = tempdir("via3");
    #[cfg(unix)]
    fake_stock(&t);
    let o = adb2(&["push", "a", "b"], &[], b"", &t);
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "STOCK\narg:push\narg:a\narg:b\n"
    );
    assert!(!t.join("via.log").exists());
}

/// Windows has no stand-in stock: tests use an empty PATH, so a decline shows up as stderr text.
#[test]
fn slow_service_ok_is_waited_for_not_handed_to_stock() {
    // adbd runs the command before READY (adb.cpp:529-543); handing a timed-out request to stock
    // would run it twice.
    let t = tempdir("slow");
    let f = Fake::start_v(vec![
        features(),
        vec![
            expect(TPORT_REQ),
            send(TPORT_OK),
            expect(SVC_ECHO),
            Step::Sleep(5600),
            send(b"OKAY"),
            expect(CLOSE),
            send(b"\x01\x04\0\0\0a b\n\x03\x01\0\0\0\x00"),
        ],
    ]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &["-P", &port, "-s", "emulator-5572", "shell", "echo", "a b"],
        &[],
        b"",
        &t,
    );
    assert_eq!(
        (
            o.status.code(),
            &o.stdout[..],
            String::from_utf8_lossy(&o.stderr).into_owned()
        ),
        (Some(0), &b"a b\n"[..], String::new())
    );
    f.finish();
}

#[test]
fn failure_after_the_service_request_is_reported_not_retried() {
    // commandline.cpp:649-651: `error: <msg>`, return 1
    for (name, after) in [
        ("fail", vec![send(b"FAIL000bunknown svc")]),
        ("eof", vec![]),
    ] {
        let t = tempdir(name);
        let f = Fake::start_v(vec![
            features(),
            vec![expect(TPORT_REQ), send(TPORT_OK), expect(SVC_ECHO)]
                .into_iter()
                .chain(after)
                .collect(),
        ]);
        let port = f.addr.port().to_string();
        let log = t.join("via.log");
        let o = adb2(
            &["-P", &port, "-s", "emulator-5572", "shell", "echo", "a b"],
            &[("ADB2_VIA_LOG", log.to_str().unwrap())],
            b"",
            &t,
        );
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert_eq!((name, o.status.code(), o.stdout.len()), (name, Some(1), 0));
        let want = if name == "fail" {
            "error: unknown svc\n".to_owned()
        } else {
            // adb_status after a clean EOF: perror_str with errno 0 (adb_client.cpp:136-139)
            format!("error: protocol fault (couldn't read status): {STRERROR_0}\n")
        };
        assert_eq!(err, want, "{name}");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "native\n", "{name}");
        f.finish();
    }
}
