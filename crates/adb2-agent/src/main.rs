//! adb2-agent: started by adb2 over `exec:`, speaks `docs/agent-protocol.md` on stdin/stdout.

#[cfg(unix)]
fn main() {
    let r = adb2_agent::serve(
        std::io::stdin().lock(),
        std::io::stdout().lock(),
        &mut adb2_agent::sys::Sys::new(),
    );
    std::process::exit(if r.is_ok() { 0 } else { 1 });
}

#[cfg(not(unix))]
fn main() {
    eprintln!("adb2-agent runs on Android only");
    std::process::exit(1);
}
