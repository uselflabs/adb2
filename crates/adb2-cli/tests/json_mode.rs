//! JSON mode (ADR-0003) of the adb2 binary against a scripted fake adb server: envelope shape,
//! `schema`, typed exit codes, `--json` placement, passthrough capture and refusals. Wire bytes
//! are captures of stock adb 1.0.41 (bench/probes/captures/{c,d,e,f,g}); the FAIL texts are
//! `transport.cpp:973-1071` at android-17.0.0_r2. Output is parsed with serde_json,
//! an independent decoder; `duration_ms` is only checked to be a number.

#[path = "../../adb2-core/tests/fake_server.rs"]
mod fake_server;

#[path = "support/hermetic.rs"]
mod hermetic;
use fake_server::*;
use hermetic::Hermetic;
use serde_json::{Value, json};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const DEVICES_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/c/conn2.s2c");
const DEVICES_L_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/d/conn2.c2s");
const DEVICES_L_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/d/conn2.s2c");
const EXEC_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/e/conn2.c2s");
const EXEC_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/e/conn2.s2c");
const NOSUCH_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/f/conn2.c2s");
const NOSUCH_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/f/conn2.s2c");
const MULTI_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/g/conn2.c2s");
const MULTI_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/g/conn2.s2c");
const TPORT_LEN: usize = 4 + 31;
const FEATURES_REQ: &[u8] = b"0022host-serial:emulator-5572:features";
const FEATURES_OK: &[u8] = b"OKAY0015shell_v2,cmd,stat_v2,abb";
const TPORT_REQ: &[u8] = b"001fhost:tport:serial:emulator-5572";
const TPORT_OK: &[u8] = b"OKAY\x01\0\0\0\0\0\0\0";
const CLOSE: &[u8] = b"\x04\0\0\0\0";
const SERIAL: &str = "emulator-5572";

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
    let d = std::env::temp_dir().join(format!("adb2-json-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

/// A stock stand-in that prints its argv and exits `code`.
#[cfg(unix)]
fn fake_stock(dir: &Path, code: i32) {
    let p = dir.join("adb");
    std::fs::write(
        &p,
        format!(
            "#!/bin/sh\necho STOCK\nfor a in \"$@\"; do echo \"arg:$a\"; done\necho oops >&2\nexit {code}\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn adb2(args: &[&str], envs: &[(&str, &str)], stdin: &[u8], stock_dir: &Path) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_adb2"));
    c.hermetic();
    c.args(args)
        .env_remove("ADB_SERVER_SOCKET")
        .env_remove("ANDROID_ADB_SERVER_ADDRESS")
        .env_remove("ANDROID_SERIAL")
        .env_remove("ADB2_JSON")
        .path_stock()
        .env("HOME", "/nonexistent-home") // no real SDK adb may be found (#105)
        .env_remove("ANDROID_HOME")
        .env("LOCALAPPDATA", "/nonexistent-localappdata")
        .env_remove("ANDROID_SDK_ROOT")
        .env_remove("ADB2_VIA_LOG")
        .env("PATH", stock_dir)
        .env("TERM", "xterm")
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

/// Parse the single envelope: stdout is exactly one JSON object and a newline, stderr is empty.
fn envelope(o: &Output) -> Value {
    assert!(
        o.stderr.is_empty(),
        "stderr: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(o.stdout.last(), Some(&b'\n'), "not newline-terminated");
    let body = &o.stdout[..o.stdout.len() - 1];
    assert!(!body.contains(&b'\n'), "envelope spans several lines");
    let v: Value = serde_json::from_slice(body).expect("stdout is one JSON object");
    assert_eq!(v["schema"], 1);
    assert!(v["duration_ms"].is_u64(), "{v}");
    v
}

fn features() -> Vec<Step> {
    vec![expect(FEATURES_REQ), send(FEATURES_OK)]
}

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

fn fail(msg: &str) -> Vec<u8> {
    format!("FAIL{:04x}{msg}", msg.len()).into_bytes()
}

#[test]
fn shell_device_exit_7_is_status_20_with_the_device_code_in_the_envelope() {
    let t = tempdir("s1");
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
        &["--json", "-P", &port, "-s", SERIAL, "shell", "echo", "a b"],
        &[],
        b"",
        &t,
    );
    assert_eq!(o.status.code(), Some(20));
    let v = envelope(&o);
    let want = json!({"schema":1,"op":"shell","ok":false,"via":"native","serial":SERIAL,
        "exit_code":7,"stdout":"a b\n","stderr":"err\n","status":20});
    for (k, w) in want.as_object().unwrap() {
        assert_eq!(&v[k], w, "{k} in {v}");
    }
    assert!(v.get("error").is_none(), "{v}");
    f.finish();
}

#[test]
fn shell_success_and_the_env_switch() {
    for (name, argv, env) in [
        ("flag", vec!["--json"], vec![]),
        ("env", vec![], vec![("ADB2_JSON", "1")]),
    ] {
        let t = tempdir(name);
        let f = Fake::start_v(vec![
            features(),
            shell(SVC_ECHO, vec![send(b"\x01\x04\0\0\0a b\n\x03\x01\0\0\0\0")]),
        ]);
        let port = f.addr.port().to_string();
        let mut a = argv.clone();
        a.extend(["-P", &port, "-s", SERIAL, "shell", "echo", "a b"]);
        let o = adb2(&a, &env, b"", &t);
        assert_eq!(o.status.code(), Some(0), "{name}");
        let v = envelope(&o);
        assert_eq!(
            (
                &v["ok"],
                &v["exit_code"],
                &v["stdout"],
                &v["stderr"],
                &v["status"]
            ),
            (
                &json!(true),
                &json!(0),
                &json!("a b\n"),
                &json!(""),
                &json!(0)
            ),
            "{name}"
        );
        f.finish();
    }
}

#[test]
fn non_utf8_output_is_base64_under_b64_field_names() {
    // the text field is replaced by <field>_b64 only when the bytes are not valid UTF-8
    let t = tempdir("s2");
    let f = Fake::start_v(vec![
        features(),
        shell(
            SVC_ECHO,
            vec![send(
                b"\x01\x03\0\0\0\xff\xfe\0\x02\x02\0\0\0ok\x03\x01\0\0\0\0",
            )],
        ),
    ]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &["--json", "-P", &port, "-s", SERIAL, "shell", "echo", "a b"],
        &[],
        b"",
        &t,
    );
    let v = envelope(&o);
    assert_eq!(v["stdout_b64"], "//4A");
    assert!(v.get("stdout").is_none(), "{v}");
    assert_eq!(v["stderr"], "ok");
    assert!(v.get("stderr_b64").is_none(), "{v}");
    f.finish();
}

#[test]
fn json_after_the_subcommand_reaches_the_device_untouched() {
    // ADR-0003 §2: the device sees `echo --json` and the output is NOT an envelope
    let t = tempdir("s3");
    let svc = b"0023shell,v2,TERM=xterm,raw:echo --json";
    let f = Fake::start_v(vec![
        features(),
        shell(svc, vec![send(b"\x01\x07\0\0\0--json\n\x03\x01\0\0\0\0")]),
    ]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &["-P", &port, "-s", SERIAL, "shell", "echo", "--json"],
        &[],
        b"",
        &t,
    );
    assert_eq!(
        (o.status.code(), &o.stdout[..]),
        (Some(0), &b"--json\n"[..])
    );
    f.finish();
    // and with the global flag too: it is stripped, the trailing one is kept
    let f = Fake::start_v(vec![
        features(),
        shell(svc, vec![send(b"\x03\x01\0\0\0\0")]),
    ]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &[
            "--json", "-P", &port, "-s", SERIAL, "shell", "echo", "--json",
        ],
        &[],
        b"",
        &t,
    );
    assert_eq!(envelope(&o)["exit_code"], 0);
    f.finish();
}

#[test]
fn device_selection_failures_are_typed() {
    // (name, features/tport script, argv after the port, kind, status)
    struct C {
        name: &'static str,
        script: Vec<Step>,
        args: Vec<&'static str>,
        kind: &'static str,
        status: i32,
        msg: String,
    }
    let unauth = "device unauthorized.\nThis adb server's $ADB_VENDOR_KEYS is not set\nTry 'adb kill-server' if that seems wrong.\nOtherwise check for a confirmation dialog on your device.";
    let cases = vec![
        // captures f and g (stock's exec-out, real server replies)
        C {
            name: "nosuch",
            script: vec![expect(NOSUCH_C2S), send(NOSUCH_S2C)],
            args: vec!["-s", "nosuch", "exec-out", "true"],
            kind: "device_not_found",
            status: 10,
            msg: "device 'nosuch' not found".into(),
        },
        C {
            name: "multi",
            script: vec![expect(MULTI_C2S), send(MULTI_S2C)],
            args: vec!["exec-out", "true"],
            kind: "multiple_devices",
            status: 11,
            msg: "more than one device/emulator".into(),
        },
        // shell: the device selection fails on the features query, before any service request
        C {
            name: "nodev",
            script: vec![
                expect(b"000dhost:features"),
                send(&fail("no devices/emulators found")),
            ],
            args: vec!["shell", "true"],
            kind: "no_device",
            status: 10,
            msg: "no devices/emulators found".into(),
        },
        C {
            name: "unauth",
            script: vec![expect(FEATURES_REQ), send(&fail(unauth))],
            args: vec!["-s", SERIAL, "shell", "true"],
            kind: "unauthorized",
            status: 12,
            msg: unauth.into(),
        },
        C {
            name: "offline",
            script: vec![expect(FEATURES_REQ), send(&fail("device offline"))],
            args: vec!["-s", SERIAL, "shell", "true"],
            kind: "offline",
            status: 13,
            msg: "device offline".into(),
        },
        // devices: the server's own FAIL
        C {
            name: "devfail",
            script: vec![expect(DEVICES_L_C2S), send(&fail("unknown svc"))],
            args: vec!["devices"],
            kind: "server",
            status: 14,
            msg: "unknown svc".into(),
        },
    ];
    for c in cases {
        let t = tempdir(c.name);
        #[cfg(unix)]
        fake_stock(&t, 9);
        let f = Fake::start_v(vec![c.script]);
        let port = f.addr.port().to_string();
        let mut argv = vec!["--json", "-P", port.as_str()];
        argv.extend(c.args.iter().copied());
        let o = adb2(&argv, &[], b"", &t);
        assert_eq!(o.status.code(), Some(c.status), "{}", c.name);
        let v = envelope(&o);
        assert_eq!(v["ok"], false, "{}", c.name);
        assert_eq!(v["via"], "native", "{}", c.name);
        assert_eq!(
            v["op"],
            c.args
                .iter()
                .find(|a| ["shell", "exec-out", "devices"].contains(a))
                .copied()
                .unwrap()
        );
        assert_eq!(v["error"]["kind"], c.kind, "{}", c.name);
        assert_eq!(v["error"]["message"], c.msg.as_str(), "{}", c.name);
        assert_eq!(v["status"], c.status, "{}", c.name);
        assert!(v.get("exit_code").is_none(), "{}: {v}", c.name);
        f.finish();
    }
}

#[test]
fn failure_after_the_service_request_is_reported_not_retried() {
    let t = tempdir("after");
    #[cfg(unix)]
    fake_stock(&t, 9);
    let mut script = vec![
        expect(&EXEC_C2S[..TPORT_LEN]),
        send(&EXEC_S2C[..12]),
        expect(&EXEC_C2S[TPORT_LEN..]),
    ];
    script.push(send(b"FAIL000bunknown svc"));
    let f = Fake::start_v(vec![script]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &[
            "--json",
            "-P",
            &port,
            "-s",
            "emulator-5574",
            "exec-out",
            "echo",
            "a b",
            "c'd",
        ],
        &[],
        b"",
        &t,
    );
    let v = envelope(&o);
    assert_eq!(v["via"], "native");
    assert_eq!(v["error"]["kind"], "server");
    assert_eq!(v["error"]["message"], "unknown svc");
    assert_eq!(o.status.code(), Some(14));
    f.finish();
}

#[test]
fn exec_out_envelope_carries_the_bytes() {
    let t = tempdir("e1");
    let script = |after: Vec<Step>| {
        let mut v = vec![
            expect(&EXEC_C2S[..TPORT_LEN]),
            send(&EXEC_S2C[..12]),
            expect(&EXEC_C2S[TPORT_LEN..]),
            send(b"OKAY"),
        ];
        v.extend(after);
        v
    };
    let argv = |port: &str| {
        vec![
            "--json".to_string(),
            "-P".into(),
            port.to_string(),
            "-s".into(),
            "emulator-5574".into(),
            "exec-out".into(),
            "echo".into(),
            "a b".into(),
            "c'd".into(),
        ]
    };
    for (name, body, key, want) in [
        ("text", &b"a b c'd\n"[..], "stdout", json!("a b c'd\n")),
        (
            "bin",
            &b"\x89PNG\r\n\x1a\n\0\xff"[..],
            "stdout_b64",
            json!("iVBORw0KGgoA/w=="),
        ),
    ] {
        let f = Fake::start_v(vec![script(vec![send(body)])]);
        let port = f.addr.port().to_string();
        let a = argv(&port);
        let a: Vec<&str> = a.iter().map(String::as_str).collect();
        let o = adb2(&a, &[], b"", &t);
        assert_eq!(o.status.code(), Some(0), "{name}");
        let v = envelope(&o);
        assert_eq!(v[key], want, "{name}: {v}");
        assert_eq!(
            (&v["op"], &v["ok"], &v["via"], &v["serial"]),
            (
                &json!("exec-out"),
                &json!(true),
                &json!("native"),
                &json!("emulator-5574")
            )
        );
        assert!(
            v.get("exit_code").is_none() && v.get("stderr").is_none(),
            "{v}"
        );
        f.finish();
    }
}

#[test]
fn json_devices_without_l_asks_for_devices_l_and_fills_info() {
    // #99: `--json devices` sends host:devices-l (adb.cpp:1402-1412) so `info` carries
    // model/product/device/transport_id; `raw` is the long-form reply it got.
    let t = tempdir("d99");
    let f = Fake::start_v(vec![vec![expect(DEVICES_L_C2S), send(DEVICES_L_S2C)]]);
    let port = f.addr.port().to_string();
    let o = adb2(&["--json", "-P", &port, "devices"], &[], b"", &t);
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let v = envelope(&o);
    assert_eq!(
        v["devices"][0]["info"],
        json!({"product":"sdk_gphone64_arm64","model":"sdk_gphone64_arm64","device":"emu64a","transport_id":1})
    );
    assert_eq!(v["raw"].as_str().unwrap().as_bytes(), &DEVICES_L_S2C[8..]);
    f.finish();
}

fn review_long(line: &str) -> Value {
    let t = tempdir("r120");
    let reply = format!("OKAY{:04x}{line}\n", line.len() + 1);
    let f = Fake::start_v(vec![vec![expect(DEVICES_L_C2S), send(reply.as_bytes())]]);
    let port = f.addr.port().to_string();
    let o = adb2(&["--json", "-P", &port, "devices"], &[], b"", &t);
    f.finish();
    envelope(&o)
}

#[test]
fn json_devices_long_form_edge_lines() {
    // serial with a space (usb_linux.cpp:548-559 only trims)
    let v = review_long(&format!("{:<22} device usb:1-1 transport_id:3", "ABC 123"));
    let d = &v["devices"][0];
    assert_eq!(
        (&d["serial"], &d["state"]),
        (&json!("ABC 123"), &json!("device"))
    );
    assert_eq!(d["info"], json!({"usb":"usb:1-1","transport_id":3}));
    // values with spaces (transport.cpp:1402-1407 sanitizes only '\n')
    let v = review_long(&format!(
        "{:<22} device product:my prod model:M device:d transport_id:1",
        "emulator-5554"
    ));
    let d = &v["devices"][0];
    assert_eq!(d["state"], "device");
    assert_eq!(d["info"]["product"], "my prod");
    // macOS: devpath == serial, no usb: prefix
    let v = review_long(&format!(
        "{:<22} device XYZ product:p model:M device:d transport_id:2",
        "XYZ"
    ));
    let d = &v["devices"][0];
    assert_eq!(
        (&d["serial"], &d["state"]),
        (&json!("XYZ"), &json!("device"))
    );
    assert_eq!(d["info"]["usb"], "XYZ");
}

#[test]
fn devices_envelope_lists_entries() {
    let t = tempdir("d1");
    // a server that answers devices-l with the short form: parsed, info stays empty
    let f = Fake::start_v(vec![vec![expect(DEVICES_L_C2S), send(DEVICES_S2C)]]);
    let port = f.addr.port().to_string();
    let o = adb2(&["--json", "-P", &port, "devices"], &[], b"", &t);
    assert_eq!(o.status.code(), Some(0));
    let v = envelope(&o);
    assert_eq!(
        (&v["op"], &v["ok"], &v["via"]),
        (&json!("devices"), &json!(true), &json!("native"))
    );
    assert_eq!(
        v["devices"],
        json!([
            {"serial":"emulator-5568","state":"device","info":{}},
            {"serial":"emulator-5574","state":"device","info":{}},
        ])
    );
    f.finish();

    let f = Fake::start_v(vec![vec![expect(DEVICES_L_C2S), send(DEVICES_L_S2C)]]);
    let port = f.addr.port().to_string();
    let o = adb2(&["--json", "-P", &port, "devices", "-l"], &[], b"", &t);
    let v = envelope(&o);
    let first = &v["devices"][0];
    assert_eq!(
        (&first["serial"], &first["state"]),
        (&json!("emulator-5568"), &json!("device"))
    );
    assert_eq!(
        first["info"],
        json!({"product":"sdk_gphone64_arm64","model":"sdk_gphone64_arm64","device":"emu64a","transport_id":1})
    );
    f.finish();

    // kCsNoPerm: the state has spaces and a url (the line of adb2-proto's parse_devices test, `append_transport` transport.cpp:1478-1505);
    // parsed from the right by adb2-proto
    let line = "0123456789ABCDEF       no permissions (user in plugdev group; are your udev rules wrong?); see [https://developer.android.com/r/studio-ui/device-permission-help] usb:1-1 product:p model:M device:d transport_id:5";
    let reply = format!("OKAY{:04x}{line}\n", line.len() + 1);
    let f = Fake::start_v(vec![vec![expect(DEVICES_L_C2S), send(reply.as_bytes())]]);
    let port = f.addr.port().to_string();
    let v = envelope(&adb2(
        &["--json", "-P", &port, "devices", "-l"],
        &[],
        b"",
        &t,
    ));
    let d = &v["devices"][0];
    assert_eq!(d["serial"], "0123456789ABCDEF");
    assert_eq!(
        d["state"],
        "no permissions (user in plugdev group; are your udev rules wrong?); see [https://developer.android.com/r/studio-ui/device-permission-help]"
    );
    assert_eq!(
        d["info"],
        json!({"usb":"usb:1-1","product":"p","model":"M","device":"d","transport_id":5})
    );
    assert_eq!(v["raw"], format!("{line}\n"));
    f.finish();

    // a reply that is not UTF-8 keeps its bytes under raw_b64
    let f = Fake::start_v(vec![vec![
        expect(DEVICES_L_C2S),
        send(b"OKAY0004\xff\xfe\xfd\n"),
    ]]);
    let port = f.addr.port().to_string();
    let v = envelope(&adb2(&["--json", "-P", &port, "devices"], &[], b"", &t));
    assert_eq!(v["raw_b64"], "//79Cg==");
    assert!(v.get("raw").is_none(), "{v}");
    f.finish();

    // no device: an empty list, not an error (stock prints just the header)
    let f = Fake::start_v(vec![vec![expect(DEVICES_L_C2S), send(b"OKAY0000")]]);
    let port = f.addr.port().to_string();
    let v = envelope(&adb2(&["--json", "-P", &port, "devices"], &[], b"", &t));
    assert_eq!((&v["ok"], &v["devices"]), (&json!(true), &json!([])));
    f.finish();
}

#[cfg(unix)]
#[test]
fn passthrough_is_captured_labelled_and_never_sees_our_flag() {
    for (code, status, ok) in [(0, 0, true), (9, 20, false)] {
        let t = tempdir(&format!("p{code}"));
        fake_stock(&t, code);
        let o = adb2(
            &["--json", "-s", "x", "install", "--json", "a.apk"],
            &[],
            b"",
            &t,
        );
        assert_eq!(o.status.code(), Some(status));
        let v = envelope(&o);
        assert_eq!(v["via"], "stock-adb");
        assert_eq!(v["op"], "install");
        assert_eq!(
            (&v["ok"], &v["exit_code"], &v["status"]),
            (&json!(ok), &json!(code), &json!(status))
        );
        // `--json` before the subcommand is stripped, the one after it is the device's
        assert_eq!(
            v["stdout"],
            "STOCK\narg:-s\narg:x\narg:install\narg:--json\narg:a.apk\n"
        );
        assert_eq!(v["stderr"], "oops\n");
        assert!(v.get("error").is_none(), "{v}");
    }
}

#[cfg(unix)]
#[test]
fn a_declined_native_op_runs_stock_under_json_too() {
    // server down: stock would start it; same decision in JSON mode, labelled stock-adb
    let t = tempdir("down");
    fake_stock(&t, 0);
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port().to_string();
    drop(l);
    let o = adb2(&["--json", "-P", &port, "devices"], &[], b"", &t);
    let v = envelope(&o);
    assert_eq!(
        (&v["via"], &v["op"], &v["exit_code"]),
        (&json!("stock-adb"), &json!("devices"), &json!(0))
    );
    assert!(v["stdout"].as_str().unwrap().contains("arg:devices"), "{v}");
}

#[cfg(unix)]
#[test]
fn stock_missing_is_a_typed_error_envelope() {
    let t = tempdir("nostock"); // empty PATH dir: no adb
    let o = adb2(&["--json", "install", "a.apk"], &[], b"", &t);
    assert_eq!(o.status.code(), Some(14));
    let v = envelope(&o);
    assert_eq!(
        (&v["ok"], &v["via"], &v["error"]["kind"]),
        (&json!(false), &json!("stock-adb"), &json!("stock_adb"))
    );
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("stock adb not found"),
        "{v}"
    );
}

#[cfg(unix)]
fn closed_port() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port().to_string()
}

#[cfg(unix)]
#[test]
fn unbounded_commands_are_refused_with_usage_and_stock_never_runs() {
    let t = tempdir("refuse");
    fake_stock(&t, 0);
    let port = closed_port();
    let cases: &[&[&str]] = &[
        &["shell"],
        &["-s", "x", "shell"],
        // shell with options only is still interactive (commandline.cpp:755, getopt "+e:ntTx")
        &["shell", "-T"],
        &["shell", "-x"],
        &["shell", "-tt"],
        &["shell", "-n"],
        &["shell", "-e", "x"],
        &["shell", "-Tn", "-e", "none"],
        &["shell", "--"],
        // an empty command is an interactive login shell too (commandline.cpp:796-800,
        // shell_service.cpp:387-389)
        &["shell", ""],
        &["shell", "-T", ""],
        // two `-t` force the pty even with no terminal, so this one is a session whatever stdin is
        &["shell", "-xTtt"],
        &["exec-out", ""],
        &["logcat"],
        &["logcat", "-v", "time"],
        &["logcat", "-m", "5"],
        &["logcat", "--max-count=5"],
        &["logcat", "-e", "-d"],      // -e takes a value: "-d" is the regex
        &["logcat", "--regex", "-d"], // so does the long form (logcat.cpp:655-683)
        &["logcat", "--format", "-c"],
        &["logcat", "*:S"],
        &["lolcat"],
        &["longcat"],
        &["track-devices"],
        &["track-app"],
        &["track-jdwp"],
        &["jdwp"],
        &["wait-for-device"],
        &["-d", "wait-for-usb-recovery"],
        &["mdns", "track-services", "--proto-text"],
        &["pair", "127.0.0.1:1"], // no code: prompts on stdin (commandline.cpp:1789-1797)
        &["backup", "-all"],
        &["restore", "x.ab"],
        &["raw", "shell:"],
        &["server"],
        &["nodaemon", "server"],
        &["--one-device", "x", "fork-server", "server"],
    ];
    for c in cases {
        let mut argv = vec!["--json", "-P", &port];
        argv.extend(*c);
        let o = adb2(&argv, &[], b"", &t);
        assert_eq!(o.status.code(), Some(2), "{c:?}");
        let v = envelope(&o);
        assert_eq!(
            (&v["ok"], &v["error"]["kind"], &v["status"]),
            (&json!(false), &json!("usage"), &json!(2)),
            "{c:?}"
        );
        assert!(
            v["error"]["message"].as_str().unwrap().contains("--json"),
            "{c:?}: {v}"
        );
        assert!(
            v.get("via").is_none() && !v.to_string().contains("STOCK"),
            "{c:?}: {v}"
        );
    }
    // bounded forms of the same commands are served: stock runs (fake, exit 0), status 0
    let bounded: &[&[&str]] = &[
        &["logcat", "-d"],
        &["logcat", "-dv", "time"],
        &["logcat", "-t", "5"],
        &["logcat", "-t5"],
        &["logcat", "--clear"],
        &["logcat", "-c"],
        &["logcat", "-g"],
        &["logcat", "-S"],
        &["logcat", "-L"],
        &["logcat", "-G", "16M"],
        &["logcat", "-p"],
        &["logcat", "--prune"],
        &["logcat", "-P", "1000 *:S"],
        &["logcat", "--tail=5"],
        &["logcat", "--tail", "5"],
        &["logcat", "-b", "main", "-d"],
        &["shell", "-n", "echo", "x"],
        &["shell", "ls"],
        &["shell", "-T", "ls"],
        &["shell", "-e", "x", "ls"],
        &["shell", "--", "ls"],
        // stdin is a pipe here: stock exits "-x only supports allocating a pty" (rc 1,
        // `client/commandline.cpp:783-788`, android-17.0.0_r2) and adb2 hands it to stock, it
        // does not call it an interactive shell. With a terminal on stdin these are sessions.
        &["shell", "-xTt"],
        &["shell", "-x", "-T", "-t"],
        &["pair", "127.0.0.1:1", "123456"],
        &["mdns", "services"],
    ];
    for c in bounded {
        let mut argv = vec!["--json", "-P", &port];
        argv.extend(*c);
        let o = adb2(&argv, &[], b"", &t);
        assert_eq!(o.status.code(), Some(0), "{c:?}");
        assert_eq!(envelope(&o)["via"], "stock-adb", "{c:?}");
    }
}

#[test]
fn a_silent_server_is_a_timeout_not_a_hang() {
    // accepts, never answers: the 5 s setup timeout, status 30
    let t = tempdir("silent");
    #[cfg(unix)]
    fake_stock(&t, 9);
    let f = Fake::start(vec![vec![Step::Sleep(5600)]]);
    let port = f.addr.port().to_string();
    let o = adb2(&["--json", "-P", &port, "devices"], &[], b"", &t);
    assert_eq!(o.status.code(), Some(30));
    let v = envelope(&o);
    assert_eq!(
        (&v["ok"], &v["error"]["kind"], &v["status"]),
        (&json!(false), &json!("timeout"), &json!(30))
    );
    drop(f);
}

// --- stream cut mid-output -------------------------------------------------------------------

#[test]
fn shell_stream_cut_without_an_exit_packet_is_a_protocol_error_not_a_device_code() {
    let t = tempdir("cut");
    let f = Fake::start_v(vec![
        features(),
        shell(SVC_ECHO, vec![send(b"\x01\x04\0\0\0a b\n")]),
    ]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &["--json", "-P", &port, "-s", SERIAL, "shell", "echo", "a b"],
        &[],
        b"",
        &t,
    );
    assert_eq!(o.status.code(), Some(14));
    let v = envelope(&o);
    assert_eq!(v["error"]["kind"], "protocol", "{v}");
    assert_eq!(
        (&v["ok"], &v["status"], &v["stdout"]),
        (&json!(false), &json!(14), &json!("a b\n"))
    );
    assert!(v.get("exit_code").is_none(), "{v}");
    f.finish();
    // plain mode keeps stock's 255 (commandline.cpp:298)
    let f = Fake::start_v(vec![
        features(),
        shell(SVC_ECHO, vec![send(b"\x01\x04\0\0\0a b\n")]),
    ]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &["-P", &port, "-s", SERIAL, "shell", "echo", "a b"],
        &[],
        b"",
        &t,
    );
    assert_eq!((o.status.code(), &o.stdout[..]), (Some(255), &b"a b\n"[..]));
    f.finish();
}

#[test]
fn a_real_device_exit_255_stays_a_command_failure() {
    let t = tempdir("e255");
    let f = Fake::start_v(vec![
        features(),
        shell(SVC_ECHO, vec![send(b"\x03\x01\0\0\0\xff")]),
    ]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &["--json", "-P", &port, "-s", SERIAL, "shell", "echo", "a b"],
        &[],
        b"",
        &t,
    );
    assert_eq!(o.status.code(), Some(20));
    let v = envelope(&o);
    assert_eq!((&v["exit_code"], &v["status"]), (&json!(255), &json!(20)));
    assert!(v.get("error").is_none(), "{v}");
    f.finish();
}

#[cfg(unix)]
#[test]
fn exec_out_reset_mid_stream_is_a_protocol_error_with_the_partial_output() {
    let t = tempdir("xreset");
    let f = Fake::start_v(vec![vec![
        expect(&EXEC_C2S[..TPORT_LEN]),
        send(&EXEC_S2C[..12]),
        expect(&EXEC_C2S[TPORT_LEN..]),
        send(b"OKAYpartial"),
        Step::Sleep(100),
        Step::Reset,
    ]]);
    let port = f.addr.port().to_string();
    let argv = [
        "-P",
        &port,
        "-s",
        "emulator-5574",
        "exec-out",
        "echo",
        "a b",
        "c'd",
    ];
    let mut j = vec!["--json"];
    j.extend(argv);
    let o = adb2(&j, &[], b"", &t);
    assert_eq!(o.status.code(), Some(14));
    let v = envelope(&o);
    assert_eq!(v["error"]["kind"], "protocol", "{v}");
    assert_eq!(
        (&v["stdout"], &v["truncated"]),
        (&json!("partial"), &json!(true))
    );
    f.finish();
}

// --- passthrough: same failure, same code -----------------------------------------------------

#[cfg(unix)]
fn fake_stock_says(dir: &Path, stderr: &str, code: i32) {
    let p = dir.join("adb");
    std::fs::write(dir.join("msg.txt"), format!("{stderr}\n")).unwrap();
    // shell builtins only: the test PATH holds nothing but this directory
    std::fs::write(
        &p,
        format!(
            "#!/bin/sh\nwhile IFS= read -r l; do echo \"$l\" >&2; done < \"{}\"\nexit {code}\n",
            dir.join("msg.txt").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn a_failed_passthrough_run_gets_the_typed_status_of_its_error_line() {
    let unauth = "error: device unauthorized.\nThis adb server's $ADB_VENDOR_KEYS is not set\nTry 'adb kill-server' if that seems wrong.\nOtherwise check for a confirmation dialog on your device.";
    for (name, stderr, kind, status) in [
        (
            "nosuch",
            "adb: device 'nosuch' not found",
            "device_not_found",
            10,
        ),
        (
            "nodev",
            "error: no devices/emulators found",
            "no_device",
            10,
        ),
        ("nodev2", "adb: no devices/emulators found", "no_device", 10),
        (
            "multi",
            "adb: more than one device/emulator",
            "multiple_devices",
            11,
        ),
        ("unauth", unauth, "unauthorized", 12),
        ("offline", "error: device offline", "offline", 13),
    ] {
        let t = tempdir(name);
        fake_stock_says(&t, stderr, 1);
        let o = adb2(&["--json", "-s5555", "get-state"], &[], b"", &t);
        assert_eq!(o.status.code(), Some(status), "{name}");
        let v = envelope(&o);
        assert_eq!(v["via"], "stock-adb", "{name}");
        assert_eq!(v["error"]["kind"], kind, "{name}: {v}");
        assert_eq!(
            (&v["exit_code"], &v["status"], &v["ok"]),
            (&json!(1), &json!(status), &json!(false)),
            "{name}"
        );
        assert_eq!(v["stderr"], format!("{stderr}\n"), "{name}");
    }
    // an unrecognised line stays a plain command failure; success is never reclassified
    for (stderr, code, status) in [
        ("adb: failed to stat x: No such file", 1, 20),
        ("adb: device offline", 0, 0),
    ] {
        let t = tempdir("other");
        fake_stock_says(&t, stderr, code);
        let o = adb2(&["--json", "install", "x"], &[], b"", &t);
        assert_eq!(o.status.code(), Some(status), "{stderr}");
        assert!(envelope(&o).get("error").is_none(), "{stderr}");
    }
}

// --- ADB2_JSON rule ------------------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn adb2_json_is_on_only_for_exactly_1() {
    for (val, on) in [
        ("1", true),
        ("0", false),
        ("", false),
        ("true", false),
        ("yes", false),
        ("no", false),
        ("off", false),
        ("false", false),
    ] {
        let t = tempdir("envrule");
        fake_stock(&t, 9);
        let o = adb2(&["install", "x"], &[("ADB2_JSON", val)], b"", &t);
        if on {
            assert_eq!(o.status.code(), Some(20), "ADB2_JSON={val:?}");
            assert_eq!(envelope(&o)["via"], "stock-adb");
        } else {
            // plain: stock's own bytes and exit status
            assert_eq!(o.status.code(), Some(9), "ADB2_JSON={val:?}");
            assert!(
                String::from_utf8_lossy(&o.stdout).starts_with("STOCK\n"),
                "ADB2_JSON={val:?}"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn adb2_json_is_ignored_when_installed_as_adb_but_the_flag_still_works() {
    let t = tempdir("asadb");
    let bin = t.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_adb2"), bin.join("adb")).unwrap();
    let stock = t.join("stock");
    std::fs::create_dir_all(&stock).unwrap();
    fake_stock(&stock, 9);
    let run = |args: &[&str], envs: &[(&str, &str)]| {
        Command::new(bin.join("adb"))
            .hermetic()
            .path_stock()
            .args(args)
            .env("PATH", &stock)
            .env("ADB2_JSON", "1")
            .envs(envs.iter().copied())
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let o = run(&["install", "x"], &[]);
    assert_eq!(o.status.code(), Some(9));
    assert!(String::from_utf8_lossy(&o.stdout).starts_with("STOCK\n"));
    // explicit --json is always honoured
    let o = run(&["--json", "install", "x"], &[]);
    assert_eq!(o.status.code(), Some(20));
    assert_eq!(envelope(&o)["via"], "stock-adb");
    // also under the name adb.exe's basename logic: any other name honours the variable
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_adb2"), bin.join("adb2x")).unwrap();
    let o = Command::new(bin.join("adb2x"))
        .hermetic()
        .path_stock()
        .args(["install", "x"])
        .env("PATH", &stock)
        .env("ADB2_JSON", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(20));
}

// --- signals ---------------------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn sigterm_to_adb2_is_forwarded_to_the_captured_stock() {
    let t = tempdir("sig");
    let marker = t.join("marker");
    let p = t.join("adb");
    std::fs::write(
        &p,
        format!(
            "#!/bin/sh\necho started\nsleep 2\ntouch {}\n",
            marker.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .path_stock()
        .args(["--json", "install", "x"])
        .env("PATH", format!("{}:/bin:/usr/bin", t.display()))
        .env_remove("ADB2_JSON")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(400));
    // SAFETY: plain kill(2) on the pid of the child this test spawned.
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    let o = child.wait_with_output().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2300));
    assert!(!marker.exists(), "stock kept running after SIGTERM to adb2");
    assert_eq!(o.status.code(), Some(143));
    let v = envelope(&o);
    assert_eq!(
        (&v["error"]["kind"], &v["status"]),
        (&json!("interrupted"), &json!(143))
    );
    assert_eq!(v["stdout"], "started\n");
}

// --- output cap -------------------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn captured_output_beyond_the_cap_kills_stock_and_reports_output_limit() {
    let t = tempdir("cap");
    let p = t.join("adb");
    // an endless stream: only the cap and the kill can end this run
    std::fs::write(
        &p,
        "#!/bin/sh\nwhile true; do echo xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx; done\n",
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    let o = adb2(
        &["--json", "install", "x"],
        &[("ADB2_MAX_OUTPUT_BYTES", "5000")],
        b"",
        &t,
    );
    assert_eq!(o.status.code(), Some(14));
    let v = envelope(&o);
    assert_eq!(v["error"]["kind"], "output_limit", "{v}");
    assert_eq!(
        (&v["truncated"], &v["status"], &v["via"]),
        (&json!(true), &json!(14), &json!("stock-adb"))
    );
    assert!(
        v.get("stdout").is_none() && v.get("stdout_b64").is_none(),
        "{v}"
    );
}

#[test]
fn native_output_beyond_the_cap_is_output_limit_too() {
    let t = tempdir("ncap");
    let blob: Vec<u8> = (0..200_000u32).map(|i| b'a' + (i % 26) as u8).collect();
    let f = Fake::start_v(vec![vec![
        expect(&EXEC_C2S[..TPORT_LEN]),
        send(&EXEC_S2C[..12]),
        expect(&EXEC_C2S[TPORT_LEN..]),
        send(b"OKAY"),
        send(&blob),
    ]]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &[
            "--json",
            "-P",
            &port,
            "-s",
            "emulator-5574",
            "exec-out",
            "echo",
            "a b",
            "c'd",
        ],
        &[("ADB2_MAX_OUTPUT_BYTES", "1000")],
        b"",
        &t,
    );
    assert_eq!(o.status.code(), Some(14));
    let v = envelope(&o);
    assert_eq!(
        (&v["error"]["kind"], &v["truncated"], &v["via"]),
        (&json!("output_limit"), &json!(true), &json!("native"))
    );
    f.finish();
    // shell too
    let f = Fake::start_v(vec![
        features(),
        shell(
            SVC_ECHO,
            vec![send(
                &[&[1u8, 0x40, 0x0d, 0, 0][..], &vec![b'z'; 0x0d40][..]].concat(),
            )],
        ),
    ]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &["--json", "-P", &port, "-s", SERIAL, "shell", "echo", "a b"],
        &[("ADB2_MAX_OUTPUT_BYTES", "1000")],
        b"",
        &t,
    );
    assert_eq!(o.status.code(), Some(14));
    assert_eq!(envelope(&o)["error"]["kind"], "output_limit");
}

// --- serial on passthrough ---------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn passthrough_envelopes_carry_the_requested_serial() {
    let t = tempdir("pserial");
    fake_stock(&t, 0);
    let ser = |args: &[&str], env: &[(&str, &str)]| -> Value {
        let mut a = vec!["--json"];
        a.extend(args);
        envelope(&adb2(&a, env, b"", &t))
    };
    assert_eq!(ser(&["-s", "foo", "install", "x"], &[])["serial"], "foo");
    assert_eq!(ser(&["-s5555", "install", "x"], &[])["serial"], "5555");
    assert_eq!(
        ser(&["install", "x"], &[("ANDROID_SERIAL", "envser")])["serial"],
        "envser"
    );
    // stock's rule: -d / -e switch ANDROID_SERIAL off; -s beats it
    assert!(
        ser(&["-d", "install", "x"], &[("ANDROID_SERIAL", "envser")])
            .get("serial")
            .is_none()
    );
    assert_eq!(
        ser(
            &["-s", "foo", "install", "x"],
            &[("ANDROID_SERIAL", "envser")]
        )["serial"],
        "foo"
    );
    assert!(ser(&["install", "x"], &[]).get("serial").is_none());
}

// --- non-UTF-8 global option values -------------------------------------------------------------

#[cfg(unix)]
#[test]
fn json_is_found_after_a_non_utf8_attached_value() {
    use std::os::unix::ffi::OsStrExt;
    let t = tempdir("nonutf");
    std::fs::write(
        t.join("adb"),
        "#!/bin/sh\nfor a in \"$@\"; do [ \"$a\" = --json ] && echo HAS_JSON; done\necho argc=$#\n",
    )
    .unwrap();
    std::fs::set_permissions(t.join("adb"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .path_stock()
        .arg(std::ffi::OsStr::from_bytes(b"-H\xff"))
        .args(["--json", "install", "x"])
        .env("PATH", &*t)
        .env_remove("ADB2_JSON")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let v = envelope(&o);
    assert_eq!(v["via"], "stock-adb");
    // -H<ff> install x: three args, none of them --json
    assert_eq!(v["stdout"], "argc=3\n", "{v}");
}

// --- review round 2 ------------------------------------------------------------------------------

#[cfg(unix)]
fn slow_stock(dir: &Path, body: &str) {
    let p = dir.join("adb");
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn an_inherited_sig_ign_is_kept_like_stock_and_plain_mode() {
    // `nohup adb2 --json ...`: SIGHUP is ignored on entry and must stay ignored
    let t = tempdir("nohup");
    slow_stock(&t, "echo started\n/bin/sleep 1\necho done");
    let child = Command::new("/bin/sh")
        .hermetic()
        .path_stock()
        .args([
            "-c",
            "trap '' HUP; exec \"$0\" --json install x",
            env!("CARGO_BIN_EXE_adb2"),
        ])
        .env("PATH", format!("{}:/bin:/usr/bin", t.display()))
        .env_remove("ADB2_JSON")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(400));
    // SAFETY: plain kill(2) on the pid of the child this test spawned.
    unsafe { libc::kill(child.id() as i32, libc::SIGHUP) };
    let o = child.wait_with_output().unwrap();
    assert_eq!(o.status.code(), Some(0), "adb2 died of the ignored SIGHUP");
    let v = envelope(&o);
    assert_eq!(v["stdout"], "started\ndone\n");
    assert!(v.get("error").is_none(), "{v}");
}

#[cfg(unix)]
#[test]
fn a_signal_after_stock_exited_is_still_reported_promptly() {
    // stock leaves a background sleep holding the pipes: adb2 waits for EOF, a SIGTERM must not
    // be lost, must not hit a reaped pid, and must end the wait within the grace period
    let t = tempdir("late");
    slow_stock(&t, "/bin/sleep 4 &\necho done\nexit 0");
    let child = Command::new(env!("CARGO_BIN_EXE_adb2"))
        .hermetic()
        .path_stock()
        // not `install`: its wait ends by itself once the pipes go quiet
        .args(["--json", "mdns", "check"])
        .env("PATH", format!("{}:/bin:/usr/bin", t.display()))
        .env_remove("ADB2_JSON")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let sent = std::time::Instant::now();
    // SAFETY: plain kill(2) on the pid of the child this test spawned.
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    let o = child.wait_with_output().unwrap();
    assert!(
        sent.elapsed() < std::time::Duration::from_millis(1200),
        "{:?}",
        sent.elapsed()
    );
    assert_eq!(o.status.code(), Some(143));
    let v = envelope(&o);
    assert_eq!(
        (&v["error"]["kind"], &v["stdout"]),
        (&json!("interrupted"), &json!("done\n"))
    );
}

#[cfg(unix)]
#[test]
fn stock_stderr_is_classified_by_its_final_line_and_never_for_device_commands() {
    // final non-empty line only
    let t = tempdir("last");
    fake_stock_says(&t, "adb: device offline\nadb: something else happened", 1);
    let v = envelope(&adb2(&["--json", "get-state"], &[], b"", &t));
    assert!(v.get("error").is_none(), "{v}");
    assert_eq!(v["status"], 20);
    // the device's stderr is not adb's: shell / exec-out passthrough is never reclassified
    for args in [&["shell", "-T", "ls"][..], &["exec-out", "ls", "-l"][..]] {
        let t = tempdir("dev");
        fake_stock_says(&t, "error: no devices/emulators found", 1);
        let mut a = vec!["--json", "-P", "1"];
        a.extend(args);
        let o = adb2(&a, &[], b"", &t);
        assert_eq!(o.status.code(), Some(20), "{args:?}");
        assert!(envelope(&o).get("error").is_none(), "{args:?}");
    }
}

#[cfg(unix)]
#[test]
fn the_cap_counts_the_encoded_size() {
    // 400 control bytes are 2400 bytes as JSON escapes: over a cap of 1000 although only 400 raw
    let t = tempdir("enc");
    slow_stock(
        &t,
        "i=0\nwhile [ $i -lt 400 ]; do printf '\\001'; i=$((i+1)); done",
    );
    let o = adb2(
        &["--json", "install", "x"],
        &[("ADB2_MAX_OUTPUT_BYTES", "1000")],
        b"",
        &t,
    );
    assert_eq!(o.status.code(), Some(14));
    let v = envelope(&o);
    assert_eq!(
        (&v["error"]["kind"], &v["truncated"]),
        (&json!("output_limit"), &json!(true))
    );
    // plain text of the same raw size fits
    let t = tempdir("enc2");
    slow_stock(
        &t,
        "i=0\nwhile [ $i -lt 400 ]; do printf 'a'; i=$((i+1)); done",
    );
    let o = adb2(
        &["--json", "install", "x"],
        &[("ADB2_MAX_OUTPUT_BYTES", "1000")],
        b"",
        &t,
    );
    assert_eq!(o.status.code(), Some(0));
}

#[cfg(unix)]
#[test]
fn with_a_transport_id_the_envelope_has_no_serial_but_the_id() {
    let t = tempdir("tid");
    fake_stock(&t, 0);
    let go = |args: &[&str], env: &[(&str, &str)]| {
        let mut a = vec!["--json"];
        a.extend(args);
        envelope(&adb2(&a, env, b"", &t))
    };
    let v = go(
        &["-t", "7", "install", "x"],
        &[("ANDROID_SERIAL", "envser")],
    );
    assert!(v.get("serial").is_none(), "{v}");
    assert_eq!(v["transport_id"], 7);
    let v = go(&["-s", "foo", "-t7", "install", "x"], &[]);
    assert!(v.get("serial").is_none(), "{v}");
    assert_eq!(v["transport_id"], 7);
}

// --- #91: one failure, one code, whichever path served it ------------------------------------------
//
// Stock's `shell` / `exec-*` selection failures print one line (`adb: <msg>` for shell,
// `error: <msg>` for exec-*) and nothing on stdout; stock started the server first when it was
// down (banner). The device's own stderr may print the same text, so adb2 asks the server (a
// read-only `host-serial:S:features`) and reclassifies only when the server fails the same way.

#[cfg(unix)]
const AUTOSTART: &str =
    "* daemon not running; starting now at tcp:5037\n* daemon started successfully\n";

/// Run `adb2 --json -P <fake server> -s SERIAL <op>` with the fake stock printing `stderr` and
/// exiting `code`. `answer` is what the fake server says to the `features` query.
#[cfg(unix)]
fn run91(op: &[&str], stderr: &str, answer: Vec<u8>, extra: &[&str]) -> Output {
    let t = tempdir("r91");
    fake_stock_says(&t, stderr, stock_code(op));
    let f = Fake::start(vec![vec![expect(FEATURES_REQ), send(&answer)]]);
    let port = f.addr.port().to_string();
    let mut argv = vec!["--json", "-P", port.as_str(), "-s", SERIAL];
    argv.extend(extra.iter().copied());
    argv.extend(op.iter().copied());
    adb2(&argv, &[], b"", &t)
}

/// Commands that stock serves: exec-in and `shell -t/-x` have no native plan, shell and exec-out
/// are forced to stock.
#[cfg(unix)]
const STOCK_OPS: [(&[&str], &str); 5] = [
    (&["shell", "true"], "adb"),
    (&["exec-out", "true"], "error"),
    (&["exec-in", "cat"], "error"),
    (&["shell", "-t", "true"], "adb"),
    (&["shell", "-x", "true"], "adb"),
];

/// What stock exits with when its own device selection fails: `shell` 1, exec-in/exec-out 255.
#[cfg(unix)]
fn stock_code(op: &[&str]) -> i32 {
    if op[0] == "shell" { 1 } else { 255 }
}

#[cfg(unix)]
fn via_stock(op: &[&str]) -> Vec<&'static str> {
    if matches!(op, ["shell", "true"] | ["exec-out", "true"]) {
        vec!["--via", "stock"]
    } else {
        vec![]
    }
}

#[cfg(unix)]
const NOT_FOUND: &str = "device 'emulator-5572' not found";
#[cfg(unix)]
const UNAUTH: &str = "device unauthorized.\nThis adb server's $ADB_VENDOR_KEYS is not set\nTry 'adb kill-server' if that seems wrong.\nOtherwise check for a confirmation dialog on your device.";

// Nothing ran on a device: stock fails before it sends the service (see cli-contract.md).
#[cfg(unix)]
#[test]
fn a_selection_failure_of_a_stock_served_device_command_is_typed_cold_and_warm() {
    for (op, prefix) in STOCK_OPS {
        for banner in [AUTOSTART, ""] {
            for (msg, answer, kind, status) in [
                (NOT_FOUND, NOT_FOUND, "device_not_found", 10),
                (
                    "no devices/emulators found",
                    "no devices/emulators found",
                    "no_device",
                    10,
                ),
                (
                    "more than one device/emulator",
                    "more than one device/emulator",
                    "multiple_devices",
                    11,
                ),
                ("device offline", "device offline", "offline", 13),
                (UNAUTH, UNAUTH, "unauthorized", 12),
            ] {
                let line = if kind == "unauthorized" {
                    let (head, tail) = msg.split_once('\n').unwrap();
                    format!("{prefix}: {head}\n{tail}")
                } else {
                    format!("{prefix}: {msg}")
                };
                let stderr = format!("{banner}{line}");
                let what = format!("{op:?} banner={} {kind}", !banner.is_empty());
                let o = run91(op, &stderr, fail(answer), &via_stock(op));
                assert_eq!(o.status.code(), Some(status), "{what}");
                let v = envelope(&o);
                assert_eq!(v["via"], "stock-adb", "{what}");
                assert_eq!(v["error"]["kind"], kind, "{what}: {v}");
                assert_eq!(v["stderr"], format!("{stderr}\n"), "{what}");
                assert_eq!(v["exit_code"], stock_code(op), "{what}");
            }
        }
    }
}

// Every guard is pinned with a server that WOULD confirm the same kind, so only the guard stops it.
#[cfg(unix)]
#[test]
fn device_side_text_is_not_reclassified_unless_every_guard_holds() {
    let line = format!("adb: {NOT_FOUND}");
    let confirm = || fail(NOT_FOUND);
    let plain = |o: &Output, what: &str| {
        assert_eq!(o.status.code(), Some(20), "{what}");
        assert!(envelope(o).get("error").is_none(), "{what}");
    };
    for (op, _) in STOCK_OPS {
        let via = via_stock(op);
        // not one whole stock line, though the server would confirm its kind
        let block = format!("adb: {UNAUTH}");
        for (stderr, answer) in [
            (format!("{line}\nsomething else\n"), NOT_FOUND),
            (format!("{AUTOSTART}{line}\nsomething else"), NOT_FOUND),
            // the spawn line without "daemon started"
            (
                "* daemon not running; starting now at tcp:5037\nadb: device offline".into(),
                "device offline",
            ),
            // a leading blank line
            (format!("\n{line}"), NOT_FOUND),
            // noise in front of the unauthorized block
            (format!("noise\n{block}"), UNAUTH),
            (format!("noise\n{line}"), NOT_FOUND),
            (format!("* daemon started successfully\n{line}"), NOT_FOUND),
            (
                format!(
                    "adb server version (41) doesn't match this client (42); killing...\n{line}"
                ),
                NOT_FOUND,
            ),
        ] {
            plain(
                &run91(op, &stderr, fail(answer), &via),
                &format!("{op:?} {stderr:?}"),
            );
        }
        // the probe answers another kind: the text came from the device
        for (answer, what) in [
            ("device offline", "offline"),
            ("no devices/emulators found", "no_device"),
            ("more than one device/emulator", "multiple"),
            ("something new", "server"),
        ] {
            plain(
                &run91(op, &line, fail(answer), &via),
                &format!("{op:?} probe says {what}"),
            );
        }
        // the device exists
        plain(
            &run91(op, &line, FEATURES_OK.to_vec(), &via),
            &format!("{op:?} exists"),
        );
        // unauthorized block with a line too many
        let block = String::from(
            "adb: device unauthorized.\nx\nThis adb server's $ADB_VENDOR_KEYS is not set\nTry 'adb kill-server' if that seems wrong.\nOtherwise check for a confirmation dialog on your device.",
        );
        plain(
            &run91(op, &block, fail(UNAUTH), &via),
            &format!("{op:?} five-line block"),
        );
        // stdout is not empty: the device ran
        let t = tempdir("r91-out");
        std::fs::write(
            t.join("adb"),
            format!("#!/bin/sh\necho out\nprintf '%s\\n' \"{line}\" >&2\nexit 1\n"),
        )
        .unwrap();
        std::fs::set_permissions(t.join("adb"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let f = Fake::start(vec![vec![expect(FEATURES_REQ), send(&confirm())]]);
        let port = f.addr.port().to_string();
        let mut argv = vec!["--json", "-P", port.as_str(), "-s", SERIAL];
        argv.extend(via.iter().copied());
        argv.extend(op.iter().copied());
        plain(&adb2(&argv, &[], b"", &t), &format!("{op:?} stdout"));
    }
}

// The probe obeys --timeout: a server that never answers ends the run at the budget.
#[cfg(unix)]
#[test]
fn the_selection_probe_is_bounded_by_the_timeout_budget() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port().to_string();
    let hold = std::thread::spawn(move || {
        let c = l.accept();
        std::thread::sleep(std::time::Duration::from_secs(8));
        drop(c);
    });
    let t = tempdir("r91-to");
    fake_stock_says(&t, &format!("error: {NOT_FOUND}"), 255);
    let start = std::time::Instant::now();
    let o = adb2(
        &[
            "--json",
            "--timeout",
            "300",
            "-P",
            &port,
            "-s",
            SERIAL,
            "exec-in",
            "cat",
        ],
        &[],
        b"",
        &t,
    );
    assert!(
        start.elapsed() < std::time::Duration::from_millis(2500),
        "{:?}",
        start.elapsed()
    );
    let v = envelope(&o);
    assert_eq!(v["error"]["kind"], "timeout", "{v}");
    assert_eq!(o.status.code(), Some(30));
    drop(hold);
}

// A fake stock that prints `stderr` exactly (no newline added) and exits `code`.
#[cfg(unix)]
fn run91_raw(op: &[&str], printf_arg: &str, code: i32, extra: &[&str]) -> Output {
    let t = tempdir("r91-raw");
    std::fs::write(
        t.join("adb"),
        format!(
            "#!/bin/sh\nprintf '{}' >&2\nexit {code}\n",
            printf_arg.replace('\'', "'\\''")
        ),
    )
    .unwrap();
    std::fs::set_permissions(t.join("adb"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let f = Fake::start(vec![vec![expect(FEATURES_REQ), send(&fail(NOT_FOUND))]]);
    let port = f.addr.port().to_string();
    let mut argv = vec!["--json", "-P", port.as_str(), "-s", SERIAL];
    argv.extend(extra.iter().copied());
    argv.extend(op.iter().copied());
    adb2(&argv, &[], b"", &t)
}

#[cfg(unix)]
#[test]
fn only_whole_lines_with_stocks_own_exit_code_are_a_selection_failure() {
    // no trailing newline: not a whole stock line
    let o = run91_raw(
        &["exec-in", "cat"],
        "error: device 'emulator-5572' not found",
        255,
        &[],
    );
    assert_eq!(o.status.code(), Some(20));
    assert!(envelope(&o).get("error").is_none());
    // text before the last newline-less line: the line count alone would pass it
    let o = run91_raw(
        &["exec-in", "cat"],
        "noise\\nerror: device 'emulator-5572' not found",
        255,
        &[],
    );
    assert_eq!(o.status.code(), Some(20));
    assert!(envelope(&o).get("error").is_none());
    // control: the same with the newline is reclassified
    let o = run91_raw(
        &["exec-in", "cat"],
        "error: device 'emulator-5572' not found\\n",
        255,
        &[],
    );
    assert_eq!(o.status.code(), Some(10));
    // the other family's exit code: the command ran
    for (op, code) in [
        (&["exec-in", "cat"][..], 1),
        (&["shell", "-t", "true"][..], 255),
    ] {
        let o = run91_raw(op, "adb: device 'emulator-5572' not found\\n", code, &[]);
        assert_eq!(o.status.code(), Some(20), "{op:?} exit {code}");
        assert!(envelope(&o).get("error").is_none(), "{op:?} exit {code}");
    }
}

#[cfg(unix)]
#[test]
fn a_shell_that_ran_then_lost_its_device_is_not_a_selection_failure() {
    let t = tempdir("r91-review");
    fake_stock_says(&t, "error: device offline", 255);
    let f = Fake::start(vec![vec![
        expect(FEATURES_REQ),
        send(&fail("device offline")),
    ]]);
    let port = f.addr.port().to_string();
    let o = adb2(
        &[
            "--json",
            "-P",
            &port,
            "-s",
            SERIAL,
            "shell",
            "-T",
            "echo 'error: device offline' >&2; reboot",
        ],
        &[],
        b"",
        &t,
    );
    let v = envelope(&o);
    assert_eq!(v["exit_code"], 255, "{v}");
    assert_eq!(
        o.status.code(),
        Some(20),
        "a command that ran was reclassified: {v}"
    );
}

// Without --timeout the probe is capped at 5 s and a stall is not a timeout of the run's budget.
#[cfg(unix)]
#[test]
fn a_stalled_probe_without_a_budget_leaves_the_command_failure() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port().to_string();
    let hold = std::thread::spawn(move || {
        let c = l.accept();
        std::thread::sleep(std::time::Duration::from_secs(8));
        drop(c);
    });
    let t = tempdir("r91-nb");
    fake_stock_says(&t, &format!("error: {NOT_FOUND}"), 255);
    let o = adb2(
        &["--json", "-P", &port, "-s", SERIAL, "exec-in", "cat"],
        &[],
        b"",
        &t,
    );
    assert_eq!(o.status.code(), Some(20));
    assert!(envelope(&o).get("error").is_none());
    drop(hold);
}

/// Stock measures the `-e` value with `strlen`, so one raw byte (not UTF-8) is a valid escape and
/// `shell -e <0xff>` is the interactive form, which `--json` refuses (ADR-0003). Two bytes are
/// stock's own "-e requires a single-character argument", not an interactive shell.
#[cfg(unix)]
#[test]
fn one_raw_byte_escape_is_refused_as_interactive_and_two_are_not() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let t = tempdir("raw-e");
    fake_stock(&t, 0);
    let port = closed_port();
    let run = |c: &[OsString]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_adb2"));
        cmd.hermetic();
        cmd.args(["--json", "-P", &port])
            .args(c)
            .env_remove("ADB_SERVER_SOCKET")
            .env_remove("ANDROID_ADB_SERVER_ADDRESS")
            .env_remove("ANDROID_SERIAL")
            .env_remove("ADB2_JSON")
            .path_stock()
            .env("HOME", "/nonexistent-home")
            .env_remove("ANDROID_HOME")
            .env_remove("ANDROID_SDK_ROOT")
            .env_remove("ADB2_VIA_LOG")
            .env("PATH", &*t)
            .stdin(Stdio::null());
        cmd.output().unwrap()
    };
    let ff = OsString::from_vec(vec![0xff]);
    let joined = OsString::from_vec(vec![b'-', b'e', 0xff]);
    for c in [
        vec!["shell".into(), "-e".into(), ff.clone()],
        vec!["shell".into(), joined],
        vec!["shell".into(), "-T".into(), "-e".into(), ff],
    ] {
        let o = run(&c);
        let v = envelope(&o);
        assert_eq!(o.status.code(), Some(2), "{c:?}: {v}");
        assert_eq!(v["error"]["kind"], json!("usage"), "{c:?}: {v}");
        assert!(
            v["error"]["message"]
                .as_str()
                .unwrap()
                .contains("interactive"),
            "{c:?}: {v}"
        );
    }
    let two = OsString::from_vec(vec![0xff, 0xfe]);
    let o = run(&["shell".into(), "-e".into(), two]);
    let s = String::from_utf8_lossy(&o.stdout);
    assert!(
        !s.contains("interactive"),
        "two bytes must not be refused: {s}"
    );
}
