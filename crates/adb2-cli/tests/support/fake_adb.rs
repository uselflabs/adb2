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
    std::process::exit(std::env::var("FAKE_EXIT").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
}
