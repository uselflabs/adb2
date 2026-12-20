//! `Server::devices` and `Server::open_exec` against a scripted fake smart-socket server. Wire
//! bytes are captures of stock adb 1.0.41 (bench/probes/capture_stock.py, bench/probes/captures/
//! {c,d,e,f,g}) and the cited AOSP lines, never encoder output.

mod fake_server;

use adb2_core::transport::{Error, Server};
use adb2_proto::smart::Selector;
use fake_server::*;

// Whole connections as captured, one file per direction.
const DEVICES_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/c/conn2.c2s");
const DEVICES_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/c/conn2.s2c");
const DEVICES_L_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/d/conn2.c2s");
const DEVICES_L_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/d/conn2.s2c");
// `adb -s emulator-5574 exec-out echo 'a b' "c'd"`: tport (35 bytes) then the exec request.
const EXEC_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/e/conn2.c2s");
const EXEC_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/e/conn2.s2c");
const TPORT_LEN: usize = 4 + 31;
// `adb -s nosuch exec-out true` and `adb exec-out true` with two devices (captures f, g).
const NOSUCH_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/f/conn2.c2s");
const NOSUCH_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/f/conn2.s2c");
const MULTI_C2S: &[u8] = include_bytes!("../../../bench/probes/captures/g/conn2.c2s");
const MULTI_S2C: &[u8] = include_bytes!("../../../bench/probes/captures/g/conn2.s2c");

/// `strerror(0)` as the stock client prints it on this host.
#[cfg(target_os = "macos")]
const STRERROR_0: &str = "Undefined error: 0";
#[cfg(all(unix, not(target_os = "macos")))]
const STRERROR_0: &str = "Success";
#[cfg(windows)]
const STRERROR_0: &str = "No error";

fn sel() -> Selector {
    Selector::Serial("emulator-5574".into())
}

#[test]
fn devices_returns_the_reply_text_verbatim() {
    for (req, rep, long) in [
        (DEVICES_C2S, DEVICES_S2C, false),
        (DEVICES_L_C2S, DEVICES_L_S2C, true),
    ] {
        let f = Fake::start_v(vec![vec![expect(req), send(rep)]]);
        let got = Server::new(f.addr).devices(long).unwrap();
        // OKAY, 4 hex digits of length, then the text
        assert_eq!(got, &rep[8..]);
        f.finish();
    }
}

#[test]
fn devices_reply_split_across_writes() {
    let f = Fake::start_v(vec![vec![
        expect(DEVICES_L_C2S),
        Step::Dribble(DEVICES_L_S2C.to_vec(), 3),
    ]]);
    assert_eq!(
        Server::new(f.addr).devices(true).unwrap(),
        &DEVICES_L_S2C[8..]
    );
    f.finish();
}

#[test]
fn devices_fail_carries_the_server_message() {
    let f = Fake::start_v(vec![vec![
        expect(DEVICES_C2S),
        send(b"FAIL000bunknown svc"),
    ]]);
    match Server::new(f.addr).devices(false) {
        Err(Error::Fail(m)) => assert_eq!(m, b"unknown svc"),
        other => panic!("{other:?}"),
    }
    f.finish();
}

#[test]
fn devices_with_nothing_listening_is_a_connect_error() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    drop(l);
    assert!(matches!(
        Server::new(addr).devices(false),
        Err(Error::Connect(_))
    ));
}

#[test]
fn exec_streams_the_raw_bytes_and_sends_nothing_after_the_request() {
    // every byte value, delivered in odd-sized chunks
    let blob: Vec<u8> = (0..=255u8).cycle().take(5000).collect();
    let mut reply = EXEC_S2C[..12].to_vec(); // OKAY + transport id
    reply.extend_from_slice(b"OKAY");
    let f = Fake::start_v(vec![vec![
        expect(&EXEC_C2S[..TPORT_LEN]),
        send(&reply[..12]),
        expect(&EXEC_C2S[TPORT_LEN..]),
        send(b"OKAY"),
        Step::ExpectSilence(150),
        Step::Dribble(blob.clone(), 997),
    ]]);
    let session = Server::new(f.addr)
        .open_exec(&sel(), "exec:echo 'a b' 'c'\\''d'")
        .unwrap();
    let mut out = Vec::new();
    session.copy_to(&mut out).unwrap();
    assert_eq!(out, blob);
    f.finish();
}

#[test]
fn exec_output_write_errors_are_ignored_and_the_stream_is_drained() {
    struct Broken;
    impl std::io::Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let f = Fake::start_v(vec![vec![
        expect(&EXEC_C2S[..TPORT_LEN]),
        send(&EXEC_S2C[..12]),
        expect(&EXEC_C2S[TPORT_LEN..]),
        send(b"OKAYabc"),
    ]]);
    let session = Server::new(f.addr)
        .open_exec(&sel(), "exec:echo 'a b' 'c'\\''d'")
        .unwrap();
    // stock: fwrite errors are ignored, the loop runs until the device closes (copy_to_file,
    // client/commandline.cpp:394-436)
    session.copy_to(&mut Broken).unwrap();
    f.finish();
}

