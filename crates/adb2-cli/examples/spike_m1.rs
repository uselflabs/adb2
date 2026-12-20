//! M1 kill-test driver (docs/PLAN.md section 8): 1000 getprop ops through a resident adb2-agent.
//!
//! usage: spike_m1 <port> <serial> <agent-bin-dir> <outdir> [verify <names-file>]
//! Writes one raw-latency file per case (nanoseconds per op, or per batch) under <outdir>.

use adb2_core::agent::AgentSession;
use adb2_core::transport::Server;
use adb2_proto::smart::Selector;
use std::time::{Duration, Instant};

const N: usize = 1000;
const REPEATS: usize = 7;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let server = Server::new(format!("127.0.0.1:{}", a[1]).parse().unwrap());
    let sel = Selector::Serial(a[2].clone());
    let dir = a[3].clone();
    let out = std::path::PathBuf::from(&a[4]);
    std::fs::create_dir_all(&out).unwrap();
    let bin_for = |triple: &str| std::fs::read(format!("{dir}/adb2-agent-{triple}")).ok();

    let t = Instant::now();
    let mut s = AgentSession::open(&server, &sel, &bin_for, Duration::from_secs(10)).unwrap();
    let open = t.elapsed();
    println!(
        "open: {open:?} path={} pushed={} abi={}",
        s.path, s.pushed, s.abi
    );

    if a.get(5).map(String::as_str) == Some("verify") {
        for n in std::fs::read_to_string(&a[6]).unwrap().lines() {
            let v = s.getprop(n).unwrap();
            println!("{n}\t{}", String::from_utf8_lossy(&v));
        }
        return;
    }

    let names: Vec<&str> = vec!["ro.product.model"; N];
    let save = |name: &str, v: &[u128]| {
        let body: String = v.iter().map(|x| format!("{x}\n")).collect();
        std::fs::write(out.join(format!("{name}.ns")), body).unwrap();
    };
    let mut report = Vec::new();
    // warm-up
    for _ in 0..200 {
        s.getprop("ro.product.model").unwrap();
    }

    let mut seq_total = Vec::new();
    let mut seq_ops = Vec::new();
    for _ in 0..REPEATS {
        let t0 = Instant::now();
        for _ in 0..N {
            let t = Instant::now();
            let v = s.getprop("ro.product.model").unwrap();
            seq_ops.push(t.elapsed().as_nanos());
            assert!(!v.is_empty());
        }
        seq_total.push(t0.elapsed().as_nanos());
    }
    save("getprop_sequential_1000_total", &seq_total);
    save("getprop_sequential_per_op", &seq_ops);
    report.push(("1000 sequential round trips", seq_total));

    let mut pipe_total = Vec::new();
    for _ in 0..REPEATS {
        let t0 = Instant::now();
        let v = s.getprop_pipelined(&names).unwrap();
        pipe_total.push(t0.elapsed().as_nanos());
        assert_eq!(v.len(), N);
    }
    save("getprop_pipelined_1000_total", &pipe_total);
    report.push(("1000 pipelined in one batch", pipe_total));

    let mut many_total = Vec::new();
    for _ in 0..REPEATS {
        let t0 = Instant::now();
        let v = s.getprop_many(&names).unwrap();
        many_total.push(t0.elapsed().as_nanos());
        assert_eq!(v.len(), N);
    }
    save("getprop_many_1000_total", &many_total);
    report.push(("1 getprop_many of 1000 names", many_total));

    let mut echo = Vec::new();
    for _ in 0..N {
        let t = Instant::now();
        s.echo(b"x").unwrap();
        echo.push(t.elapsed().as_nanos());
    }
    save("echo_sequential_per_op", &echo);
    report.push(("echo x1000 (per-op list; transport floor)", echo));

    let mut exec = Vec::new();
    for _ in 0..200 {
        let t = Instant::now();
        let c = s.exec(&["getprop", "ro.product.model"]).unwrap().code;
        exec.push(t.elapsed().as_nanos());
        assert_eq!(c, 0);
    }
    save("exec_getprop_per_op", &exec);
    report.push(("exec getprop (fork) x200 (per-op list)", exec));

    for (name, v) in &report {
        let mut v = v.clone();
        v.sort_unstable();
        let p = |q: f64| v[((v.len() - 1) as f64 * q) as usize] as f64 / 1e6;
        println!(
            "{name}: n={} min={:.3}ms p50={:.3}ms p90={:.3}ms p99={:.3}ms max={:.3}ms",
            v.len(),
            p(0.0),
            p(0.5),
            p(0.9),
            p(0.99),
            p(1.0)
        );
    }
}
