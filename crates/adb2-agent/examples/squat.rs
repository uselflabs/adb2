//! Test tool for #59 (`bench/probes/resident-agent/security.sh`): binds an abstract name the way an
//! app could, answers every connection with a plausible greeting and a bogus proof, and appends how
//! many bytes it read to `<log>`. Usage: `squat <name> <log>`; exits after 60 s.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn main() {
    use std::io::{Read, Write};
    let a: Vec<String> = std::env::args().collect();
    let l = adb2_agent::listen::bind_abstract(&a[1]).expect("bind");
    let log = a[2].clone();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    l.set_nonblocking(true).unwrap();
    while std::time::Instant::now() < end {
        let Ok((mut c, _)) = l.accept() else {
            std::thread::sleep(std::time::Duration::from_millis(20));
            continue;
        };
        c.set_nonblocking(false).unwrap();
        c.set_read_timeout(Some(std::time::Duration::from_millis(500)))
            .ok();
        let mut g = b"A2AL\x01\x00".to_vec();
        g.extend_from_slice(&[7u8; 16]);
        let _ = c.write_all(&g);
        let (mut total, mut b) = (0usize, [0u8; 4096]);
        if let Ok(n) = c.read(&mut b) {
            total += n;
        }
        let _ = c.write_all(&[0u8; 34]);
        while let Ok(n) = c.read(&mut b) {
            if n == 0 {
                break;
            }
            total += n;
        }
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&log)
            .unwrap();
        let _ = writeln!(f, "squatter read {total} bytes");
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn main() {}
