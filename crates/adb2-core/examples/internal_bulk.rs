//! Same-session, interleaved measurement of adb2's internal byte streams: `exec:` vs
//! `shell,v2,raw:` (agent first-deploy, 32 MiB read), with stock `adb push` of the same file as
//! reference. Usage: internal_bulk <port> <serial> <agent-binary> <rounds> <out.ndjson>
//! Env ANDROID_ADB_SERVER_PORT must equal <port>; stock adb is `$ADB` (default `adb`).

use adb2_core::agent::{Via, capture, deploy_via, remote_path};
use adb2_core::transport::{Deadline, Server};
use adb2_proto::smart::Selector;
use std::io::Write;
use std::process::Command;
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (port, serial, bin_path, rounds, out) =
        (&a[1], &a[2], &a[3], a[4].parse::<u32>().unwrap(), &a[5]);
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
        capture(&server, &sel, &format!("rm -f {p}"), None, dl(), Via::Exec).unwrap();
    };
    for _ in 0..rounds {
        for (name, via) in [("exec", Via::Exec), ("shell_v2_raw", Via::ShellV2)] {
            rm(&path);
            let t = Instant::now();
            let (_, pushed) = deploy_via(&server, &sel, &bin, dl(), Some(via)).unwrap();
            assert!(pushed);
            rec(
                "agent_deploy",
                name,
                t.elapsed().as_secs_f64() * 1e3,
                &format!(r#","bytes":{}"#, bin.len()),
            );
        }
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
        rec(
            "agent_deploy",
            "stock_push",
            t.elapsed().as_secs_f64() * 1e3,
            &format!(r#","bytes":{}"#, bin.len()),
        );
        for (name, via) in [("exec", Via::Exec), ("shell_v2_raw", Via::ShellV2)] {
            let t = Instant::now();
            let r = capture(&server, &sel, "head -c 33554432 /dev/zero", None, dl(), via).unwrap();
            assert_eq!(r.stdout.len(), 33554432, "{name}");
            rec("read_32MiB", name, t.elapsed().as_secs_f64() * 1e3, "");
        }
    }
    rm(&path);
    rm("/data/local/tmp/adb2-stock-ref");
}
