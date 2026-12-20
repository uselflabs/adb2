use std::process::ExitCode;

/// Exit code for usage errors and unsupported commands (PLAN §4).
const EXIT_USAGE: u8 = 2;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("version") => {
            println!("adb2 {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some(cmd) => {
            eprintln!("adb2: unsupported command: {cmd}");
            ExitCode::from(EXIT_USAGE)
        }
    }
}
