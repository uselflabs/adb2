//! `Transport::Server` against a scripted fake smart-socket server. Wire bytes are captures of
//! stock adb 1.0.41 (bench/probes/capture_stock.py) and the cited AOSP lines, never encoder output.

mod fake_server;

use adb2_core::transport::{Error, Server};
use adb2_proto::smart::Selector;
use fake_server::*;
use std::io::Cursor;

const FEATURES_REQ: &[u8] = b"0022host-serial:emulator-5572:features";
// Head of a stock server's `…:features` reply, as captured (bench/probes/captures/a/conn2.s2c),
// shortened to a self-consistent frame: 4 hex digits = the payload length (24 bytes = 0x18).
const FEATURES_OK: &[u8] = b"OKAY0018shell_v2,cmd,stat_v2,abb";
const TPORT_REQ: &[u8] = b"001fhost:tport:serial:emulator-5572";
const TPORT_OK: &[u8] = b"OKAY\x01\0\0\0\0\0\0\0";
// capture a/conn3.c2s (TERM unset), service "shell,v2,raw:true"
const SHELL_REQ: &[u8] = b"0011shell,v2,raw:true";

fn sel() -> Selector {
    Selector::Serial("emulator-5572".into())
}

fn feature_conn() -> Vec<Step> {
    vec![expect(FEATURES_REQ), send(FEATURES_OK)]
}

const CLOSE: &[u8] = b"\x04\0\0\0\0";

/// The shell connection with empty stdin: the server answers only after the client's CLOSE_STDIN
/// (stock sends it as soon as stdin hits EOF, `commandline.cpp:554`), so tests are race free.
fn shell_conn(data: Vec<Step>) -> Vec<Step> {
    let mut v = vec![
        expect(TPORT_REQ),
        send(TPORT_OK),
        expect(SHELL_REQ),
        send(b"OKAY"),
        expect(CLOSE),
    ];
    v.extend(data);
    v
}

fn run(f: &Fake, stdin: &[u8]) -> Result<(i32, Vec<u8>, Vec<u8>), Error> {
    let s = Server::new(f.addr);
    let sess = s.open_shell(&sel(), None, "true")?;
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let code = sess
        .run(Cursor::new(stdin.to_vec()), &mut o, &mut e, false)
        .unwrap();
    Ok((code, o, e))
}

#[test]
fn okay_path_streams_stdout_stderr_and_exit_code() {
    let f = Fake::start_v(vec![
        feature_conn(),
        shell_conn(vec![send(
            b"\x01\x04\0\0\0out\n\x02\x04\0\0\0err\n\x03\x01\0\0\0\x07",
        )]),
    ]);
    let (code, out, err) = run(&f, b"").unwrap();
    assert_eq!((code, out, err), (7, b"out\n".to_vec(), b"err\n".to_vec()));
    f.finish();
}

#[test]
fn fail_with_message_on_device_selection() {
    // capture b/conn5.s2c
    let f = Fake::start_v(vec![
        feature_conn(),
        vec![expect(TPORT_REQ), send(b"FAIL0017device 'nope' not found")],
    ]);
    match run(&f, b"") {
        Err(Error::Fail(m)) => assert_eq!(m, b"device 'nope' not found"),
        other => panic!("{other:?}"),
    }
    f.finish();
}

#[test]
fn fail_when_features_query_fails_means_no_session() {
    let f = Fake::start_v(vec![vec![
        expect(FEATURES_REQ),
        send(b"FAIL0017device 'nope' not found"),
    ]]);
    match run(&f, b"") {
        Err(Error::Fail(m)) => assert_eq!(m, b"device 'nope' not found"),
        other => panic!("{other:?}"),
    }
    f.finish();
}

#[test]
fn device_without_shell_v2_is_refused_before_any_shell_request() {
    let f = Fake::start_v(vec![vec![expect(FEATURES_REQ), send(b"OKAY0003cmd")]]);
    match run(&f, b"") {
        Err(Error::Unsupported(feat)) => assert_eq!(feat, "shell_v2"),
        other => panic!("{other:?}"),
    }
    f.finish();
}

