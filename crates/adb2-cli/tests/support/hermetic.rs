//! The one environment every spawned adb2 (or stock-adb stand-in) test process starts from (#125).
//!
//! Why: stock adb autostarts a server on 5037 when no port is set, and a test that found the real
//! SDK adb through HOME/ANDROID_HOME left one running on the shared machine (#105). Starting every
//! child here makes that impossible by default: a closed port, no SDK to find, no real stock adb.
//! A test that needs more overrides after calling `.hermetic()` (later `.env` calls win), and
//! `hermetic_guard.rs` fails a test if a spawn skips it.
#![allow(dead_code)]

use std::process::Command;

/// Port 1 (tcpmux) is never listening on a dev machine, so a stray adb client fails fast instead
/// of reaching or autostarting a server. Tests that need a live fake server set their own port.
pub const CLOSED_PORT: &str = "1";

/// Not a file: a stock lookup through ADB2_STOCK_ADB fails instead of running a real adb.
pub const NO_STOCK: &str = "/nonexistent-hermetic-stock-adb";

pub trait Hermetic {
    fn hermetic(&mut self) -> &mut Self;
    /// Opt in to finding stock adb on PATH. The test must also set PATH to a directory of
    /// stand-ins, never the inherited one.
    fn path_stock(&mut self) -> &mut Self;
}

impl Hermetic for Command {
    fn hermetic(&mut self) -> &mut Self {
        self.env("ANDROID_ADB_SERVER_PORT", CLOSED_PORT)
            .env("ADB2_STOCK_ADB", NO_STOCK)
            // Each of these is a way for adb2's stock lookup to find an SDK adb (#105).
            .env("HOME", "/nonexistent-home")
            .env("USERPROFILE", "/nonexistent-home")
            .env("LOCALAPPDATA", "/nonexistent-localappdata")
            .env_remove("ANDROID_HOME")
            .env_remove("ANDROID_SDK_ROOT")
            .env_remove("ANDROID_SERIAL")
            .env_remove("ADB_SERVER_SOCKET")
            .env_remove("ANDROID_ADB_SERVER_ADDRESS")
            .env_remove("ADB2_JSON")
            .env_remove("ADB2_TIMEOUT_MS")
            .env_remove("ADB2_INSTALL_INCREMENTAL")
            .env_remove("ADB2_TEST_INSTALL_PAUSE")
            .env_remove("ADB_INSTALL_DEFAULT_INCREMENTAL")
    }

    fn path_stock(&mut self) -> &mut Self {
        self.env_remove("ADB2_STOCK_ADB")
    }
}
