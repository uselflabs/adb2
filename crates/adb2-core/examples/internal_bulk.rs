//! Same-session, interleaved measurement of adb2's internal byte streams: `exec:` vs
//! `shell,v2,raw:` (agent first-deploy, 32 MiB read), with stock `adb push` of the same file as
//! reference. The order of the routes rotates every round. Usage:
//! internal_bulk <port> <serial> <agent-binary> <rounds> <out.ndjson>
//! Env ANDROID_ADB_SERVER_PORT must equal <port>; stock adb is `$ADB` (default `adb`).
//! Rows: agent_deploy/{exec,shell_v2_raw} force the push route (no `host:features` query);
//! agent_deploy/auto is `deploy()` as shipped (features query + pick); stock_push is `adb push`.

use adb2_core::agent::{PushRoute, capture, deploy_via, remote_path};
use adb2_core::transport::{Deadline, Server};
use adb2_proto::smart::Selector;
use std::io::Write;
use std::process::Command;
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (port, serial, bin_path, rounds, out) =
        (&a[1], &a[2], &a[3], a[4].parse::<usize>().unwrap(), &a[5]);
    let addr = format!("127.0.0.1:{port}").parse().unwrap();
    let server = Server::new(addr);
    let sel = Selector::Serial(serial.clone());
    let bin = std::fs::read(bin_path).unwrap();
    let path = remote_path(&bin);
    let adb = std::env::var("ADB").unwrap_or("adb".into());
    let dl = || Deadline::after(Duration::from_secs(60));
    let mut f = std::fs::File::create(out).unwrap();
    let mut rec = |what: &str, route: &str, ms: f64, extra: &str| {
        writeln!(
            f,
            r#"{{"what":"{what}","route":"{route}","ms":{ms:.3}{extra}}}"#
        )
        .unwrap();
    };
    let rm = |p: &str| {
        capture(
            &server,
            &sel,
            &format!("rm -f {p}"),
            None,
            dl(),
            PushRoute::Exec,
        )
        .unwrap();
    };
    let deploys = ["exec", "shell_v2_raw", "auto", "stock_push"];
    let reads = ["exec", "shell_v2_raw"];
    for round in 0..rounds {
        for k in 0..deploys.len() {
            let name = deploys[(k + round) % deploys.len()];
            let t = match name {
                "stock_push" => {
                    rm("/data/local/tmp/adb2-stock-ref");
                    let t = Instant::now();
                    let st = Command::new(&adb)
                        .args([
                            "-s",
                            serial,
                            "push",
                            bin_path,
                            "/data/local/tmp/adb2-stock-ref",
                        ])
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status()
                        .unwrap();
                    assert!(st.success());
                    t
                }
                _ => {
                    let force = match name {
                        "exec" => Some(PushRoute::Exec),
                        "shell_v2_raw" => Some(PushRoute::ShellV2),
                        _ => None,
                    };
                    rm(&path);
                    let t = Instant::now();
                    let (_, pushed) = deploy_via(&server, &sel, &bin, dl(), force).unwrap();
                    assert!(pushed);
                    t
                }
            };
            rec(
                "agent_deploy",
                name,
                t.elapsed().as_secs_f64() * 1e3,
                &format!(r#","round":{round},"bytes":{}"#, bin.len()),
            );
        }
        for k in 0..reads.len() {
            let name = reads[(k + round) % reads.len()];
            let via = if name == "exec" {
                PushRoute::Exec
            } else {
                PushRoute::ShellV2
            };
            let t = Instant::now();
            let r = capture(&server, &sel, "head -c 33554432 /dev/zero", None, dl(), via).unwrap();
            assert_eq!(r.stdout.len(), 33554432, "{name}");
            rec(
                "read_32MiB",
                name,
                t.elapsed().as_secs_f64() * 1e3,
                &format!(r#","round":{round}"#),
            );
        }
    }
    rm(&path);
    rm("/data/local/tmp/adb2-stock-ref");
}
