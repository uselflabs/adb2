//! adb2 core: the client side of the adb server protocol.
//!
//! The first API is blocking and std-only: a CLI call is one connection and a handful of reads, and
//! a runtime would only add start-up cost to a path whose budget is ~8 ms (docs/PLAN.md §1).
//! ADR-0001 still plans an async API for the daemon; it will sit beside this one.

pub mod agent;
pub mod helper;
pub mod info;
pub mod install_incremental;
pub mod ops;
pub mod phase;
pub mod screenshot;
pub mod settings;
pub mod transport;
pub mod uiact;
pub mod uidump;
pub mod uifind;
pub mod wait;
