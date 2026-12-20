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

fn sel() -> Selector {
    Selector::Serial("emulator-5574".into())
}

#[test]
fn devices_returns_the_reply_text_verbatim() {
    for (req, rep, long) in [
        (DEVICES_C2S, DEVICES_S2C, false),
        (DEVICES_L_C2S, DEVICES_L_S2C, true),
    ] {
        let f = Fake::start(vec![vec![expect(req), send(rep)]]);
        let got = Server::new(f.addr).devices(long).unwrap();
        // OKAY, 4 hex digits of length, then the text
        assert_eq!(got, &rep[8..]);
        f.finish();
    }
}

#[test]
fn devices_reply_split_across_writes() {
    let f = Fake::start(vec![vec![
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
    let f = Fake::start(vec![vec![
        expect(DEVICES_C2S),
        send(b"FAIL000bunknown svc"),
    ]]);
    match Server::new(f.addr).devices(false) {
        Err(Error::Fail(m)) => assert_eq!(m, "unknown svc"),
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
    let f = Fake::start(vec![vec![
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
    let f = Fake::start(vec![vec![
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
        let f = Fake::start(vec![vec![expect(req), send(rep)]]);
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
    let f = Fake::start(vec![vec![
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
    let f = Fake::start(vec![vec![
        expect(&EXEC_C2S[..TPORT_LEN]),
        send(&EXEC_S2C[..12]),
        expect(&EXEC_C2S[TPORT_LEN..]),
    ]]);
    match Server::new(f.addr).open_exec(&sel(), "exec:echo 'a b' 'c'\\''d'") {
        Err(e) => assert!(e.command_may_have_started(), "{e}"),
        Ok(_) => panic!("opened"),
    }
    f.finish();
}
