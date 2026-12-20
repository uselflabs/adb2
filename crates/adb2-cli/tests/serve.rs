//! `adb2 serve --stdio` as a process, with no adb server behind it (a closed port): the framing,
//! error and liveness rules that do not need a device.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

fn closed_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

struct Serve {
    child: Child,
    tx: ChildStdin,
    rx: BufReader<ChildStdout>,
}

impl Serve {
    fn start() -> Serve {
        let mut child = Command::new(env!("CARGO_BIN_EXE_adb2"))
            .args(["serve", "--stdio"])
            .env("ANDROID_ADB_SERVER_PORT", closed_port().to_string())
            .env_remove("ADB_SERVER_SOCKET")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let tx = child.stdin.take().unwrap();
        let rx = BufReader::new(child.stdout.take().unwrap());
        Serve { child, tx, rx }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.tx.write_all(bytes).unwrap();
        self.tx.flush().unwrap();
    }

    fn line(&mut self) -> serde_json::Value {
        let mut l = String::new();
        self.rx.read_line(&mut l).unwrap();
        serde_json::from_str(&l).unwrap_or_else(|e| panic!("bad reply {l:?}: {e}"))
    }
}

impl Drop for Serve {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_line_that_is_not_utf8_is_a_parse_error_and_the_session_continues() {
    let mut s = Serve::start();
    s.send(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n");
    assert_eq!(s.line()["result"], "pong");
    s.send(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"p\xff\xfe\"}\n");
    let e = s.line();
    assert_eq!(e["error"]["code"], -32700);
    assert!(e["id"].is_null());
    s.send(b"{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}\n");
    assert_eq!(s.line()["id"], 3, "the session must survive the bad line");
}

#[test]
fn devices_with_no_server_is_an_error_not_an_empty_list() {
    let mut s = Serve::start();
    s.send(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"devices\"}\n");
    let r = s.line();
    assert!(r.get("result").is_none(), "{r}");
    assert_eq!(r["error"]["code"], -32000);
    assert!(
        r["error"]["message"]
            .as_str()
            .unwrap()
            .contains("unreachable"),
        "{r}"
    );
}

#[test]
fn notifications_are_not_answered() {
    let mut s = Serve::start();
    s.send(b"{\"jsonrpc\":\"2.0\",\"method\":\"ping\"}\n{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}\n");
    assert_eq!(
        s.line()["id"],
        7,
        "first reply must be for the request, not the notification"
    );
}

#[test]
fn a_dead_server_means_timeout_or_error_within_the_deadline() {
    let mut s = Serve::start();
    s.send(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"shell\",\"params\":{\"command\":\"true\",\"timeout_ms\":500}}\n");
    let t = std::time::Instant::now();
    let r = s.line();
    assert!(r.get("error").is_some(), "{r}");
    assert!(t.elapsed() < std::time::Duration::from_secs(8));
}
