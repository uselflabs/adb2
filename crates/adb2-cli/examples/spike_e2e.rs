//! M1 + M2 kill-test driver (docs/PLAN.md section 8), end to end through `adb2 serve --stdio`:
//! every number is a request line written and a response line read by this process.
//!
//! usage: spike_e2e <adb2-binary> <outdir> <names-file>     measure
//!        spike_e2e <adb2-binary> dump <names-file> <out>   write value+"\n" per name (for cmp)
//! The names file has one property name per line. Env (ANDROID_ADB_SERVER_PORT, ANDROID_SERIAL,
//! ADB2_AGENT_DIR) is passed to the child. Raw per-request nanoseconds go to `<outdir>/<case>.ns`;
//! the cold agent open and the warm-up are timed separately and are not part of any case.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Instant;

struct Serve {
    child: Child,
    tx: ChildStdin,
    rx: BufReader<ChildStdout>,
    id: u64,
    line: String,
}

impl Serve {
    fn start(bin: &str) -> Serve {
        let mut child = Command::new(bin)
            .args(["serve", "--stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let tx = child.stdin.take().unwrap();
        let rx = BufReader::new(child.stdout.take().unwrap());
        Serve {
            child,
            tx,
            rx,
            id: 0,
            line: String::new(),
        }
    }

    /// One request, one response; returns elapsed ns and the response text.
    fn call(&mut self, method: &str, params: &Value) -> (u128, &str) {
        self.id += 1;
        let msg = format!(
            "{}\n",
            json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params})
        );
        let t = Instant::now();
        self.tx.write_all(msg.as_bytes()).unwrap();
        self.tx.flush().unwrap();
        self.line.clear();
        self.rx.read_line(&mut self.line).unwrap();
        let ns = t.elapsed().as_nanos();
        (ns, &self.line)
    }
}

impl Drop for Serve {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn names(path: &str) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(String::from)
        .collect()
}

