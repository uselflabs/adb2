//! Sans-IO codecs for the adb wire protocols. No sockets, no async, no filesystem.

pub mod agent;
pub mod auth;
pub mod exec;
pub mod idsig;
pub mod shell;
pub mod shot;
pub mod smart;
pub mod ui;