#[test]
fn exec_device_selection_failures_happen_before_the_request_is_written() {
    for (req, rep, msg, sel) in [
        (
            NOSUCH_C2S,
            NOSUCH_S2C,
            "device 'nosuch' not found",
            Selector::Serial("nosuch".into()),
        ),
        (
            MULTI_C2S,
            MULTI_S2C,
            "more than one device/emulator",
            Selector::Any,
        ),
    ] {
        let f = Fake::start_v(vec![vec![expect(req), send(rep)]]);
        match Server::new(f.addr).open_exec(&sel, "exec:true") {
            Err(e @ Error::Fail(_)) => {
                assert!(!e.command_may_have_started());
                assert_eq!(e.to_string(), msg);
            }
            other => panic!("{other:?}"),
        }
        f.finish();
    }
}

#[test]
fn exec_fail_after_the_request_is_a_service_requested_error() {
    let f = Fake::start_v(vec![vec![
        expect(&EXEC_C2S[..TPORT_LEN]),
        send(&EXEC_S2C[..12]),
        expect(&EXEC_C2S[TPORT_LEN..]),
        send(b"FAIL0004nope"),
    ]]);
    match Server::new(f.addr).open_exec(&sel(), "exec:echo 'a b' 'c'\\''d'") {
        Err(e) => {
            assert!(e.command_may_have_started());
            assert_eq!(e.to_string(), "nope");
        }
        Ok(_) => panic!("opened"),
    }
    f.finish();
}

#[test]
fn exec_disconnect_after_the_request_is_a_service_requested_error() {
    let f = Fake::start_v(vec![vec![
        expect(&EXEC_C2S[..TPORT_LEN]),
        send(&EXEC_S2C[..12]),
        expect(&EXEC_C2S[TPORT_LEN..]),
    ]]);
    match Server::new(f.addr).open_exec(&sel(), "exec:echo 'a b' 'c'\\''d'") {
        Err(e) => {
            assert!(e.command_may_have_started(), "{e}");
            // adb_status: perror_str("protocol fault (couldn't read status)") with errno 0 after a
            // clean EOF (adb_client.cpp:136-139, adb_io.cpp:91-93)
            assert_eq!(
                e.to_string(),
                format!("protocol fault (couldn't read status): {STRERROR_0}")
            );
        }
        Ok(_) => panic!("opened"),
    }
    f.finish();
}

#[test]
fn exec_bad_status_after_the_request_has_stock_text() {
    // adb_status: "protocol fault (status %02x %02x %02x %02x?!)" (adb_client.cpp:146-149)
    let f = Fake::start_v(vec![vec![
        expect(&EXEC_C2S[..TPORT_LEN]),
        send(&EXEC_S2C[..12]),
        expect(&EXEC_C2S[TPORT_LEN..]),
        send(b"JUNK"),
    ]]);
    match Server::new(f.addr).open_exec(&sel(), "exec:echo 'a b' 'c'\\''d'") {
        Err(e) => {
            assert!(e.command_may_have_started());
            assert_eq!(e.to_string(), "protocol fault (status 4a 55 4e 4b?!)");
        }
        Ok(_) => panic!("opened"),
    }
    f.finish();
}

#[test]
fn fail_messages_keep_their_raw_bytes() {
    let f = Fake::start_v(vec![vec![
        expect(DEVICES_C2S),
        send(b"FAIL0005a\xffb\xfe\n"),
    ]]);
    match Server::new(f.addr).devices(false) {
        Err(e @ Error::Fail(_)) => assert_eq!(e.message_bytes(), b"a\xffb\xfe\n"),
        other => panic!("{other:?}"),
    }
    f.finish();
}

/// What `host:version` may answer for adb2 to go on: exactly `OKAY00040029` (version 41,
/// `ADB_SERVER_VERSION`). Anything else is stock's business: it kills and restarts a server of
/// another version (`client/adb_client.cpp:298-305`), and adb2 must not have written a device
/// service request by then.
#[test]
fn any_other_version_reply_is_refused_before_a_device_request() {
    let replies: [(&str, &[u8]); 5] = [
        ("older", b"OKAY00040028"),
        ("newer", b"OKAY0004002a"),
        ("fail", b"FAIL000bunknown svc"),
        ("junk", b"JUNK"),
        ("eof", b""),
    ];
    for (name, reply) in replies {
        for op in ["exec", "devices", "shell"] {
            let f = Fake::start(vec![vec![expect(b"000chost:version"), send(reply)]]);
            let s = Server::new(f.addr);
            let r = match op {
                "exec" => s.open_exec(&sel(), "exec:true").map(|_| ()),
                "devices" => s.devices(false).map(|_| ()),
                _ => s.open_shell(&sel(), None, "true").map(|_| ()),
            };
            match r {
                Err(e @ Error::StaleServer(_)) => assert!(!e.command_may_have_started()),
                other => panic!("{name}/{op}: {other:?}"),
            }
            f.finish();
        }
    }
}

#[test]
fn version_reply_in_pieces_is_accepted() {
    let f = Fake::start(vec![
        vec![
            expect(b"000chost:version"),
            Step::Dribble(b"OKAY00040029".to_vec(), 1),
        ],
        vec![expect(DEVICES_C2S), send(DEVICES_S2C)],
    ]);
    assert!(Server::new(f.addr).devices(false).is_ok());
    f.finish();
}
