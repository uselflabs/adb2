//! M2 kill-test driver (docs/PLAN.md section 8): per-request latency through `adb2 serve --stdio`.
//!
//! usage: spike_m2 <adb2-binary> <outdir> [requests-per-case]
//! Env (ANDROID_ADB_SERVER_PORT, ANDROID_SERIAL, ADB2_AGENT_DIR) is passed through to the child.
//! Each request is one line written, one line read; the clock covers write to full response line.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n: usize = a.get(3).map_or(1000, |s| s.parse().unwrap());
    let out = std::path::PathBuf::from(&a[2]);
    std::fs::create_dir_all(&out).unwrap();
    let mut child = Command::new(&a[1])
        .args(["serve", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut tx = child.stdin.take().unwrap();
    let mut rx = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    let mut id = 0u64;
    let mut call = |req: &str, line: &mut String| -> u128 {
        id += 1;
        let msg = format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"method\":{req}}}\n");
        let t = Instant::now();
        tx.write_all(msg.as_bytes()).unwrap();
        tx.flush().unwrap();
        line.clear();
        rx.read_line(line).unwrap();
        t.elapsed().as_nanos()
    };

    let cases: Vec<(&str, &str)> = vec![
        ("ping", r#""ping""#),
        ("devices", r#""devices""#),
        (
            "agent_getprop",
            r#""agent.getprop","params":{"name":"ro.product.model"}"#,
        ),
        ("shell_true_agent", r#""shell","params":{"command":"true"}"#),
        (
            "agent_exec_true",
            r#""agent.exec","params":{"argv":["true"]}"#,
        ),
        (
            "shell_true_via_sh",
            r#""shell","params":{"command":"true;"}"#,
        ),
    ];
    for (name, req) in cases {
        let t = call(req, &mut line);
        println!(
            "{name}: first call {:.3} ms (cold: opens the agent if needed) -> {}",
            t as f64 / 1e6,
            line.trim()
        );
        for _ in 0..50 {
            call(req, &mut line);
        }
        // the shell-v2 case opens a connection per request: fewer samples, it is the comparison only
        let reps = if name == "shell_true_via_sh" {
            n.min(300)
        } else {
            n
        };
        let mut v = Vec::with_capacity(reps);
        for _ in 0..reps {
            v.push(call(req, &mut line));
        }
        let body: String = v.iter().map(|x| format!("{x}\n")).collect();
        std::fs::write(out.join(format!("{name}.ns")), body).unwrap();
        v.sort_unstable();
        let p = |q: f64| v[((v.len() - 1) as f64 * q) as usize] as f64 / 1e6;
        println!(
            "{name}: n={} min={:.4}ms p50={:.4}ms p90={:.4}ms p99={:.4}ms max={:.4}ms",
            v.len(),
            p(0.0),
            p(0.5),
            p(0.9),
            p(0.99),
            p(1.0)
        );
    }
    drop(tx);
    let _ = child.wait();
}