#[test]
fn fail_when_the_service_cannot_be_opened() {
    let f = Fake::start_v(vec![
        feature_conn(),
        vec![
            expect(TPORT_REQ),
            send(TPORT_OK),
            expect(SHELL_REQ),
            send(b"FAIL000bunknown svc"),
        ],
    ]);
    match run(&f, b"") {
        Err(Error::ServiceRequested(inner)) => match *inner {
            Error::Fail(m) => assert_eq!(m, b"unknown svc"),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
    f.finish();
}

#[test]
fn abrupt_close_without_exit_packet_gives_255_and_keeps_data() {
    let f = Fake::start_v(vec![
        feature_conn(),
        shell_conn(vec![send(b"\x01\x04\0\0\0out\n")]), // then the socket is dropped
    ]);
    let (code, out, _) = run(&f, b"").unwrap();
    assert_eq!((code, out), (255, b"out\n".to_vec()));
    f.finish();
}

#[test]
fn close_in_the_middle_of_a_packet_gives_255() {
    let f = Fake::start_v(vec![
        feature_conn(),
        shell_conn(vec![send(b"\x01\x09\0\0\0ab")]),
    ]);
    let (code, out, _) = run(&f, b"").unwrap();
    assert_eq!((code, out), (255, b"ab".to_vec()));
    f.finish();
}

#[test]
fn partial_reads_everywhere() {
    let f = Fake::start_v(vec![
        feature_conn(),
        vec![
            expect(TPORT_REQ),
            Step::Dribble(TPORT_OK.to_vec(), 1),
            expect(SHELL_REQ),
            Step::Dribble(b"OKAY".to_vec(), 1),
            expect(CLOSE),
            Step::Dribble(
                b"\x01\x04\0\0\0out\n\x02\x04\0\0\0err\n\x03\x01\0\0\0\x00".to_vec(),
                1,
            ),
        ],
    ]);
    let (code, out, err) = run(&f, b"").unwrap();
    assert_eq!((code, out, err), (0, b"out\n".to_vec(), b"err\n".to_vec()));
    f.finish();
}

#[test]
fn stdin_is_forwarded_then_closed() {
    let f = Fake::start_v(vec![
        feature_conn(),
        vec![
            expect(TPORT_REQ),
            send(TPORT_OK),
            expect(SHELL_REQ),
            send(b"OKAY"),
            expect(b"\0\x03\0\0\0hi\n"),
            expect(b"\x04\0\0\0\0"),
            send(b"\x01\x03\0\0\0hi\n\x03\x01\0\0\0\0"),
        ],
    ]);
    let (code, out, _) = run(&f, b"hi\n").unwrap();
    assert_eq!((code, out), (0, b"hi\n".to_vec()));
    f.finish();
}

#[test]
fn transport_id_selector_uses_the_legacy_service_and_reads_no_id() {
    let f = Fake::start_v(vec![
        // capture b/conn8: host-transport-id features query, then host:transport-id:1
        vec![
            expect(b"001chost-transport-id:1:features"),
            send(FEATURES_OK),
        ],
        vec![
            expect(b"0013host:transport-id:1"),
            send(b"OKAY"),
            expect(SHELL_REQ),
            send(b"OKAY"),
            expect(CLOSE),
            send(b"\x03\x01\0\0\0\x02"),
        ],
    ]);
    let s = Server::new(f.addr);
    let sess = s
        .open_shell(&Selector::TransportId(1), None, "true")
        .unwrap();
    let code = sess
        .run(Cursor::new(vec![]), &mut Vec::new(), &mut Vec::new(), false)
        .unwrap();
    assert_eq!(code, 2);
    f.finish();
}

#[test]
fn term_goes_into_the_service_string() {
    // capture b/conn3.c2s
    let f = Fake::start_v(vec![
        feature_conn(),
        vec![
            expect(TPORT_REQ),
            send(TPORT_OK),
            expect(b"001cshell,v2,TERM=xterm,raw:true"),
            send(b"OKAY"),
            expect(CLOSE),
            send(b"\x03\x01\0\0\0\0"),
        ],
    ]);
    let s = Server::new(f.addr);
    let sess = s.open_shell(&sel(), Some("xterm"), "true").unwrap();
    let code = sess
        .run(Cursor::new(vec![]), &mut Vec::new(), &mut Vec::new(), false)
        .unwrap();
    assert_eq!(code, 0);
    f.finish();
}

struct Broken;
impl std::io::Write for Broken {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::ErrorKind::BrokenPipe.into())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn broken_stdout_script() -> Vec<Vec<Step>> {
    vec![
        feature_conn(),
        shell_conn(vec![send(
            b"\x01\x02\0\0\0a\n\x01\x02\0\0\0b\n\x03\x01\0\0\0\x00",
        )]),
    ]
}

#[test]
fn write_errors_are_ignored_like_stock_by_default() {
    // client/commandline.h:62 SendTo: `returnErrors ? okay : true`
    let f = Fake::start_v(broken_stdout_script());
    let sess = Server::new(f.addr)
        .open_shell(&sel(), None, "true")
        .unwrap();
    let code = sess
        .run(Cursor::new(vec![]), &mut Broken, &mut Vec::new(), false)
        .unwrap();
    assert_eq!(code, 0);
    f.finish();
}

#[test]
fn write_errors_stop_with_141_when_asked() {
    // client/commandline.cpp:308,313: SIGPIPE + 128
    let f = Fake::start_v(broken_stdout_script());
    let sess = Server::new(f.addr)
        .open_shell(&sel(), None, "true")
        .unwrap();
    let code = sess
        .run(Cursor::new(vec![]), &mut Broken, &mut Vec::new(), true)
        .unwrap();
    assert_eq!(code, 141);
    drop(f); // the server is mid-read when we hang up
}

#[test]
fn nothing_listening_is_a_connect_error() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    drop(l);
    match Server::new(addr).open_shell(&sel(), None, "true") {
        Err(Error::Connect(_)) => {}
        other => panic!("{:?}", other.map(|_| ())),
    }
}

#[test]
fn service_ok_slower_than_the_setup_timeout_is_still_waited_for() {
    // adbd forks the command before it sends READY, so once the service request is written the
    // client must wait as long as stock's blocking adb_status does (adb.cpp:529-543).
    let f = Fake::start_v(vec![
        feature_conn(),
        vec![
            expect(TPORT_REQ),
            send(TPORT_OK),
            expect(SHELL_REQ),
            Step::Sleep(5600),
            send(b"OKAY"),
            expect(CLOSE),
            send(b"\x01\x02\0\0\0a\n\x03\x01\0\0\0\x00"),
        ],
    ]);
    let (code, out, _) = run(&f, b"").unwrap();
    assert_eq!((code, out), (0, b"a\n".to_vec()));
    f.finish();
}

#[test]
fn output_gap_longer_than_the_setup_timeout_is_not_a_timeout() {
    let f = Fake::start_v(vec![
        feature_conn(),
        shell_conn(vec![
            send(b"\x01\x02\0\0\0a\n"),
            Step::Sleep(5600),
            send(b"\x01\x02\0\0\0b\n\x03\x01\0\0\0\x00"),
        ]),
    ]);
    let (code, out, _) = run(&f, b"").unwrap();
    assert_eq!((code, out), (0, b"a\nb\n".to_vec()));
    f.finish();
}

#[test]
fn only_failures_before_the_service_request_may_fall_back_to_stock() {
    // FAIL for the service itself: the request was written, so the command may have started
    let f = Fake::start_v(vec![
        feature_conn(),
        vec![
            expect(TPORT_REQ),
            send(TPORT_OK),
            expect(SHELL_REQ),
            send(b"FAIL000bunknown svc"),
        ],
    ]);
    let e = run(&f, b"").unwrap_err();
    assert!(e.command_may_have_started(), "{e:?}");
    // EOF where the service status should be
    let f = Fake::start_v(vec![
        feature_conn(),
        vec![expect(TPORT_REQ), send(TPORT_OK), expect(SHELL_REQ)],
    ]);
    let e = run(&f, b"").unwrap_err();
    assert!(e.command_may_have_started(), "{e:?}");
    // garbage status
    let f = Fake::start_v(vec![
        feature_conn(),
        vec![
            expect(TPORT_REQ),
            send(TPORT_OK),
            expect(SHELL_REQ),
            send(b"WHAT"),
        ],
    ]);
    assert!(run(&f, b"").unwrap_err().command_may_have_started());
    // before the request: features FAIL, tport FAIL, missing shell_v2, nothing listening
    let f = Fake::start_v(vec![vec![expect(FEATURES_REQ), send(b"FAIL0003bad")]]);
    assert!(!run(&f, b"").unwrap_err().command_may_have_started());
    let f = Fake::start_v(vec![
        feature_conn(),
        vec![expect(TPORT_REQ), send(b"FAIL0003bad")],
    ]);
    assert!(!run(&f, b"").unwrap_err().command_may_have_started());
    let f = Fake::start_v(vec![vec![expect(FEATURES_REQ), send(b"OKAY0003cmd")]]);
    assert!(!run(&f, b"").unwrap_err().command_may_have_started());
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    drop(l);
    let e = Server::new(addr)
        .open_shell(&sel(), None, "true")
        .err()
        .unwrap();
    assert!(!e.command_may_have_started());
}
