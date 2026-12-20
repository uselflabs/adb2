//! Stand-in for stock adb in the Windows passthrough tests (compiled by the test with `rustc`).
//! Prints its directory name as a tag, every argument Debug-quoted, $FAKE_VAR and the passthrough
//! depth; exits with $FAKE_EXIT. Rust parses its command line with the same CommandLineToArgvW
//! rules the MSVC runtime uses, so it sees argv the way a native adb.exe would.
fn main() {
    let exe = std::env::current_exe().unwrap();
    let tag = exe.parent().unwrap().file_name().unwrap().to_string_lossy().into_owned();
    println!("{tag}");
    for a in std::env::args_os().skip(1) {
        println!("arg:{a:?}");
    }
    println!("var:{}", std::env::var("FAKE_VAR").unwrap_or_default());
    println!("depth:{}", std::env::var("ADB2_PASSTHROUGH_DEPTH").unwrap_or_default());
    // FAKE_DETACH: start a detached copy of this program (the way stock adb starts its server)
    // that sleeps, and report its pid.
    if std::env::var_os("FAKE_DETACH").is_some() {
        use std::os::windows::process::CommandExt;
        let c = std::process::Command::new(&exe)
            .env_remove("FAKE_DETACH")
            .env("FAKE_SLEEP", "60")
            .creation_flags(0x0000_0008) // DETACHED_PROCESS
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        println!("child:{}", c.id());
    }
    // FAKE_SLEEP: hold stdout open for that many seconds.
    if let Some(n) = std::env::var("FAKE_SLEEP").ok().and_then(|v| v.parse::<u64>().ok()) {
        std::thread::sleep(std::time::Duration::from_secs(n));
    }
    std::process::exit(std::env::var("FAKE_EXIT").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
}
