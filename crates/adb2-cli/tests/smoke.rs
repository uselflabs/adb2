use std::process::Command;

fn adb2(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_adb2"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn version_is_reported() {
    let out = adb2(&["version"]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), "adb2 0.0.1");
}

#[test]
fn unsupported_command_fails_with_usage_code() {
    // Until stock-adb passthrough lands (ADR-0002, phase 1), unknown commands must fail loudly.
    // The harness's own guard is output verification in bench/run.sh, not this exit code.
    let out = adb2(&["shell", "true"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
}
