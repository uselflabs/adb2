//! Bake `git describe` and the target triple into the binary for `adb2 --adb2-version`.
//! Release CI sets `ADB2_GIT_DESCRIBE` (no .git history needed); otherwise ask git; else "unknown".
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=ADB2_GIT_DESCRIBE");
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    let describe = std::env::var("ADB2_GIT_DESCRIBE")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let o = Command::new("git")
                .args(["describe", "--tags", "--always", "--dirty"])
                .output()
                .ok()?;
            let s = String::from_utf8(o.stdout).ok()?.trim().to_string();
            (o.status.success() && !s.is_empty()).then_some(s)
        })
        .unwrap_or_else(|| "unknown".into());
    println!("cargo:rustc-env=ADB2_GIT_DESCRIBE={describe}");
    println!(
        "cargo:rustc-env=ADB2_TARGET={}",
        std::env::var("TARGET").unwrap_or_default()
    );
}
