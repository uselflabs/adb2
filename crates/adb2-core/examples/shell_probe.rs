//! In-process cost of the pieces of a native `shell true`, to price the shell_v2 feature gate.
//!   cargo run --release -p adb2-core --example shell_probe -- 127.0.0.1:5144 emulator-5572 [N]
//! Prints median/p10/p90 in microseconds for: features query alone, shell without the gate, shell
//! with the gate. Port must be a private adb server (5130-5199), never 5037.
use adb2_core::transport::Server;
use adb2_proto::smart::Selector;
use std::time::Instant;

fn stats(name: &str, mut v: Vec<f64>) {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |p: f64| v[((v.len() - 1) as f64 * p) as usize];
    println!(
        "{name:<28} median {:>8.1} us   p10 {:>8.1}   p90 {:>8.1}   n={}",
        q(0.5),
        q(0.1),
        q(0.9),
        v.len()
    );
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let addr: std::net::SocketAddr = a[1].parse().unwrap();
    assert!(
        (5130..=5199).contains(&addr.port()),
        "use a private port 5130-5199"
    );
    let sel = Selector::Serial(a[2].clone());
    let n: usize = a.get(3).map_or(300, |s| s.parse().unwrap());
    let s = Server::new(addr);
    let shell = |gate: bool| {
        let t = Instant::now();
        let sess = s.open_shell_with(&sel, None, "true", gate).unwrap();
        let code = sess
            .run(
                std::io::empty(),
                &mut std::io::sink(),
                &mut std::io::sink(),
                false,
            )
            .unwrap();
        assert_eq!(code, 0);
        t.elapsed().as_secs_f64() * 1e6
    };
    for _ in 0..30 {
        shell(true);
    }
    let (mut feat, mut ungated, mut gated) = (vec![], vec![], vec![]);
    for _ in 0..n {
        // interleaved so drift hits all three alike
        let t = Instant::now();
        s.features(&sel).unwrap();
        feat.push(t.elapsed().as_secs_f64() * 1e6);
        ungated.push(shell(false));
        gated.push(shell(true));
    }
    stats("features query alone", feat);
    stats("shell true, no gate", ungated);
    stats("shell true, gated", gated);
}
