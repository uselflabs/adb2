//! Pin the agent's ELF segment alignment to 16 KB for Android targets (#104).
//!
//! Android 15+ devices with a 16 KB page size cannot map a 4 KB-aligned binary (SIGSEGV at start).
//! The NDK r28 linker defaults to 16 KB, older ones do not. This is a build-script link arg so it
//! holds whatever `RUSTFLAGS` or a stale `.cargo/config.toml` says (`RUSTFLAGS` replaces the
//! config's `rustflags`, which is how a flag kept only there gets dropped; the build script's
//! link args come after both, so they win).
//!
//! `ADB2_AGENT_MAX_PAGE_SIZE` exists only so CI can build a deliberately 4 KB-aligned agent and
//! prove `tools/check-agent-align.sh` rejects it. Do not set it for a real build.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=ADB2_AGENT_MAX_PAGE_SIZE");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        let size = std::env::var("ADB2_AGENT_MAX_PAGE_SIZE").unwrap_or_else(|_| "16384".into());
        println!("cargo:rustc-link-arg-bins=-Wl,-z,max-page-size={size}");
    }
}