fn stats(v: &[u128]) -> String {
    let mut v = v.to_vec();
    v.sort_unstable();
    // true median for p50 (mean of the two middle samples when n is even)
    let p = |q: f64| {
        if q == 0.5 {
            (v[(v.len() - 1) / 2] + v[v.len() / 2]) as f64 / 2.0 / 1e6
        } else {
            v[((v.len() - 1) as f64 * q) as usize] as f64 / 1e6
        }
    };
    format!(
        "n={} min={:.4}ms p50={:.4}ms p90={:.4}ms p99={:.4}ms max={:.4}ms",
        v.len(),
        p(0.0),
        p(0.5),
        p(0.9),
        p(0.99),
        p(1.0)
    )
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a[2] == "dump" {
        let ns = names(&a[3]);
        let mut s = Serve::start(&a[1]);
        let (_, r) = s.call("getprop", &json!({"names": ns, "timeout_ms": 60000}));
        let v: Value = serde_json::from_str(r).unwrap();
        assert_eq!(v["result"]["via"], "agent", "{r}");
        let out: String = v["result"]["values"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| format!("{}\n", x.as_str().expect("property value is not UTF-8")))
            .collect();
        std::fs::write(&a[4], out).unwrap();
        return;
    }
    let out = std::path::PathBuf::from(&a[2]);
    std::fs::create_dir_all(&out).unwrap();
    let all = names(&a[3]);
    assert!(all.len() >= 100, "need a real property list");
    // exactly 1000 names: all distinct when the device has that many, else cycled (and printed)
    let thousand: Vec<String> = (0..1000).map(|i| all[i % all.len()].clone()).collect();
    let distinct: std::collections::HashSet<&String> = thousand.iter().collect();
    println!("names: 1000 used, {} distinct", distinct.len());
    // Cold new process: spawn a fresh `serve --stdio`, send the 1000-name request at once, and time
    // from before spawn to the response line. Includes process start, the device-list tracker
    // setup, the agent start and HELLO check (the agent file is already deployed, as it is after
    // the first ever run) but not a deploy. This is the number to hold against one stock process.
    let mut cold1000 = Vec::new();
    let mut cold_one = Vec::new();
    for _ in 0..10 {
        let t = Instant::now();
        let mut c = Serve::start(&a[1]);
        let (_, r) = c.call("getprop", &json!({"names": thousand, "timeout_ms": 60000}));
        assert!(r.contains("\"via\":\"agent\""), "{r}");
        cold1000.push(t.elapsed().as_nanos());
        drop(c);
        let t = Instant::now();
        let mut c = Serve::start(&a[1]);
        let (_, r) = c.call("agent.getprop", &json!({"name": all[0]}));
        assert!(r.contains("\"via\":\"agent\""), "{r}");
        cold_one.push(t.elapsed().as_nanos());
    }
    let save0 = |name: &str, v: &[u128]| {
        let body: String = v.iter().map(|x| format!("{x}\n")).collect();
        std::fs::write(out.join(format!("{name}.ns")), body).unwrap();
    };
    save0("cold_new_process_1000_names_spawn_to_response", &cold1000);
    save0("cold_new_process_one_getprop_spawn_to_response", &cold_one);
    println!(
        "COLD new process, 1000 names, spawn to response: {}",
        stats(&cold1000)
    );
    println!(
        "COLD new process, one getprop, spawn to response: {}",
        stats(&cold_one)
    );
    let mut s = Serve::start(&a[1]);
    let save = |name: &str, v: &[u128]| {
        let body: String = v.iter().map(|x| format!("{x}\n")).collect();
        std::fs::write(out.join(format!("{name}.ns")), body).unwrap();
    };

    // cold: the first agent request opens (and, if needed, deploys) the agent
    let (ns, r) = s.call("agent.getprop", &json!({"name": all[0]}));
    // ADB2_E2E_NO_SAMPLES: print no response bodies (they carry property values; physical devices)
    let quiet = std::env::var_os("ADB2_E2E_NO_SAMPLES").is_some();
    let shown = |r: &str| {
        if quiet {
            "<response not shown>".to_string()
        } else {
            r.trim().chars().take(120).collect()
        }
    };
    println!(
        "cold first agent request: {:.1} ms -> {}",
        ns as f64 / 1e6,
        shown(r)
    );
    for i in 0..300 {
        s.call("agent.getprop", &json!({"name": all[i % all.len()]}));
    }
    println!("warm-up done (300 requests)");

    // M1 headline: ONE request carrying 1000 different names, pipelined to the agent
    let params = json!({"names": thousand, "timeout_ms": 60000});
    let mut pipe = Vec::new();
    for _ in 0..30 {
        let (ns, r) = s.call("getprop", &params);
        assert!(r.contains("\"via\":\"agent\""), "{r}");
        pipe.push(ns);
    }
    save("m1_getprop_1000_names_one_request", &pipe);
    println!("M1 1000 different props, one request: {}", stats(&pipe));

    // M1 without batching: 1000 separate requests, each a full round trip to the device
    let mut seq_total = Vec::new();
    let mut seq_ops = Vec::new();
    for _ in 0..5 {
        let t0 = Instant::now();
        for n in &thousand {
            let (ns, _) = s.call("agent.getprop", &json!({"name": n}));
            seq_ops.push(ns);
        }
        seq_total.push(t0.elapsed().as_nanos());
    }
    save("m1_getprop_1000_separate_requests_total", &seq_total);
    save("m1_getprop_separate_per_request", &seq_ops);
    println!(
        "M1 1000 separate requests, total per repeat: {}",
        stats(&seq_total)
    );
    println!("M1 per separate request: {}", stats(&seq_ops));

    // M2 cases, per request
    let cases: Vec<(&str, &str, Value, usize)> = vec![
        ("m2_ping", "ping", json!({}), 1000),
        ("m2_devices", "devices", json!({}), 1000),
        (
            "m2_agent_getprop_single",
            "agent.getprop",
            json!({"name": all[0]}),
            1000,
        ),
        (
            "m2_agent_exec_true",
            "agent.exec",
            json!({"argv": ["true"]}),
            1000,
        ),
        (
            "m2_shell_true_shell_v2",
            "shell",
            json!({"command": "true"}),
            300,
        ),
    ];
    for (name, method, params, n) in cases {
        for _ in 0..30 {
            s.call(method, &params);
        }
        let mut v = Vec::with_capacity(n);
        let mut sample = String::new();
        for _ in 0..n {
            let (ns, r) = s.call(method, &params);
            if sample.is_empty() {
                sample = shown(r);
            }
            v.push(ns);
        }
        save(name, &v);
        println!("{name}: {}  e.g. {sample}", stats(&v));
    }
}
