//! Bake `git describe` and the target triple into the binary for `adb2 --adb2-version`.
//! Release CI sets `ADB2_GIT_DESCRIBE` (exact, no .git needed); otherwise ask git; else "unknown".
//!
//! Reruns when HEAD, any ref (refs/heads, refs/tags, packed-refs) or the index change (found through
//! `git rev-parse`, so it also works in a linked worktree where `.git` is a file), and when this
//! crate's sources change (the `-dirty` mark). A local `-dirty` can still lag an edit to a file
//! outside this crate until the index or HEAD moves; CI builds are exact.
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let o = Command::new("git").args(args).output().ok()?;
    let s = String::from_utf8(o.stdout).ok()?.trim().to_string();
    (o.status.success() && !s.is_empty()).then_some(s)
}

fn watch_git() {
    let (Some(dir), Some(common)) = (
        git(&["rev-parse", "--absolute-git-dir"]),
        git(&["rev-parse", "--git-common-dir"]),
    ) else {
        return;
    };
    let dir = PathBuf::from(dir);
    // --git-common-dir may be relative to the current directory
    let common = Path::new(&common)
        .canonicalize()
        .unwrap_or_else(|_| dir.clone());
    // Directories are scanned recursively by cargo, so a loose ref that appears later (the first
    // commit on a packed branch creates one) and new tags are seen too.
    let files = vec![
        dir.join("HEAD"),
        dir.join("index"),
        common.join("packed-refs"),
        common.join("refs/heads"),
        common.join("refs/tags"),
    ];
    // A path that does not exist is always stale to cargo (it would rebuild every time), so only
    // existing paths are watched (packed refs may leave `refs/tags` empty or absent).
    for f in files.into_iter().filter(|f| f.exists()) {
        println!("cargo:rerun-if-changed={}", f.display());
    }
}

/// A file to embed (the UI helper jar, the capture libraries) and its SHA-256, as a Rust array for
/// `include!`. Both come from one read: cargo does not rerun this for a file put back with an older
/// mtime (`cp -p`), while rustc may still read it again, so embedding the asset itself could mix
/// the two.
fn embed(name: &str, digest_name: &str) {
    println!("cargo:rerun-if-changed=assets/{name}");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let bytes = std::fs::read(Path::new("assets").join(name)).expect("read the asset");
    std::fs::write(out.join(name), &bytes).expect("write the asset copy");
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    std::fs::write(out.join(digest_name), format!("{digest:?}")).expect("write the digest");
}

fn main() {
    embed("adb2-ui.jar", "ui_jar_sha256.rs");
    embed("libadb2shot-arm64-v8a.so", "shot_arm64_sha256.rs");
    embed("libadb2shot-x86_64.so", "shot_x86_64_sha256.rs");
    println!("cargo:rerun-if-env-changed=ADB2_GIT_DESCRIBE");
    println!("cargo:rerun-if-changed=src");
    let describe = std::env::var("ADB2_GIT_DESCRIBE")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            // only describe when this crate is tracked by the enclosing repo (not a vendored or
            // packaged copy inside some other checkout)
            git(&["ls-files", "--error-unmatch", "build.rs"])?;
            watch_git();
            git(&["describe", "--tags", "--always", "--dirty"])
        })
        .unwrap_or_else(|| "unknown".into());
    println!("cargo:rustc-env=ADB2_GIT_DESCRIBE={describe}");
    println!(
        "cargo:rustc-env=ADB2_TARGET={}",
        std::env::var("TARGET").unwrap_or_default()
    );
}
